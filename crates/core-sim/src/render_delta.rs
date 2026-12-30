//! Typed `RenderDelta` stream emitted at the end of every fixed-timestep `sim_tick`
//! (Architecture Section 5.A).
//!
//! The `wgpu` Shell consumes this stream uncapped (60–144+ FPS) with zero lock contention
//! and interpolates entity transforms between `previous` (Tick `N - 1`) and `current` (Tick `N`).

use std::sync::Arc;

use chromaturm_slice_sdk::{
    ChunkCoord, EntityId, ExpressionId, RenderMeshId, SparkEffectEvent, Transform, Vec3,
};
use lib_render_desc::PawnRigSnapshot;

use crate::voxel::{CHUNK_VOLUME, VoxelChunk};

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

/// Stat-driven procedural pawn rig update emitted whenever a pawn's anatomy, augments,
/// or OLED holo-faceplate state changes.
#[derive(Debug, Clone, PartialEq)]
pub struct PawnRigDelta {
    pub entity: EntityId,
    pub rig: PawnRigSnapshot,
}

/// Complete typed delta buffer emitted by the Thin Core at the end of Tick `tick`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RenderDelta {
    pub tick: u64,
    pub dirty_chunks: Vec<DirtyChunkSnapshot>,
    pub transform_updates: Vec<TransformDelta>,
    pub expression_updates: Vec<ExpressionDelta>,
    pub rig_updates: Vec<PawnRigDelta>,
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
            && self.rig_updates.is_empty()
            && self.spawned_renderables.is_empty()
            && self.despawned_entities.is_empty()
            && self.spark_effects.is_empty()
            && self.light_deltas.is_empty()
    }

    /// Deterministic, host-independent estimated serialized wire size in bytes.
    ///
    /// Uses fixed wire widths (independent of target pointer size or struct padding) so
    /// perf work-counter assertions produce identical byte counts across every CPU/CI host.
    pub fn estimated_serialized_bytes(&self) -> u64 {
        const HEADER_BYTES: u64 = 8 + 8 * 4; // tick (u64) + 8 vec length prefixes (u32)
        const CHUNK_VOXEL_BYTES: u64 = (CHUNK_VOLUME as u64) * 2; // u16 VoxelMaterialId per voxel
        const TRANSFORM_BYTES: u64 = 12 + 16 + 12; // Vec3 + Quat + Vec3
        const TRANSFORM_DELTA_BYTES: u64 = 8 + 2 * TRANSFORM_BYTES; // EntityId + prev + curr
        const EXPRESSION_DELTA_BYTES: u64 = 8 + 4 + 4; // EntityId + ExpressionId + atlas_index
        const ENTITY_ID_BYTES: u64 = 8;
        const SPARK_BYTES: u64 = 12 + 4; // Vec3 + f32 intensity
        const LIGHT_DELTA_BYTES: u64 = 12 + 12 + 4 + 4; // pos + rgb + intensity + radius

        let mut total = HEADER_BYTES;

        for dirty in &self.dirty_chunks {
            total = total.saturating_add(12 + 1); // ChunkCoord (3*i32) + Option tag
            if dirty.chunk.is_some() {
                total = total.saturating_add(CHUNK_VOXEL_BYTES);
            }
        }

        total = total.saturating_add((self.transform_updates.len() as u64) * TRANSFORM_DELTA_BYTES);
        total =
            total.saturating_add((self.expression_updates.len() as u64) * EXPRESSION_DELTA_BYTES);
        for rig_delta in &self.rig_updates {
            total = total
                .saturating_add(ENTITY_ID_BYTES)
                .saturating_add(rig_delta.rig.estimated_wire_bytes());
        }

        for spawn in &self.spawned_renderables {
            let mut bytes = ENTITY_ID_BYTES + TRANSFORM_BYTES + 1;
            bytes = bytes.saturating_add(4 + spawn.element_id.len() as u64);
            bytes = bytes.saturating_add(4 + spawn.active_element_id.len() as u64);
            bytes = bytes.saturating_add(4); // tags vec len
            for tag in &spawn.tags {
                bytes = bytes.saturating_add(4 + tag.len() as u64);
            }
            if spawn.mesh.is_some() {
                bytes = bytes.saturating_add(4);
            }
            total = total.saturating_add(bytes);
        }

        total = total.saturating_add((self.despawned_entities.len() as u64) * ENTITY_ID_BYTES);
        total = total.saturating_add((self.spark_effects.len() as u64) * SPARK_BYTES);
        total = total.saturating_add((self.light_deltas.len() as u64) * LIGHT_DELTA_BYTES);

        total
    }
}
