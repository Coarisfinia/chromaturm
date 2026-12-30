//! Decoupled `RenderDelta` consumer, COW chunk snapshot cache & transform interpolator
//! (Architecture Section 5.A).
//!
//! Never reads `Simulation::voxels()` directly: every voxel chunk seen by the mesher
//! and renderer arrives via [`chromaturm_core::RenderDelta::dirty_chunks`] as a
//! copy-on-write `Option<Arc<VoxelChunk>>` snapshot.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use chromaturm_core::{
    ChunkCoord, DirtyChunkSnapshot, EntityId, ExpressionId, LightDelta, RenderDelta, RenderMeshId,
    SparkEffectEvent, Transform, VoxelChunk, VoxelMaterialId, VoxelPos, world_to_chunk_and_local,
};
use lib_render_desc::PawnRigSnapshot;

use crate::renderer::FrameStats;

/// Shell-owned read-only cache of copy-on-write [`VoxelChunk`] snapshots received via `RenderDelta`.
#[derive(Debug, Clone, Default)]
pub struct ChunkSnapshotCache {
    chunks: BTreeMap<ChunkCoord, Arc<VoxelChunk>>,
}

impl ChunkSnapshotCache {
    pub fn new() -> Self {
        Self::default()
    }

    /// Builds a cache directly from an iterator of [`DirtyChunkSnapshot`] entries (handy for tests).
    pub fn from_snapshots(snapshots: impl IntoIterator<Item = DirtyChunkSnapshot>) -> Self {
        let mut cache = Self::new();
        for snap in snapshots {
            cache.apply_snapshot(snap);
        }
        cache
    }

    /// Inserts or evicts a chunk snapshot delivered by `RenderDelta::dirty_chunks`.
    pub fn apply_snapshot(&mut self, snapshot: DirtyChunkSnapshot) {
        match snapshot.chunk {
            Some(chunk) => {
                self.chunks.insert(snapshot.coord, chunk);
            }
            None => {
                self.chunks.remove(&snapshot.coord);
            }
        }
    }

    /// Inserts or replaces a single chunk snapshot directly.
    pub fn insert(&mut self, coord: ChunkCoord, chunk: Arc<VoxelChunk>) {
        self.chunks.insert(coord, chunk);
    }

    /// Removes a chunk from the cache.
    pub fn remove(&mut self, coord: ChunkCoord) {
        self.chunks.remove(&coord);
    }

    pub fn chunk(&self, coord: ChunkCoord) -> Option<&VoxelChunk> {
        self.chunks.get(&coord).map(Arc::as_ref)
    }

    pub fn get(&self, pos: VoxelPos) -> VoxelMaterialId {
        let (coord, (lx, ly, lz)) = world_to_chunk_and_local(pos);
        self.chunks
            .get(&coord)
            .map_or(0, |chunk| chunk.get(lx, ly, lz))
    }

    pub fn chunk_count(&self) -> usize {
        self.chunks.len()
    }

    pub fn solid_voxel_count(&self) -> usize {
        self.chunks.values().map(|c| c.non_empty_count()).sum()
    }

    /// Returns the highest solid voxel `y` in column `(x, z)` at or below `max_y`.
    pub fn highest_solid_y_in_column(&self, x: i32, z: i32, max_y: i32) -> Option<i32> {
        (0..=max_y)
            .rev()
            .find(|&y| self.get(VoxelPos::new(x, y, z)) != 0)
    }

    /// Computes the tight world-space `(min, max)` inclusive bounds of all solid voxels
    /// across cached chunks, or `None` if no solid voxels exist.
    pub fn voxel_bounds(&self) -> Option<(VoxelPos, VoxelPos)> {
        let mut min_x = i32::MAX;
        let mut min_y = i32::MAX;
        let mut min_z = i32::MAX;
        let mut max_x = i32::MIN;
        let mut max_y = i32::MIN;
        let mut max_z = i32::MIN;
        let mut found = false;

        let size = chromaturm_core::CHUNK_SIZE;
        for (&coord, chunk) in &self.chunks {
            if chunk.is_empty() {
                continue;
            }
            let base_x = coord.x * size as i32;
            let base_y = coord.y * size as i32;
            let base_z = coord.z * size as i32;
            for lz in 0..size {
                let wz = base_z + lz as i32;
                for ly in 0..size {
                    let wy = base_y + ly as i32;
                    for lx in 0..size {
                        if chunk.get(lx, ly, lz) != 0 {
                            let wx = base_x + lx as i32;
                            min_x = min_x.min(wx);
                            min_y = min_y.min(wy);
                            min_z = min_z.min(wz);
                            max_x = max_x.max(wx);
                            max_y = max_y.max(wy);
                            max_z = max_z.max(wz);
                            found = true;
                        }
                    }
                }
            }
        }

        found.then_some((
            VoxelPos::new(min_x, min_y, min_z),
            VoxelPos::new(max_x, max_y, max_z),
        ))
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct InterpolatedRenderable {
    pub element_id: String,
    pub active_element_id: String,
    pub tags: Vec<String>,
    pub prev_transform: Transform,
    pub curr_transform: Transform,
    pub mesh: Option<RenderMeshId>,
    pub expression: ExpressionId,
    pub expression_atlas_index: u32,
    pub procedural_rig: Option<PawnRigSnapshot>,
}

/// Shell-side rendering & chunk-remeshing performance telemetry wired into [`crate::ui::PerfAnalyzerPanel`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RenderPerfMetrics {
    /// Duration of the most recent chunk remesh pass in microseconds.
    pub last_remesh_us: u64,
    /// Duration of the most recent rendered frame in microseconds.
    pub last_render_us: u64,
    /// Number of dirty chunks delivered in the most recent `RenderDelta`.
    pub last_dirty_chunks: usize,
    /// Cumulative number of dirty chunks remeshed across the session.
    pub total_chunks_remeshed: u64,
    /// Triangles submitted on the most recent frame.
    pub last_triangles_submitted: usize,
    /// Dynamic entities drawn on the most recent frame.
    pub last_dynamic_entities: usize,
    /// Active point lights uploaded on the most recent frame.
    pub last_active_lights: usize,
}

/// Stateful Shell-side mirror driven exclusively by [`RenderDelta`] packets.
#[derive(Debug, Default)]
pub struct RenderDeltaConsumer {
    last_tick: Option<u64>,
    cutaway_y: i32,
    front_cutaway_z: Option<i32>,
    chunks: ChunkSnapshotCache,
    pending_remesh_chunks: BTreeSet<ChunkCoord>,
    renderables: BTreeMap<EntityId, InterpolatedRenderable>,
    recent_sparks: Vec<SparkEffectEvent>,
    active_lights: Vec<LightDelta>,
    total_deltas_consumed: u64,
    render_perf: RenderPerfMetrics,
}

impl RenderDeltaConsumer {
    pub fn new(initial_cutaway_y: i32) -> Self {
        Self {
            cutaway_y: initial_cutaway_y,
            ..Self::default()
        }
    }

    pub const fn cutaway_y(&self) -> i32 {
        self.cutaway_y
    }

    pub fn set_cutaway_y(&mut self, y: i32) {
        self.cutaway_y = y;
    }

    pub const fn front_cutaway_z(&self) -> Option<i32> {
        self.front_cutaway_z
    }

    pub fn set_front_cutaway_z(&mut self, z: Option<i32>) {
        self.front_cutaway_z = z;
    }

    pub const fn last_tick(&self) -> Option<u64> {
        self.last_tick
    }

    pub const fn total_deltas_consumed(&self) -> u64 {
        self.total_deltas_consumed
    }

    pub fn chunks(&self) -> &ChunkSnapshotCache {
        &self.chunks
    }

    pub fn solid_voxel_count(&self) -> usize {
        self.chunks.solid_voxel_count()
    }

    pub fn renderable_count(&self) -> usize {
        self.renderables.len()
    }

    pub fn renderable(&self, entity: EntityId) -> Option<&InterpolatedRenderable> {
        self.renderables.get(&entity)
    }

    pub fn renderables(&self) -> &BTreeMap<EntityId, InterpolatedRenderable> {
        &self.renderables
    }

    pub fn recent_sparks(&self) -> &[SparkEffectEvent] {
        &self.recent_sparks
    }

    pub fn active_lights(&self) -> &[LightDelta] {
        &self.active_lights
    }

    pub const fn render_perf(&self) -> RenderPerfMetrics {
        self.render_perf
    }

    /// Records the measured CPU/GPU chunk remesh duration for `chunks_remeshed` dirty chunks.
    pub fn record_remesh_us(&mut self, remesh_us: u64, chunks_remeshed: usize) {
        self.render_perf.last_remesh_us = remesh_us;
        self.render_perf.total_chunks_remeshed = self
            .render_perf
            .total_chunks_remeshed
            .saturating_add(chunks_remeshed as u64);
    }

    /// Records frame render & remesh metrics from a [`RendererBackend::render_frame`] call.
    pub fn record_frame_stats(&mut self, stats: FrameStats) {
        self.render_perf.last_render_us = stats.render_us;
        if stats.remesh_us > 0 {
            self.render_perf.last_remesh_us = stats.remesh_us;
        }
        self.render_perf.last_triangles_submitted = stats.triangles_submitted;
        self.render_perf.last_dynamic_entities = stats.dynamic_entities;
        self.render_perf.last_active_lights = stats.active_lights;
    }

    /// Consumes a single tick's typed [`RenderDelta`] with zero lock contention.
    pub fn consume(&mut self, delta: RenderDelta) {
        self.last_tick = Some(delta.tick);
        self.total_deltas_consumed += 1;
        self.render_perf.last_dirty_chunks = delta.dirty_chunks.len();

        for dirty in delta.dirty_chunks {
            let coord = dirty.coord;
            self.chunks.apply_snapshot(dirty);
            self.pending_remesh_chunks.insert(coord);
        }

        for spawn in delta.spawned_renderables {
            self.renderables.insert(
                spawn.entity,
                InterpolatedRenderable {
                    element_id: spawn.element_id,
                    active_element_id: spawn.active_element_id,
                    tags: spawn.tags,
                    prev_transform: spawn.transform,
                    curr_transform: spawn.transform,
                    mesh: spawn.mesh,
                    expression: ExpressionId::Neutral,
                    expression_atlas_index: ExpressionId::Neutral.atlas_index(),
                    procedural_rig: None,
                },
            );
        }

        for id in delta.despawned_entities {
            self.renderables.remove(&id);
        }

        for t in delta.transform_updates {
            if let Some(entry) = self.renderables.get_mut(&t.entity) {
                entry.prev_transform = t.previous;
                entry.curr_transform = t.current;
            }
        }

        for expr in delta.expression_updates {
            if let Some(entry) = self.renderables.get_mut(&expr.entity) {
                entry.expression = expr.expression;
                entry.expression_atlas_index = expr.atlas_index;
            }
        }

        for rig_update in delta.rig_updates {
            if let Some(entry) = self.renderables.get_mut(&rig_update.entity) {
                entry.procedural_rig = Some(rig_update.rig);
            }
        }

        self.recent_sparks = delta.spark_effects;
        self.active_lights = delta.light_deltas;
    }

    /// Drains chunk coordinates queued for incremental remeshing.
    pub fn drain_remesh_queue(&mut self) -> Vec<ChunkCoord> {
        let out: Vec<ChunkCoord> = self.pending_remesh_chunks.iter().copied().collect();
        self.pending_remesh_chunks.clear();
        out
    }

    /// Computes a smoothly interpolated transform for frame `alpha` in `[0.0, 1.0]`.
    pub fn interpolated_transform(&self, entity: EntityId, alpha: f32) -> Option<Transform> {
        let entry = self.renderables.get(&entity)?;
        Some(
            entry
                .prev_transform
                .interpolate(entry.curr_transform, alpha),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chromaturm_core::{RenderableSpawn, TransformDelta, Vec3};

    #[test]
    fn interpolates_transforms_between_simulation_ticks() {
        let mut consumer = RenderDeltaConsumer::new(8);
        let entity = EntityId::new(0, 1);

        let mut d0 = RenderDelta::new(0);
        d0.spawned_renderables.push(RenderableSpawn {
            entity,
            element_id: "test:pawn".into(),
            active_element_id: "test:pawn".into(),
            tags: vec!["pawn".into()],
            transform: Transform::from_xyz(0.0, 0.0, 0.0),
            mesh: None,
        });
        consumer.consume(d0);

        let mut d1 = RenderDelta::new(1);
        d1.transform_updates.push(TransformDelta {
            entity,
            previous: Transform::from_xyz(0.0, 0.0, 0.0),
            current: Transform::from_xyz(10.0, 0.0, 0.0),
        });
        consumer.consume(d1);

        let mid = consumer.interpolated_transform(entity, 0.5).unwrap();
        assert_eq!(mid.position, Vec3::new(5.0, 0.0, 0.0));
    }

    #[test]
    fn caches_and_evicts_cow_chunk_snapshots_from_render_delta() {
        let mut consumer = RenderDeltaConsumer::new(16);
        let coord = ChunkCoord::new(0, 0, 0);

        let mut chunk = VoxelChunk::new();
        chunk.set(2, 3, 4, 5);
        let mut d0 = RenderDelta::new(0);
        d0.dirty_chunks.push(DirtyChunkSnapshot {
            coord,
            chunk: Some(Arc::new(chunk)),
        });
        consumer.consume(d0);

        assert_eq!(consumer.solid_voxel_count(), 1);
        assert_eq!(consumer.chunks().get(VoxelPos::new(2, 3, 4)), 5);
        assert_eq!(consumer.drain_remesh_queue(), vec![coord]);

        let mut d1 = RenderDelta::new(1);
        d1.dirty_chunks
            .push(DirtyChunkSnapshot { coord, chunk: None });
        consumer.consume(d1);

        assert_eq!(consumer.solid_voxel_count(), 0);
        assert_eq!(consumer.chunks().chunk_count(), 0);
        assert_eq!(consumer.drain_remesh_queue(), vec![coord]);
    }
}
