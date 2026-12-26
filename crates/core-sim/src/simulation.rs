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
    ContractError, ContractTopic, CoreCommand, CoreEvent, ElementRegistration, EntityId,
    EntityMovedEvent, EntitySpawnedEvent, ExpressionChangedEvent, ItemDispensedEvent,
    NeedChangedEvent, Slice, SliceContractEvent, SliceError, Snapshot, Vec3, VoxelChangedEvent,
};

use crate::bus::{CommandBatch, EventBus};
use crate::entity::EntityRegistry;
use crate::fallback::{EntityTombstone, FallbackRegistry, RemovalWarning};
use crate::hot_reload::{AppliedSwapReport, SliceStageQueue, StagedSliceOp, StagedSliceSwap};
use crate::render_delta::{
    ExpressionDelta, LightDelta, RenderDelta, RenderableSpawn, TransformDelta,
};
use crate::typed_store::InMemoryTypedStore;
use crate::voxel::VoxelGrid;
use crate::wasm_host::WasiCapabilityScope;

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
    /// Data-only slices mounted with manifest-declared element registrations.
    data_only_elements: BTreeMap<String, Vec<ElementRegistration>>,
    /// Enforced WASI capability scopes for mounted slices staged via [`SliceStageQueue`].
    active_scopes: BTreeMap<String, WasiCapabilityScope>,
    /// Thread-safe background staging queue drained atomically at the tick barrier.
    stage_queue: SliceStageQueue,
    /// Queued slice mount/unmount operations applied atomically at the next tick barrier.
    pending_slice_ops: Vec<PendingSliceOp>,
    /// Last saved snapshots for unmounted slices (preserved for non-destructive tombstoning).
    dormant_slice_snapshots: BTreeMap<String, Snapshot>,
    /// Reports for staged swaps applied at the most recent tick barrier.
    last_swap_reports: Vec<AppliedSwapReport>,
    /// Tier 4 contract schema mismatches rejected during the most recent tick.
    last_contract_errors: Vec<ContractError>,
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
            data_only_elements: BTreeMap::new(),
            active_scopes: BTreeMap::new(),
            stage_queue: SliceStageQueue::new(),
            pending_slice_ops: Vec::new(),
            dormant_slice_snapshots: BTreeMap::new(),
            last_swap_reports: Vec::new(),
            last_contract_errors: Vec::new(),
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

    pub fn bus(&self) -> &EventBus {
        &self.bus
    }

    /// Returns a cloneable, thread-safe handle to the background hot-reload staging queue.
    pub fn stage_queue(&self) -> SliceStageQueue {
        self.stage_queue.clone()
    }

    /// Returns the enforced [`WasiCapabilityScope`] for a mounted slice, if staged with one.
    pub fn capability_scope(&self, slice_id: &str) -> Option<&WasiCapabilityScope> {
        self.active_scopes.get(slice_id)
    }

    /// Returns swap reports applied at the most recent tick barrier.
    pub fn last_swap_reports(&self) -> &[AppliedSwapReport] {
        &self.last_swap_reports
    }

    /// Returns Tier 4 contract schema mismatches rejected during the most recent tick.
    pub fn last_contract_errors(&self) -> &[ContractError] {
        &self.last_contract_errors
    }

    /// Registers a Tier 4 cross-slice contract schema on the central bus.
    pub fn register_contract(&mut self, topic: ContractTopic) -> Result<(), ContractError> {
        self.bus.register_contract(topic)
    }

    /// Publishes a strongly typed Tier 4 contract event onto the bus for the upcoming tick.
    pub fn publish_contract<E: SliceContractEvent>(
        &mut self,
        event: &E,
    ) -> Result<(), ContractError> {
        self.bus.publish_contract(event)
    }

    pub fn active_slice_ids(&self) -> Vec<&'static str> {
        self.slices.iter().map(|s| s.id()).collect()
    }

    pub fn active_data_only_slice_ids(&self) -> Vec<&str> {
        self.data_only_elements.keys().map(String::as_str).collect()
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
        for (slice_id, elems) in &self.data_only_elements {
            tmp.register_slice(slice_id, elems.clone());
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
        self.last_swap_reports.clear();
        self.last_contract_errors.clear();

        // 1. Atomic tick-barrier mounting/unmounting (zero mid-tick race conditions).
        for swap in self.stage_queue.drain_ready() {
            let report = self.apply_staged_swap(current_tick, swap);
            self.last_swap_reports.push(report);
        }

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
            let batch = self
                .bus
                .filter_for_slice(slice.subscriptions(), slice.contract_subscriptions());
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

        // 5. Queue slice-emitted events for Tick N+1 (verifying Tier 4 contract schema hashes).
        self.bus.extend_next(slice_emitted_events);
        self.last_contract_errors
            .extend(self.bus.take_rejected_contracts());

        // 6. Drain dirty voxel chunks as COW snapshots into RenderDelta and advance tick counter.
        delta.dirty_chunks = self.voxels.take_dirty_chunk_snapshots();
        self.tick += 1;

        delta
    }

    fn apply_staged_swap(&mut self, tick: u64, swap: StagedSliceSwap) -> AppliedSwapReport {
        let mut report = AppliedSwapReport {
            batch_id: swap.batch_id,
            tick,
            mounted: Vec::new(),
            unmounted: Vec::new(),
            errors: Vec::new(),
        };

        for op in swap.ops {
            match op {
                StagedSliceOp::Mount {
                    slice_id,
                    sha256: _,
                    scope,
                    slice,
                } => {
                    if slice.id() != slice_id {
                        report.errors.push(format!(
                            "{slice_id}: staged slice id '{}' does not match expected '{slice_id}'",
                            slice.id()
                        ));
                        continue;
                    }
                    match self.apply_mount_slice(slice) {
                        Ok(()) => {
                            self.active_scopes.insert(slice_id.clone(), scope);
                            report.mounted.push(slice_id);
                        }
                        Err(err) => {
                            report.errors.push(format!("{slice_id}: {err}"));
                        }
                    }
                }
                StagedSliceOp::MountDataOnly {
                    slice_id,
                    sha256: _,
                    elements,
                } => {
                    self.apply_mount_data_only(slice_id.clone(), elements);
                    report.mounted.push(slice_id);
                }
                StagedSliceOp::Unmount { slice_id } => {
                    self.apply_unmount_slice(&slice_id);
                    report.unmounted.push(slice_id);
                }
            }
        }

        report
    }

    fn register_slice_contracts(&mut self, slice: &dyn Slice) -> Result<(), SliceError> {
        let mut registered: Vec<ContractTopic> = Vec::new();
        for &topic in slice
            .published_contracts()
            .iter()
            .chain(slice.contract_subscriptions().iter())
        {
            if let Err(err) = self.bus.register_contract(topic) {
                for prev in registered {
                    self.bus.unregister_contract(prev);
                }
                return Err(SliceError::new(err.to_string()));
            }
            registered.push(topic);
        }
        Ok(())
    }

    fn unregister_slice_contracts(&mut self, slice: &dyn Slice) {
        for &topic in slice
            .published_contracts()
            .iter()
            .chain(slice.contract_subscriptions().iter())
        {
            self.bus.unregister_contract(topic);
        }
    }

    fn restore_tombstones_for_slice(&mut self, slice_id: &str) {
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
    }

    fn apply_mount_data_only(&mut self, slice_id: String, elements: Vec<ElementRegistration>) {
        // If this slice ID was previously mounted as an executable slice, cleanly unload it,
        // release its contracts and capability scope, and preserve its snapshot.
        let mut prev_blob = Vec::new();
        if let Some(pos) = self.slices.iter().position(|s| s.id() == slice_id) {
            let mut old = self.slices.remove(pos);
            self.unregister_slice_contracts(old.as_ref());
            if let Ok(snap) = old.save() {
                prev_blob = snap.payload.clone();
                self.dormant_slice_snapshots.insert(slice_id.clone(), snap);
            }
            old.on_unload();
            self.active_scopes.remove(&slice_id);
        }

        self.fallbacks.register_slice(&slice_id, elements.clone());
        self.data_only_elements.insert(slice_id.clone(), elements);
        self.reconcile_entities_after_slice_update(&slice_id, &prev_blob);
        self.bus.enqueue_next(CoreEvent::SliceMounted(slice_id));
    }

    fn reconcile_entities_after_slice_update(&mut self, slice_id: &str, serialized_blob: &[u8]) {
        self.restore_tombstones_for_slice(slice_id);

        // Any entity previously owned by `slice_id` whose element is no longer registered
        // after a hot-reload (e.g. Wasm -> DataOnly transition) is non-destructively tombstoned.
        for entity in self.entities.iter_mut() {
            let original = entity
                .tombstone
                .as_ref()
                .map_or(entity.element_id.as_str(), |t| {
                    t.original_element_id.as_str()
                })
                .to_string();
            if self.fallbacks.known_owner(&original) == Some(slice_id)
                && self.fallbacks.live_owner(&original).is_none()
            {
                let active_id = self.fallbacks.resolve(&original).active_id();
                entity.active_element_id = active_id.clone();
                if let Some(tomb) = &mut entity.tombstone {
                    tomb.resolved_fallback = active_id;
                } else {
                    entity.tombstone = Some(EntityTombstone {
                        original_element_id: original,
                        owner_slice_id: slice_id.to_string(),
                        serialized_blob: serialized_blob.to_vec(),
                        resolved_fallback: active_id,
                    });
                }
            }
        }
    }

    fn apply_mount_slice(&mut self, mut slice: Box<dyn Slice>) -> Result<(), SliceError> {
        let slice_id = slice.id().to_string();

        // Replace existing slice with the same ID if hot-reloading, keeping a rollback handle.
        let replaced = if let Some(pos) = self.slices.iter().position(|s| s.id() == slice_id) {
            let old = self.slices.remove(pos);
            let old_snap = old.save().ok();
            self.unregister_slice_contracts(old.as_ref());
            Some((pos, old, old_snap))
        } else {
            None
        };

        if let Err(err) = self.register_slice_contracts(slice.as_ref()) {
            if let Some((pos, old, _)) = replaced {
                let _ = self.register_slice_contracts(old.as_ref());
                self.slices.insert(pos, old);
            }
            return Err(err);
        }

        if let Err(err) = slice.on_load(&mut self.store) {
            self.unregister_slice_contracts(slice.as_ref());
            if let Some((pos, old, _)) = replaced {
                let _ = self.register_slice_contracts(old.as_ref());
                self.slices.insert(pos, old);
            }
            return Err(err);
        }

        let snapshot_to_restore = match &replaced {
            Some((_, _, Some(snap))) => Some(snap.clone()),
            _ => self.dormant_slice_snapshots.get(&slice_id).cloned(),
        };

        if let Some(saved) = snapshot_to_restore
            && let Err(err) = slice.load(saved)
        {
            slice.on_unload();
            self.unregister_slice_contracts(slice.as_ref());
            if let Some((pos, old, _)) = replaced {
                let _ = self.register_slice_contracts(old.as_ref());
                self.slices.insert(pos, old);
            }
            return Err(err);
        }

        // Commit swap: unload replaced slice, clear any prior data-only registration,
        // clear dormant snapshot, and register new elements.
        self.dormant_slice_snapshots.remove(&slice_id);
        self.data_only_elements.remove(&slice_id);
        let insert_pos = if let Some((pos, mut old, _)) = replaced {
            old.on_unload();
            self.fallbacks.unregister_slice(&slice_id);
            Some(pos)
        } else {
            None
        };

        let elements = slice.registered_elements();
        self.fallbacks.register_slice(&slice_id, elements);
        if let Some(pos) = insert_pos {
            self.slices.insert(pos, slice);
        } else {
            self.slices.push(slice);
        }

        // Restore any tombstoned entities belonging to this slice (and tombstone dropped ones).
        self.reconcile_entities_after_slice_update(&slice_id, &[]);

        self.bus.enqueue_next(CoreEvent::SliceMounted(slice_id));
        Ok(())
    }

    fn apply_unmount_slice(&mut self, slice_id: &str) {
        let blob = if let Some(pos) = self.slices.iter().position(|s| s.id() == slice_id) {
            let mut removed = self.slices.remove(pos);
            self.unregister_slice_contracts(removed.as_ref());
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
            blob
        } else if self.data_only_elements.remove(slice_id).is_some() {
            Vec::new()
        } else {
            return;
        };

        self.active_scopes.remove(slice_id);
        let removed_elements = self.fallbacks.unregister_slice(slice_id);

        // Non-destructively tombstone entities owned by the removed slice and project fallbacks.
        for entity in self.entities.iter_mut() {
            let original = entity
                .tombstone
                .as_ref()
                .map_or(entity.element_id.as_str(), |t| {
                    t.original_element_id.as_str()
                })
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
                let tags = self.fallbacks.tags_for(&active_id);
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
                    tags,
                    transform: cmd.transform,
                    mesh: cmd.mesh,
                });
                self.bus
                    .enqueue_next(CoreEvent::EntitySpawned(EntitySpawnedEvent {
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
                    self.bus
                        .enqueue_next(CoreEvent::VoxelChanged(VoxelChangedEvent {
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
                    self.bus
                        .enqueue_next(CoreEvent::EntityMoved(EntityMovedEvent {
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
                    self.bus
                        .enqueue_next(CoreEvent::NeedChanged(NeedChangedEvent {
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
