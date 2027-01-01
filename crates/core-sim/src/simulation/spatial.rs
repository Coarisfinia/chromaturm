use std::collections::{BTreeMap, BTreeSet};

use super::{SimWorldView, Simulation};
use crate::{
    ChunkCoord, EntityId, Transform, Vec3, VoxelMaterialId, VoxelPos, WorldQuery,
    world_to_chunk_and_local,
};

#[derive(Debug, Default)]
pub(super) struct SpatialIndex {
    members: BTreeMap<ChunkCoord, BTreeSet<EntityId>>,
    versions: BTreeMap<ChunkCoord, u64>,
}

fn chunk(p: Vec3) -> ChunkCoord {
    world_to_chunk_and_local(VoxelPos::new(
        p.x.floor() as i32,
        p.y.floor() as i32,
        p.z.floor() as i32,
    ))
    .0
}

impl SpatialIndex {
    pub(super) fn bump(&mut self, c: ChunkCoord) {
        let v = self.versions.entry(c).or_default();
        *v = v.wrapping_add(1);
    }
    pub(super) fn update(&mut self, id: EntityId, from: Option<Vec3>, to: Option<Vec3>) {
        if from == to {
            return;
        }
        let a = from.map(chunk);
        let b = to.map(chunk);
        if let Some(c) = a {
            self.bump(c);
            if a != b
                && let Some(set) = self.members.get_mut(&c)
            {
                set.remove(&id);
                if set.is_empty() {
                    self.members.remove(&c);
                }
            }
        }
        if let Some(c) = b
            && a != b
        {
            self.bump(c);
            self.members.entry(c).or_default().insert(id);
        }
    }
}

impl Simulation {
    pub(super) fn rebuild_spatial(&mut self) {
        self.spatial.members.clear();
        // Invalidate even chunks removed by loading an older world.
        for version in self.spatial.versions.values_mut() {
            *version = version.wrapping_add(1);
        }
        for &c in self.voxels.chunks_cow_snapshot().keys() {
            self.spatial.bump(c);
        }
        for r in self.entities.iter() {
            self.spatial.update(r.id, None, Some(r.transform.position));
        }
    }
}

impl SimWorldView<'_> {
    pub(super) fn version(&self, c: ChunkCoord) -> u64 {
        self.spatial.versions.get(&c).copied().unwrap_or_default()
    }

    pub(super) fn in_chunks(&self, chunks: &[ChunkCoord]) -> Vec<EntityId> {
        // Deduplicate before expanding buckets so repeated coordinates do not
        // multiply the cost of traversing a densely populated chunk.
        chunks
            .iter()
            .collect::<BTreeSet<_>>()
            .into_iter()
            .filter_map(|c| self.spatial.members.get(c))
            .flatten()
            .copied()
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect()
    }

    pub(super) fn nearby(&self, p: Vec3, r: f32) -> Vec<EntityId> {
        if !r.is_finite() || r < 0. || ![p.x, p.y, p.z].iter().all(|v| v.is_finite()) {
            return vec![];
        }
        let lo = chunk(Vec3::new(p.x - r, p.y - r, p.z - r));
        let hi = chunk(Vec3::new(p.x + r, p.y + r, p.z + r));
        let mut ids = Vec::new();
        let mut visit = |c| {
            if let Some(set) = self.spatial.members.get(&c) {
                ids.extend(set.iter().copied().filter(|&id| {
                    self.entities
                        .get(id)
                        .is_some_and(|e| e.transform.position.distance(p) <= r)
                }));
            }
        };
        // Bound work for huge, sparse spheres, including guest-supplied radii.
        let volume = [hi.x - lo.x, hi.y - lo.y, hi.z - lo.z]
            .into_iter()
            .fold(1usize, |n, d| n.saturating_mul(d as usize + 1));
        if volume > self.spatial.members.len().max(64) {
            for (&c, _) in self.spatial.members.range(lo..=hi) {
                if (lo.y..=hi.y).contains(&c.y) && (lo.z..=hi.z).contains(&c.z) {
                    visit(c)
                }
            }
        } else {
            for x in lo.x..=hi.x {
                for y in lo.y..=hi.y {
                    for z in lo.z..=hi.z {
                        visit(ChunkCoord::new(x, y, z));
                    }
                }
            }
        }
        ids.sort_unstable();
        ids
    }

    pub(super) fn visible(&self, from: Vec3, to: Vec3) -> bool {
        let a = [from.x, from.y, from.z].map(f64::from);
        let b = [to.x, to.y, to.z].map(f64::from);
        if a.iter()
            .chain(&b)
            .any(|&v| !(f64::from(i32::MIN)..=f64::from(i32::MAX)).contains(&v))
        {
            return false;
        }
        let mut cell = a.map(|v| v.floor() as i32);
        let end = b.map(|v| v.floor() as i32);
        // Recompute crossing times from the origin. Summing reciprocal
        // distances drifts and can turn one corner crossing into two steps.
        let step: [i32; 3] = std::array::from_fn(|i| if b[i] > a[i] { 1 } else { -1 });
        let crossing = |i: usize, coord: i32| {
            if coord == end[i] {
                return f64::INFINITY;
            }
            let boundary = f64::from(coord) + if step[i] > 0 { 1. } else { 0. };
            (boundary - a[i]) / (b[i] - a[i])
        };
        let mut next: [f64; 3] = std::array::from_fn(|i| crossing(i, cell[i]));
        // Advance tied axes together. A ray grazing a corner never enters the side cells.
        for _ in 0..=4096 {
            if cell == end {
                return true;
            }
            let t = next.into_iter().fold(f64::INFINITY, f64::min);
            for i in 0..3 {
                if next[i] == t {
                    cell[i] += step[i];
                    next[i] = crossing(i, cell[i]);
                }
            }
            let material = self.get_voxel(VoxelPos::new(cell[0], cell[1], cell[2]));
            if material != 0 && !lib_render_desc::slots::permeable(material) {
                return false;
            }
        }
        false
    }
}

impl WorldQuery for SimWorldView<'_> {
    fn get_voxel(&self, pos: VoxelPos) -> VoxelMaterialId {
        self.voxels.get(pos)
    }

    fn column_top_y(&self, x: i32, z: i32) -> Option<i32> {
        self.voxels.column_top_y(x, z)
    }

    fn entity_transform(&self, entity: EntityId) -> Option<Transform> {
        self.entities.get(entity).map(|record| record.transform)
    }

    fn entity_metadata(&self, entity: EntityId) -> chromaturm_slice_sdk::ElementMetadata {
        self.entities
            .get(entity)
            .map(|record| self.element_metadata(&record.active_element_id))
            .unwrap_or_default()
    }
    fn element_metadata(&self, id: &str) -> chromaturm_slice_sdk::ElementMetadata {
        self.fallbacks.element_metadata(id)
    }
    fn naming_pool(&self, name: &str) -> Option<chromaturm_slice_sdk::NamingPool> {
        self.fallbacks.naming_pool(name)
    }
    fn entity_has_tag(&self, entity: EntityId, tag: &str) -> bool {
        self.entities
            .get(entity)
            .is_some_and(|record| self.fallbacks.has_tag(&record.active_element_id, tag))
    }

    fn entities_with_tag(&self, tag: &str) -> Vec<EntityId> {
        let mut cache = self.by_tag.lock().unwrap();
        if let Some(ids) = cache.get(tag) {
            return ids.clone();
        }
        let ids: Vec<_> = self
            .entities
            .iter()
            .filter(|record| self.fallbacks.has_tag(&record.active_element_id, tag))
            .map(|record| record.id)
            .collect();
        // Bound host memory even for guests issuing many distinct queries.
        if cache.len() < 32 && tag.len() <= 128 && !ids.is_empty() {
            cache.insert(tag.to_owned(), ids.clone());
        }
        ids
    }

    fn entities_in_radius(&self, center: Vec3, radius: f32) -> Vec<EntityId> {
        self.nearby(center, radius)
    }
    fn entities_in_chunks(&self, chunks: &[crate::ChunkCoord]) -> Vec<EntityId> {
        self.in_chunks(chunks)
    }
    fn chunk_version(&self, c: crate::ChunkCoord) -> u64 {
        self.version(c)
    }
    fn has_line_of_sight(&self, from: Vec3, to: Vec3) -> bool {
        self.visible(from, to)
    }
    fn is_reserved(&self, target: EntityId) -> Option<EntityId> {
        if !self.entities.is_alive(target) {
            return None;
        }
        self.reservations
            .get(&target)
            .filter(|lease| {
                lease.expires_at_tick > self.current_tick && self.entities.is_alive(lease.claimant)
            })
            .map(|lease| lease.claimant)
    }
}
