//! Deterministic Fixed-Timestep Simulation Kernel (`sim_tick`).
//!
//! Coordinates:
//! - Atomic tick-barrier slice mounting/unmounting (Section 7.C)
//! - Tick-batched Central Event Bus (1 crossing per active slice per tick, Section 4)
//! - Deterministic load-order command application
//! - Generational `EntityRegistry`, `32x32x32` `VoxelGrid`, `InMemoryTypedStore`,
//!   `FallbackRegistry` + non-destructive tombstones, and typed `RenderDelta` emission.

use std::collections::BTreeMap;

use chromaturm_slice_sdk::{
    CoreCommand, CoreEvent, EntityId, EntityMovedEvent, EntitySpawnedEvent,
    ExpressionChangedEvent, ItemDispensedEvent, NeedChangedEvent, Slice, SliceError, Snapshot,
    Vec3, VoxelChangedEvent,
};

use crate::bus::{CommandBatch, EventBus};
use crate::entity::EntityRegistry;
use crate::fallback::{EntityTombstone, FallbackRegistry, RemovalWarning};
use crate::render_delta::{ExpressionDelta, LightDelta, RenderDelta, RenderableSpawn, TransformDelta};
use crate::typed_store::InMemoryTypedStore;
use crate::voxel::VoxelGrid;

/// Configuration for the fixed-timestep simulation loop.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SimulationConfig {
    /// Fixed simulation ticks per second (target 20–30 Hz per Architecture Section 2 & 5.A).
    pub tick_hz: u32,
    /// Safety cap on catch-up ticks processed in a single `advance()` call.
    pub max_ticks_per_frame: u32,
}

impl Default for SimulationConfig {
    fn default() -> Self {
        Self {
            tick_hz: 20,
            max_ticks_per_frame: 5,
        }
    }
}

impl SimulationConfig {
    pub fn fixed_dt(&self) -> f64 {
        1.0 / f64::from(self.tick_hz.max(1))
    }
}

#[derive(Debug)]
enum PendingSliceOp {
    Mount(Box<dyn Slice>),
    Unmount(String),
}

/// Deterministic headless Thin Core simulation.
#[derive(Debug)]
pub struct Simulation {
    config: SimulationConfig,
    tick: u64,
    accumulator: f64,
    entities: EntityRegistry,
    voxels: VoxelGrid,
    bus: EventBus,
    store: InMemoryTypedStore,
    fallbacks: FallbackRegistry,
    /// Active slices stored in deterministic load order.
    slices: Vec<Box<dyn Slice>>,
    /// Queued slice mount/unmount operations applied atomically at the next tick barrier.
    pending_slice_ops: Vec<PendingSliceOp>,
    /// Last saved snapshots for unmounted slices (preserved for non-destructive tombstoning).
    dormant_slice_snapshots: BTreeMap<String, Snapshot>,
    /// External commands pushed by the Thin Wrapper (e.g. `egui` / `winit` player input)
    /// applied before slice commands on the next tick.
    external_commands: Vec<CoreCommand>,
}

impl Default for Simulation {
    fn default() -> Self {
        Self::new(SimulationConfig::default())
    }
}

impl Simulation {
    pub fn new(config: SimulationConfig) -> Self {
        Self {
            config,
            tick: 0,
            accumulator: 0.0,
            entities: EntityRegistry::new(),
            voxels: VoxelGrid::new(),
            bus: EventBus::new(),
            store: InMemoryTypedStore::new(),
            fallbacks: FallbackRegistry::new(),
            slices: Vec::new(),
            pending_slice_ops: Vec::new(),
            dormant_slice_snapshots: BTreeMap::new(),
            external_commands: Vec::new(),
        }
    }

    pub const fn config(&self) -> SimulationConfig {
        self.config
    }

    pub const fn tick(&self) -> u64 {
        self.tick
    }

    pub fn entities(&self) -> &EntityRegistry {
        &self.entities
    }

    pub fn voxels(&self) -> &VoxelGrid {
        &self.voxels
    }

    pub fn store(&self) -> &InMemoryTypedStore {
        &self.store
    }

    pub fn store_mut(&mut self) -> &mut InMemoryTypedStore {
        &mut self.store
    }

    pub fn fallbacks(&self) -> &FallbackRegistry {
        &self.fallbacks
    }

    pub fn active_slice_ids(&self) -> Vec<&'static str> {
        self.slices.iter().map(|s| s.id()).collect()
    }

    /// Mounts a slice immediately (typically during initial setup before the tick loop starts).
    pub fn mount_slice(&mut self, slice: Box<dyn Slice>) -> Result<(), SliceError> {
        self.apply_mount_slice(slice)
    }

    /// Queues a slice to be mounted atomically at the next tick barrier (Section 7.C).
    pub fn queue_mount_slice(&mut self, slice: Box<dyn Slice>) {
        self.pending_slice_ops.push(PendingSliceOp::Mount(slice));
    }

    /// Queues a slice to be unmounted atomically at the next tick barrier (Section 7.C/D).
    pub fn queue_unmount_slice(&mut self, slice_id: impl Into<String>) {
        self.pending_slice_ops
            .push(PendingSliceOp::Unmount(slice_id.into()));
    }

    /// Enqueues a typed command from the Thin Wrapper (`winit` / `egui`) for the upcoming tick.
    pub fn enqueue_command(&mut self, command: CoreCommand) {
        self.external_commands.push(command);
    }

    /// Enqueues a typed event directly onto the bus for the upcoming tick.
    pub fn enqueue_event(&mut self, event: CoreEvent) {
        self.bus.enqueue_next(event);
    }

    /// Computes non-destructive removal warnings if `slice_id` were to be removed.
    pub fn preview_slice_removal(&self, slice_id: &str) -> Vec<RemovalWarning> {
        let mut counts: BTreeMap<String, usize> = BTreeMap::new();
        for entity in self.entities.iter() {
            if self.fallbacks.live_owner(&entity.element_id) == Some(slice_id) {
                *counts.entry(entity.element_id.clone()).or_default() += 1;
            }
        }
        // Build a preview registry with the slice removed to compute exact fallback targets.
        let mut warnings = Vec::new();
        for (element_id, affected_entities) in counts {
            let resolved_fallback = self.preview_fallback_without(slice_id, &element_id);
            warnings.push(RemovalWarning {
                original_element_id: element_id,
                resolved_fallback,
                affected_entities,
            });
        }
        warnings
    }

    fn preview_fallback_without(&self, excluded_slice: &str, element_id: &str) -> String {
        let mut tmp = FallbackRegistry::new();
        for s in &self.slices {
            tmp.register_slice(s.id(), s.registered_elements());
        }
        tmp.unregister_slice(excluded_slice);
        tmp.resolve(element_id).active_id()
    }

    /// Permanently strips dormant tombstones and converts entities to their resolved fallback.
    pub fn purge_tombstones(&mut self) -> usize {
        self.dormant_slice_snapshots.clear();
        self.entities.purge_tombstones()
    }

    /// Advances the fixed-timestep accumulator by `dt_seconds` and returns any emitted `RenderDelta`s.
    pub fn advance(&mut self, dt_seconds: f64) -> Vec<RenderDelta> {
        self.accumulator += dt_seconds.max(0.0);
        let fixed_dt = self.config.fixed_dt();
        let mut deltas = Vec::new();
        let mut steps = 0;
        while self.accumulator >= fixed_dt && steps < self.config.max_ticks_per_frame {
            self.accumulator -= fixed_dt;
            deltas.push(self.sim_tick());
            steps += 1;
        }
        deltas
    }

    /// Fractional interpolation alpha in `[0.0, 1.0)` for the Shell renderer.
    pub fn interpolation_alpha(&self) -> f32 {
        (self.accumulator / self.config.fixed_dt()).clamp(0.0, 1.0) as f32
    }

    /// Executes exactly one deterministic simulation tick and emits a typed [`RenderDelta`].
    pub fn sim_tick(&mut self) -> RenderDelta {
        let current_tick = self.tick;
        let mut delta = RenderDelta::new(current_tick);

        // 1. Atomic tick-barrier mounting/unmounting (zero mid-tick race conditions).
        let pending = std::mem::take(&mut self.pending_slice_ops);
        for op in pending {
            match op {
                PendingSliceOp::Mount(slice) => {
                    let _ = self.apply_mount_slice(slice);
                }
                PendingSliceOp::Unmount(slice_id) => {
                    self.apply_unmount_slice(&slice_id);
                }
            }
        }

        // 2. Collect and publish Tick N events on the central bus.
        self.bus.begin_tick(current_tick);

        // 3. Process each active slice in deterministic load order (1 crossing per slice).
        let mut command_batches: Vec<CommandBatch> = Vec::with_capacity(self.slices.len() + 1);
        let mut slice_emitted_events: Vec<CoreEvent> = Vec::new();

        if !self.external_commands.is_empty() {
            command_batches.push(CommandBatch {
                slice_id: "shell".to_string(),
                commands: std::mem::take(&mut self.external_commands),
            });
        }

        for slice in &mut self.slices {
            let batch = self.bus.filter_for_topics(slice.subscriptions());
            let output = slice.on_tick(current_tick, &batch, &mut self.store);
            if !output.commands.is_empty() {
                command_batches.push(CommandBatch {
                    slice_id: slice.id().to_string(),
                    commands: output.commands,
                });
            }
            if !output.events.is_empty() {
                slice_emitted_events.extend(output.events);
            }
        }

        // 4. Apply all commands in deterministic load order, updating Core tables and RenderDelta.
        for batch in command_batches {
            for cmd in batch.commands {
                self.apply_command(cmd, &mut delta);
            }
        }

        // 5. Queue slice-emitted events for Tick N+1.
        self.bus.extend_next(slice_emitted_events);

        // 6. Drain dirty voxel chunks into RenderDelta and advance tick counter.
        delta.dirty_chunks = self.voxels.take_dirty_chunks();
        self.tick += 1;

        delta
    }

    fn apply_mount_slice(&mut self, mut slice: Box<dyn Slice>) -> Result<(), SliceError> {
        let slice_id = slice.id().to_string();

        // Replace existing slice with the same ID if hot-reloading.
        if let Some(pos) = self.slices.iter().position(|s| s.id() == slice_id) {
            let mut old = self.slices.remove(pos);
            if let Ok(snap) = old.save() {
                self.dormant_slice_snapshots
                    .insert(slice_id.clone(), snap);
            }
            old.on_unload();
            self.fallbacks.unregister_slice(&slice_id);
        }

        slice.on_load(&mut self.store)?;
        if let Some(saved) = self.dormant_slice_snapshots.remove(&slice_id) {
            slice.load(saved)?;
        }

        let elements = slice.registered_elements();
        self.fallbacks.register_slice(&slice_id, elements);
        self.slices.push(slice);

        // Restore any tombstoned entities belonging to this slice.
        for entity in self.entities.iter_mut() {
            if let Some(tombstone) = &entity.tombstone
                && tombstone.owner_slice_id == slice_id
            {
                let resolved = self.fallbacks.resolve(&tombstone.original_element_id);
                if resolved.is_live() {
                    entity.element_id = tombstone.original_element_id.clone();
                    entity.active_element_id = resolved.active_id();
                    entity.tombstone = None;
                }
            }
        }

        self.bus.enqueue_next(CoreEvent::SliceMounted(slice_id));
        Ok(())
    }

    fn apply_unmount_slice(&mut self, slice_id: &str) {
        let Some(pos) = self.slices.iter().position(|s| s.id() == slice_id) else {
            return;
        };
        let mut removed = self.slices.remove(pos);
        let blob = removed
            .save()
            .map(|snap| {
                let bytes = snap.payload.clone();
                self.dormant_slice_snapshots
                    .insert(slice_id.to_string(), snap);
                bytes
            })
            .unwrap_or_default();
        removed.on_unload();

        let removed_elements = self.fallbacks.unregister_slice(slice_id);

        // Non-destructively tombstone entities owned by the removed slice and project fallbacks.
        for entity in self.entities.iter_mut() {
            let original = entity
                .tombstone
                .as_ref()
                .map_or(entity.element_id.as_str(), |t| t.original_element_id.as_str())
                .to_string();

            let owned_by_removed = removed_elements.iter().any(|id| id == &original)
                || self.fallbacks.known_owner(&original) == Some(slice_id);

            if owned_by_removed {
                let resolved = self.fallbacks.resolve(&original);
                let active_id = resolved.active_id();
                entity.active_element_id = active_id.clone();
                if entity.tombstone.is_none() {
                    entity.tombstone = Some(EntityTombstone {
                        original_element_id: original,
                        owner_slice_id: slice_id.to_string(),
                        serialized_blob: blob.clone(),
                        resolved_fallback: active_id,
                    });
                } else if let Some(tomb) = &mut entity.tombstone {
                    tomb.resolved_fallback = active_id;
                }
            } else if entity.tombstone.is_some() {
                // Re-resolve already tombstoned entities in case their fallback slice was removed.
                let resolved = self.fallbacks.resolve(&original);
                let active_id = resolved.active_id();
                entity.active_element_id = active_id.clone();
                if let Some(tomb) = &mut entity.tombstone {
                    tomb.resolved_fallback = active_id;
                }
            }
        }

        self.bus
            .enqueue_next(CoreEvent::SliceUnmounted(slice_id.to_string()));
    }

    fn apply_command(&mut self, command: CoreCommand, delta: &mut RenderDelta) {
        match command {
            CoreCommand::SpawnEntity(cmd) => {
                let resolved = self.fallbacks.resolve(&cmd.element_id);
                let active_id = resolved.active_id();
                let entity = self.entities.spawn(
                    cmd.element_id.clone(),
                    active_id.clone(),
                    cmd.transform,
                    cmd.mesh,
                );
                delta.spawned_renderables.push(RenderableSpawn {
                    entity,
                    element_id: cmd.element_id.clone(),
                    active_element_id: active_id,
                    transform: cmd.transform,
                    mesh: cmd.mesh,
                });
                self.bus.enqueue_next(CoreEvent::EntitySpawned(EntitySpawnedEvent {
                    entity,
                    element_id: cmd.element_id,
                    transform: cmd.transform,
                    mesh: cmd.mesh,
                }));
            }
            CoreCommand::DespawnEntity(id) => {
                if self.entities.despawn(id).is_some() {
                    delta.despawned_entities.push(id);
                    self.bus.enqueue_next(CoreEvent::EntityDespawned(id));
                }
            }
            CoreCommand::SetVoxel(cmd) => {
                let (old_material, changed) = self.voxels.set(cmd.pos, cmd.material);
                if changed {
                    self.bus.enqueue_next(CoreEvent::VoxelChanged(VoxelChangedEvent {
                        pos: cmd.pos,
                        old_material,
                        new_material: cmd.material,
                    }));
                }
            }
            CoreCommand::MoveEntity(cmd) => {
                if let Some(record) = self.entities.get_mut(cmd.entity) {
                    let from = record.transform;
                    record.prev_transform = from;
                    record.transform = cmd.transform;
                    delta.transform_updates.push(TransformDelta {
                        entity: cmd.entity,
                        previous: from,
                        current: cmd.transform,
                    });
                    self.bus.enqueue_next(CoreEvent::EntityMoved(EntityMovedEvent {
                        entity: cmd.entity,
                        from,
                        to: cmd.transform,
                    }));
                }
            }
            CoreCommand::ModifyNeed(cmd) => {
                if let Some(record) = self.entities.get_mut(cmd.entity) {
                    let entry = record.needs.entry(cmd.need).or_insert(100.0);
                    *entry = (*entry + cmd.delta).clamp(0.0, 100.0);
                    let new_value = *entry;
                    self.bus.enqueue_next(CoreEvent::NeedChanged(NeedChangedEvent {
                        entity: cmd.entity,
                        need: cmd.need,
                        delta: cmd.delta,
                        new_value,
                    }));
                }
            }
            CoreCommand::DispenseItem(cmd) => {
                if self.entities.is_alive(cmd.dispenser) && self.entities.is_alive(cmd.recipient) {
                    let position = self
                        .entities
                        .get(cmd.dispenser)
                        .map_or(Vec3::ZERO, |r| r.transform.position);
                    self.bus
                        .enqueue_next(CoreEvent::ItemDispensed(ItemDispensedEvent {
                            dispenser: cmd.dispenser,
                            recipient: cmd.recipient,
                            item_element_id: cmd.item_element_id,
                            position,
                        }));
                }
            }
            CoreCommand::EmitSpark(spark) => {
                delta.spark_effects.push(spark);
                delta.light_deltas.push(LightDelta {
                    position: spark.position,
                    color_rgb: [0.3, 0.85, 1.0],
                    intensity: spark.intensity * 4.0,
                    radius: 3.5,
                });
                self.bus.enqueue_next(CoreEvent::SparkEffect(spark));
            }
            CoreCommand::SetExpression(expr) => {
                if let Some(record) = self.entities.get_mut(expr.entity) {
                    record.expression = expr.expression;
                    delta.expression_updates.push(ExpressionDelta {
                        entity: expr.entity,
                        expression: expr.expression,
                        atlas_index: expr.expression.atlas_index(),
                    });
                    self.bus
                        .enqueue_next(CoreEvent::ExpressionChanged(ExpressionChangedEvent {
                            entity: expr.entity,
                            expression: expr.expression,
                        }));
                }
            }
        }
    }

    /// Convenience helper returning all currently alive entity IDs in deterministic order.
    pub fn entity_ids(&self) -> Vec<EntityId> {
        self.entities.iter().map(|r| r.id).collect()
    }
}
