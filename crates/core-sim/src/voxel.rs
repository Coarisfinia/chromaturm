//! Chunked `32x32x32` voxel grid with dirty-chunk tracking for async Binary Greedy Meshing.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use chromaturm_slice_sdk::{ChunkCoord, VoxelMaterialId, VoxelPos};

use crate::render_delta::DirtyChunkSnapshot;

/// Edge length of a cubic voxel chunk (`32x32x32`).
pub const CHUNK_SIZE: usize = 32;
/// Total number of voxels stored in one chunk (`32,768`).
pub const CHUNK_VOLUME: usize = CHUNK_SIZE * CHUNK_SIZE * CHUNK_SIZE;

/// Converts world-space [`VoxelPos`] to `(ChunkCoord, (local_x, local_y, local_z))`.
/// Uses Euclidean division so negative world coordinates map cleanly.
pub fn world_to_chunk_and_local(pos: VoxelPos) -> (ChunkCoord, (usize, usize, usize)) {
    let size = CHUNK_SIZE as i32;
    let cx = pos.x.div_euclid(size);
    let cy = pos.y.div_euclid(size);
    let cz = pos.z.div_euclid(size);
    let lx = pos.x.rem_euclid(size) as usize;
    let ly = pos.y.rem_euclid(size) as usize;
    let lz = pos.z.rem_euclid(size) as usize;
    (ChunkCoord::new(cx, cy, cz), (lx, ly, lz))
}

#[inline]
const fn local_index(x: usize, y: usize, z: usize) -> usize {
    x + y * CHUNK_SIZE + z * CHUNK_SIZE * CHUNK_SIZE
}

/// Fixed `32x32x32` voxel chunk storing material palette indices (`0` = empty/air).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VoxelChunk {
    voxels: Box<[VoxelMaterialId]>,
    non_empty_count: usize,
}

impl Default for VoxelChunk {
    fn default() -> Self {
        Self::new()
    }
}

impl VoxelChunk {
    pub fn new() -> Self {
        Self {
            voxels: vec![0; CHUNK_VOLUME].into_boxed_slice(),
            non_empty_count: 0,
        }
    }

    pub fn get(&self, x: usize, y: usize, z: usize) -> VoxelMaterialId {
        debug_assert!(x < CHUNK_SIZE && y < CHUNK_SIZE && z < CHUNK_SIZE);
        self.voxels[local_index(x, y, z)]
    }

    pub fn set(
        &mut self,
        x: usize,
        y: usize,
        z: usize,
        material: VoxelMaterialId,
    ) -> VoxelMaterialId {
        debug_assert!(x < CHUNK_SIZE && y < CHUNK_SIZE && z < CHUNK_SIZE);
        let idx = local_index(x, y, z);
        let old = self.voxels[idx];
        if old == material {
            return old;
        }
        if old == 0 && material != 0 {
            self.non_empty_count += 1;
        } else if old != 0 && material == 0 {
            self.non_empty_count -= 1;
        }
        self.voxels[idx] = material;
        old
    }

    pub fn non_empty_count(&self) -> usize {
        self.non_empty_count
    }

    pub fn is_empty(&self) -> bool {
        self.non_empty_count == 0
    }

    pub fn raw_slice(&self) -> &[VoxelMaterialId] {
        &self.voxels
    }

    /// Reconstructs a chunk from a full `CHUNK_VOLUME` voxel slice, counting non-empty cells.
    pub fn from_raw_voxels(voxels: Box<[VoxelMaterialId]>) -> Self {
        debug_assert_eq!(voxels.len(), CHUNK_VOLUME);
        let non_empty_count = voxels.iter().filter(|&&m| m != 0).count();
        Self {
            voxels,
            non_empty_count,
        }
    }
}

/// Sparse world voxel grid partitioned into copy-on-write `32x32x32` chunks.
#[derive(Debug, Default)]
pub struct VoxelGrid {
    chunks: BTreeMap<ChunkCoord, Arc<VoxelChunk>>,
    dirty_chunks: BTreeSet<ChunkCoord>,
    /// Incremental cache of the highest solid (`material != 0`) voxel `y` per `(x, z)` column.
    column_tops: BTreeMap<(i32, i32), i32>,
}

impl VoxelGrid {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn get(&self, pos: VoxelPos) -> VoxelMaterialId {
        let (chunk_coord, (lx, ly, lz)) = world_to_chunk_and_local(pos);
        self.chunks
            .get(&chunk_coord)
            .map_or(0, |chunk| chunk.get(lx, ly, lz))
    }

    /// Returns the highest solid (`material != 0`) voxel `y` coordinate in column `(x, z)`, if any.
    pub fn column_top_y(&self, x: i32, z: i32) -> Option<i32> {
        self.column_tops.get(&(x, z)).copied()
    }

    /// Sets the voxel at `pos`, returning `(old_material, changed)`.
    /// Uses copy-on-write (`Arc::make_mut`) so snapshots shared with `RenderDelta` stay immutable.
    /// Marks the owning chunk dirty (and adjacent chunks if on a chunk boundary).
    pub fn set(&mut self, pos: VoxelPos, material: VoxelMaterialId) -> (VoxelMaterialId, bool) {
        let (chunk_coord, (lx, ly, lz)) = world_to_chunk_and_local(pos);

        if material == 0 && !self.chunks.contains_key(&chunk_coord) {
            return (0, false);
        }

        // Fast no-op check avoids triggering an unnecessary COW clone when the value is unchanged.
        if let Some(existing) = self.chunks.get(&chunk_coord)
            && existing.get(lx, ly, lz) == material
        {
            return (material, false);
        }

        let entry = self
            .chunks
            .entry(chunk_coord)
            .or_insert_with(|| Arc::new(VoxelChunk::new()));
        let chunk = Arc::make_mut(entry);
        let old = chunk.set(lx, ly, lz, material);
        if old == material {
            return (old, false);
        }

        if chunk.is_empty() {
            self.chunks.remove(&chunk_coord);
        }

        self.update_column_top(pos, material);
        self.mark_dirty_with_neighbors(chunk_coord, lx, ly, lz);
        (old, true)
    }

    fn update_column_top(&mut self, pos: VoxelPos, material: VoxelMaterialId) {
        let col = (pos.x, pos.z);
        if material != 0 {
            self.column_tops
                .entry(col)
                .and_modify(|top| *top = (*top).max(pos.y))
                .or_insert(pos.y);
            return;
        }

        if self.column_tops.get(&col) != Some(&pos.y) {
            return;
        }

        // Top voxel of this column was cleared: recompute from remaining populated chunks at (cx, *, cz).
        let size = CHUNK_SIZE as i32;
        let cx = pos.x.div_euclid(size);
        let cz = pos.z.div_euclid(size);
        let lx = pos.x.rem_euclid(size) as usize;
        let lz = pos.z.rem_euclid(size) as usize;

        let mut matching_cys: Vec<i32> = self
            .chunks
            .keys()
            .filter(|c| c.x == cx && c.z == cz)
            .map(|c| c.y)
            .collect();
        matching_cys.sort_unstable_by(|a, b| b.cmp(a));

        let mut new_top = None;
        'outer: for cy in matching_cys {
            if let Some(chunk) = self.chunks.get(&ChunkCoord::new(cx, cy, cz)) {
                for ly in (0..CHUNK_SIZE).rev() {
                    if chunk.get(lx, ly, lz) != 0 {
                        new_top = Some(cy * size + ly as i32);
                        break 'outer;
                    }
                }
            }
        }

        if let Some(top) = new_top {
            self.column_tops.insert(col, top);
        } else {
            self.column_tops.remove(&col);
        }
    }

    fn mark_dirty_with_neighbors(&mut self, coord: ChunkCoord, lx: usize, ly: usize, lz: usize) {
        self.dirty_chunks.insert(coord);

        let last = CHUNK_SIZE - 1;
        let mut maybe_mark = |neighbor: ChunkCoord| {
            if self.chunks.contains_key(&neighbor) {
                self.dirty_chunks.insert(neighbor);
            }
        };

        if lx == 0 {
            maybe_mark(ChunkCoord::new(coord.x - 1, coord.y, coord.z));
        } else if lx == last {
            maybe_mark(ChunkCoord::new(coord.x + 1, coord.y, coord.z));
        }
        if ly == 0 {
            maybe_mark(ChunkCoord::new(coord.x, coord.y - 1, coord.z));
        } else if ly == last {
            maybe_mark(ChunkCoord::new(coord.x, coord.y + 1, coord.z));
        }
        if lz == 0 {
            maybe_mark(ChunkCoord::new(coord.x, coord.y, coord.z - 1));
        } else if lz == last {
            maybe_mark(ChunkCoord::new(coord.x, coord.y, coord.z + 1));
        }
    }

    /// Drains all dirty chunk coordinates in deterministic order.
    pub fn take_dirty_chunks(&mut self) -> Vec<ChunkCoord> {
        let dirty: Vec<ChunkCoord> = self.dirty_chunks.iter().copied().collect();
        self.dirty_chunks.clear();
        dirty
    }

    /// Drains all dirty chunks as copy-on-write [`DirtyChunkSnapshot`] entries for [`crate::RenderDelta`].
    ///
    /// Chunks that became completely empty emit `chunk: None` so consumers drop them cleanly.
    pub fn take_dirty_chunk_snapshots(&mut self) -> Vec<DirtyChunkSnapshot> {
        let dirty: Vec<DirtyChunkSnapshot> = self
            .dirty_chunks
            .iter()
            .copied()
            .map(|coord| DirtyChunkSnapshot {
                coord,
                chunk: self.chunks.get(&coord).cloned(),
            })
            .collect();
        self.dirty_chunks.clear();
        dirty
    }

    pub fn dirty_chunk_count(&self) -> usize {
        self.dirty_chunks.len()
    }

    pub fn chunk(&self, coord: ChunkCoord) -> Option<&VoxelChunk> {
        self.chunks.get(&coord).map(Arc::as_ref)
    }

    pub fn chunk_arc(&self, coord: ChunkCoord) -> Option<Arc<VoxelChunk>> {
        self.chunks.get(&coord).cloned()
    }

    pub fn chunk_count(&self) -> usize {
        self.chunks.len()
    }

    pub fn solid_voxel_count(&self) -> usize {
        self.chunks.values().map(|c| c.non_empty_count()).sum()
    }

    /// Returns a fast copy-on-write snapshot of all populated chunks (`Arc` refcount clones only).
    pub fn chunks_cow_snapshot(&self) -> BTreeMap<ChunkCoord, Arc<VoxelChunk>> {
        self.chunks.clone()
    }

    /// Replaces the grid contents from a saved chunk map, recomputing column tops
    /// and marking all affected chunk coordinates dirty for downstream renderers.
    pub fn restore_from_chunks(&mut self, chunks: &BTreeMap<ChunkCoord, Arc<VoxelChunk>>) {
        let mut affected: BTreeSet<ChunkCoord> = self.chunks.keys().copied().collect();
        self.chunks.clear();
        self.column_tops.clear();

        let size = CHUNK_SIZE as i32;
        for (&coord, chunk) in chunks {
            if chunk.is_empty() {
                continue;
            }
            affected.insert(coord);
            self.chunks.insert(coord, Arc::clone(chunk));
            let base_x = coord.x * size;
            let base_y = coord.y * size;
            let base_z = coord.z * size;
            for lz in 0..CHUNK_SIZE {
                let wz = base_z + lz as i32;
                for lx in 0..CHUNK_SIZE {
                    let wx = base_x + lx as i32;
                    for ly in (0..CHUNK_SIZE).rev() {
                        if chunk.get(lx, ly, lz) != 0 {
                            let wy = base_y + ly as i32;
                            self.column_tops
                                .entry((wx, wz))
                                .and_modify(|top| *top = (*top).max(wy))
                                .or_insert(wy);
                            break;
                        }
                    }
                }
            }
        }
        self.dirty_chunks.extend(affected);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn handles_positive_and_negative_world_coordinates() {
        let mut grid = VoxelGrid::new();
        let pos_neg = VoxelPos::new(-1, -33, 32);
        let (coord, local) = world_to_chunk_and_local(pos_neg);
        assert_eq!(coord, ChunkCoord::new(-1, -2, 1));
        assert_eq!(local, (31, 31, 0));

        assert_eq!(grid.set(pos_neg, 5), (0, true));
        assert_eq!(grid.get(pos_neg), 5);
        assert_eq!(grid.solid_voxel_count(), 1);
        assert_eq!(grid.take_dirty_chunks(), vec![ChunkCoord::new(-1, -2, 1)]);
        assert_eq!(grid.dirty_chunk_count(), 0);

        // Clearing back to air drops the empty chunk and marks it dirty for remeshing.
        assert_eq!(grid.set(pos_neg, 0), (5, true));
        assert_eq!(grid.chunk_count(), 0);
        assert_eq!(grid.take_dirty_chunks(), vec![ChunkCoord::new(-1, -2, 1)]);
    }

    #[test]
    fn boundary_edits_dirty_adjacent_populated_chunk() {
        let mut grid = VoxelGrid::new();
        grid.set(VoxelPos::new(31, 0, 0), 1);
        grid.set(VoxelPos::new(32, 0, 0), 2);
        grid.take_dirty_chunks();

        // Editing at x=31 (boundary of chunk 0) should also dirty chunk 1 because chunk 1 exists.
        grid.set(VoxelPos::new(31, 0, 0), 3);
        let dirty = grid.take_dirty_chunks();
        assert_eq!(
            dirty,
            vec![ChunkCoord::new(0, 0, 0), ChunkCoord::new(1, 0, 0)]
        );
    }

    #[test]
    fn dirty_chunk_snapshots_are_copy_on_write_and_emit_none_on_removal() {
        let mut grid = VoxelGrid::new();
        let pos = VoxelPos::new(1, 2, 3);
        grid.set(pos, 7);

        let snap1 = grid.take_dirty_chunk_snapshots();
        assert_eq!(snap1.len(), 1);
        assert_eq!(snap1[0].coord, ChunkCoord::new(0, 0, 0));
        let chunk_v1 = snap1[0].chunk.clone().expect("populated chunk snapshot");
        assert_eq!(chunk_v1.get(1, 2, 3), 7);

        // Mutating the voxel must COW-clone rather than mutating `chunk_v1`.
        grid.set(pos, 9);
        assert_eq!(chunk_v1.get(1, 2, 3), 7);
        assert_eq!(grid.get(pos), 9);

        // Clearing back to empty emits `chunk: None` so render consumers evict the chunk.
        let _ = grid.take_dirty_chunk_snapshots();
        grid.set(pos, 0);
        let snap_removed = grid.take_dirty_chunk_snapshots();
        assert_eq!(snap_removed.len(), 1);
        assert_eq!(snap_removed[0].coord, ChunkCoord::new(0, 0, 0));
        assert!(snap_removed[0].chunk.is_none());
    }

    #[test]
    fn column_top_y_tracks_multi_chunk_insertions_and_removals() {
        let mut grid = VoxelGrid::new();
        assert_eq!(grid.column_top_y(-3, 5), None);

        grid.set(VoxelPos::new(-3, -10, 5), 1);
        assert_eq!(grid.column_top_y(-3, 5), Some(-10));

        grid.set(VoxelPos::new(-3, 4, 5), 2);
        assert_eq!(grid.column_top_y(-3, 5), Some(4));

        grid.set(VoxelPos::new(-3, 40, 5), 3);
        assert_eq!(grid.column_top_y(-3, 5), Some(40));

        // Removing a lower voxel does not change top.
        grid.set(VoxelPos::new(-3, 4, 5), 0);
        assert_eq!(grid.column_top_y(-3, 5), Some(40));

        // Removing the highest voxel falls back to -10 across chunk boundary.
        grid.set(VoxelPos::new(-3, 40, 5), 0);
        assert_eq!(grid.column_top_y(-3, 5), Some(-10));

        // Clearing the final voxel clears the column.
        grid.set(VoxelPos::new(-3, -10, 5), 0);
        assert_eq!(grid.column_top_y(-3, 5), None);
    }
}
