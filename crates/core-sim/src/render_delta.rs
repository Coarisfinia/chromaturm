//! Typed `RenderDelta` stream emitted at the end of every fixed-timestep `sim_tick`
//! (Architecture Section 5.A).
//!
//! The `wgpu` Shell consumes this stream uncapped (60–144+ FPS) with zero lock contention
//! and interpolates entity transforms between `previous` (Tick `N - 1`) and `current` (Tick `N`).

use std::sync::Arc;

use chromaturm_slice_sdk::{
    ChunkCoord, EntityId, ExpressionId, RenderMeshId, SparkEffectEvent, Transform, Vec3,
};

use crate::voxel::VoxelChunk;

/// Copy-on-write voxel chunk snapshot shipped inside [`RenderDelta::dirty_chunks`].
///
/// `chunk` is `None` when all voxels in `coord` were cleared to air so the Shell
/// can evict any cached mesh/chunk state without ever touching `Simulation::voxels()`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DirtyChunkSnapshot {
    pub coord: ChunkCoord,
    pub chunk: Option<Arc<VoxelChunk>>,
}

/// Per-entity transform update carrying both Tick `N-1` and Tick `N` poses for interpolation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TransformDelta {
    pub entity: EntityId,
    pub previous: Transform,
    pub current: Transform,
}

/// 2D face-atlas expression change emitted when a slice updates a colonist's expression.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExpressionDelta {
    pub entity: EntityId,
    pub expression: ExpressionId,
    pub atlas_index: u32,
}

/// Renderable entity spawn payload for the Shell's GPU instance buffers.
#[derive(Debug, Clone, PartialEq)]
pub struct RenderableSpawn {
    pub entity: EntityId,
    pub element_id: String,
    pub active_element_id: String,
    pub tags: Vec<String>,
    pub transform: Transform,
    pub mesh: Option<RenderMeshId>,
}

/// Dynamic cyberpunk point/neon light delta for Clustered Forward+ & voxel RGB propagation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LightDelta {
    pub position: Vec3,
    pub color_rgb: [f32; 3],
    pub intensity: f32,
    pub radius: f32,
}

/// Complete typed delta buffer emitted by the Thin Core at the end of Tick `tick`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RenderDelta {
    pub tick: u64,
    pub dirty_chunks: Vec<DirtyChunkSnapshot>,
    pub transform_updates: Vec<TransformDelta>,
    pub expression_updates: Vec<ExpressionDelta>,
    pub spawned_renderables: Vec<RenderableSpawn>,
    pub despawned_entities: Vec<EntityId>,
    pub spark_effects: Vec<SparkEffectEvent>,
    pub light_deltas: Vec<LightDelta>,
}

impl RenderDelta {
    pub fn new(tick: u64) -> Self {
        Self {
            tick,
            ..Self::default()
        }
    }

    pub fn is_empty(&self) -> bool {
        self.dirty_chunks.is_empty()
            && self.transform_updates.is_empty()
            && self.expression_updates.is_empty()
            && self.spawned_renderables.is_empty()
            && self.despawned_entities.is_empty()
            && self.spark_effects.is_empty()
            && self.light_deltas.is_empty()
    }
}
