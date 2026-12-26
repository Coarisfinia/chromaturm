//! Decoupled `RenderDelta` consumer & transform interpolator (Architecture Section 5.A).
//!
//! In Step 2 this feeds `wgpu` megabuffer chunk uploads, GPU-instanced colonist
//! transforms, 2D face-atlas expression offsets, and Clustered Forward+ neon lights.

use std::collections::{BTreeMap, BTreeSet};

use chromaturm_core::{
    ChunkCoord, EntityId, ExpressionId, LightDelta, RenderDelta, RenderMeshId, SparkEffectEvent,
    Transform,
};

#[derive(Debug, Clone, PartialEq)]
pub struct InterpolatedRenderable {
    pub element_id: String,
    pub active_element_id: String,
    pub prev_transform: Transform,
    pub curr_transform: Transform,
    pub mesh: Option<RenderMeshId>,
    pub expression: ExpressionId,
    pub expression_atlas_index: u32,
}

/// Stateful Shell-side mirror driven exclusively by [`RenderDelta`] packets.
#[derive(Debug, Default)]
pub struct RenderDeltaConsumer {
    last_tick: Option<u64>,
    cutaway_y: i32,
    pending_remesh_chunks: BTreeSet<ChunkCoord>,
    renderables: BTreeMap<EntityId, InterpolatedRenderable>,
    recent_sparks: Vec<SparkEffectEvent>,
    active_lights: Vec<LightDelta>,
    total_deltas_consumed: u64,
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

    pub const fn last_tick(&self) -> Option<u64> {
        self.last_tick
    }

    pub const fn total_deltas_consumed(&self) -> u64 {
        self.total_deltas_consumed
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

    /// Consumes a single tick's typed [`RenderDelta`] with zero lock contention.
    pub fn consume(&mut self, delta: RenderDelta) {
        self.last_tick = Some(delta.tick);
        self.total_deltas_consumed += 1;

        for coord in delta.dirty_chunks {
            self.pending_remesh_chunks.insert(coord);
        }

        for spawn in delta.spawned_renderables {
            self.renderables.insert(
                spawn.entity,
                InterpolatedRenderable {
                    element_id: spawn.element_id,
                    active_element_id: spawn.active_element_id,
                    prev_transform: spawn.transform,
                    curr_transform: spawn.transform,
                    mesh: spawn.mesh,
                    expression: ExpressionId::Neutral,
                    expression_atlas_index: ExpressionId::Neutral.atlas_index(),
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

        self.recent_sparks = delta.spark_effects;
        self.active_lights = delta.light_deltas;
    }

    /// Drains chunk coordinates queued for async Binary Greedy Meshing in `wgpu`.
    pub fn drain_remesh_queue(&mut self) -> Vec<ChunkCoord> {
        let out: Vec<ChunkCoord> = self.pending_remesh_chunks.iter().copied().collect();
        self.pending_remesh_chunks.clear();
        out
    }

    /// Computes a smoothly interpolated transform for frame `alpha` in `[0.0, 1.0]`.
    pub fn interpolated_transform(&self, entity: EntityId, alpha: f32) -> Option<Transform> {
        let entry = self.renderables.get(&entity)?;
        Some(entry.prev_transform.interpolate(entry.curr_transform, alpha))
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
            element_id: "slice_movement:runner_pawn".into(),
            active_element_id: "slice_movement:runner_pawn".into(),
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
}
