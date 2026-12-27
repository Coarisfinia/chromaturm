//! Deterministic Fixed-Timestep Simulation Kernel (`sim_tick`).
//!
//! Coordinates:
//! - Atomic tick-barrier slice mounting/unmounting (Section 7.C)
//! - Bounded intra-tick reactive sub-passes (Phase 1 -> Phase 2 depth <= 3 -> Phase 3, Section 4)
//! - Read-only [`WorldQuery`] host view & atomic TTL resource reservations (Section 3, Tier 1)
//! - Namespace-isolated, double-buffered Tier 3 `TypedStore`
//! - Tier 4 `DispatchContract` slice commands & pub/sub contract events
//! - Domain-agnostic `EntityRegistry` with prioritized expression stack, `32x32x32` `VoxelGrid`,
//!   `FallbackRegistry` + non-destructive tombstones, and typed `RenderDelta` emission.

use std::collections::BTreeMap;
use std::time::Instant;

use chromaturm_slice_sdk::{
    ContractError, ContractTopic, CoreCommand, CoreEvent, ElementRegistration, EntityId,
    EntityMovedEvent, EntitySpawnedEvent, ExpressionChangedEvent, ItemDispensedEvent,
    ReservationDeniedEvent, ReservationGrantedEvent, ReservationReleasedEvent, Slice,
    SliceContractCommand, SliceContractEvent, SliceError, Snapshot, Transform, Vec3,
    VoxelChangedEvent, VoxelMaterialId, VoxelPos, WorldQuery,
};

use crate::bus::{CommandBatch, EventBus};
use crate::entity::EntityRegistry;
use crate::fallback::{EntityTombstone, FallbackRegistry, RemovalWarning};
use crate::hot_reload::{AppliedSwapReport, SliceStageQueue, StagedSliceOp, StagedSliceSwap};
use crate::perf::{PerfSnapshot, PerfTracker, RenderDeltaMetrics};
use crate::render_delta::{
    ExpressionDelta, LightDelta, RenderDelta, RenderableSpawn, TransformDelta,
};
use crate::typed_store::InMemoryTypedStore;
use crate::voxel::VoxelGrid;
use crate::wasm_host::WasiCapabilityScope;

/// Maximum number of intra-tick reactive sub-passes executed before overflow events
/// are deferred to `tick + 1` (Architecture Section 4).
pub const MAX_REACTIVE_SUBPASS_DEPTH: usize = 3;

/// Active exclusive lease on a target entity held by a claimant until `expires_at_tick`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReservationLease {
    pub claimant: EntityId,
    pub expires_at_tick: u64,
}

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

/// Borrowed read-only [`WorldQuery`] projection of Core tables for slice `on_tick` calls.
struct SimWorldView<'a> {
    entities: &'a EntityRegistry,
    voxels: &'a VoxelGrid,
    fallbacks: &'a FallbackRegistry,
    reservations: &'a BTreeMap<EntityId, ReservationLease>,
    current_tick: u64,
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

    fn entity_has_tag(&self, entity: EntityId, tag: &str) -> bool {
        self.entities
            .get(entity)
            .is_some_and(|record| self.fallbacks.has_tag(&record.active_element_id, tag))
    }

    fn entities_with_tag(&self, tag: &str) -> Vec<EntityId> {
        self.entities
            .iter()
            .filter(|record| self.fallbacks.has_tag(&record.active_element_id, tag))
            .map(|record| record.id)
            .collect()
    }

    fn entities_in_radius(&self, center: Vec3, radius: f32) -> Vec<EntityId> {
        if !radius.is_finite() || radius < 0.0 {
            return Vec::new();
        }
        self.entities
            .iter()
            .filter(|record| record.transform.position.distance(center) <= radius)
            .map(|record| record.id)
            .collect()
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
    /// Atomic exclusive resource leases indexed by target [`EntityId`].
    reservations: BTreeMap<EntityId, ReservationLease>,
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
    /// Rolling per-tick & per-slice performance telemetry tracker (Milestone 4a).
    perf: PerfTracker,
}

impl Default for Simulation {
    fn default() -> Self {
        Self::new(SimulationConfig::default())
    }
}

impl WorldQuery for Simulation {
    fn get_voxel(&self, pos: VoxelPos) -> VoxelMaterialId {
        self.world_view(self.tick).get_voxel(pos)
    }

    fn column_top_y(&self, x: i32, z: i32) -> Option<i32> {
        self.world_view(self.tick).column_top_y(x, z)
    }

    fn entity_transform(&self, entity: EntityId) -> Option<Transform> {
        self.world_view(self.tick).entity_transform(entity)
    }

    fn entity_has_tag(&self, entity: EntityId, tag: &str) -> bool {
        self.world_view(self.tick).entity_has_tag(entity, tag)
    }

    fn entities_with_tag(&self, tag: &str) -> Vec<EntityId> {
        self.world_view(self.tick).entities_with_tag(tag)
    }

    fn entities_in_radius(&self, center: Vec3, radius: f32) -> Vec<EntityId> {
        self.world_view(self.tick)
            .entities_in_radius(center, radius)
    }

    fn is_reserved(&self, target: EntityId) -> Option<EntityId> {
        self.world_view(self.tick).is_reserved(target)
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
            reservations: BTreeMap::new(),
            slices: Vec::new(),
            data_only_elements: BTreeMap::new(),
            active_scopes: BTreeMap::new(),
            stage_queue: SliceStageQueue::new(),
            pending_slice_ops: Vec::new(),
            dormant_slice_snapshots: BTreeMap::new(),
            last_swap_reports: Vec::new(),
            last_contract_errors: Vec::new(),
            external_commands: Vec::new(),
            perf: PerfTracker::default(),
        }
    }

    fn world_view(&self, current_tick: u64) -> SimWorldView<'_> {
        SimWorldView {
            entities: &self.entities,
            voxels: &self.voxels,
            fallbacks: &self.fallbacks,
            reservations: &self.reservations,
            current_tick,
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

    pub fn reservations(&self) -> &BTreeMap<EntityId, ReservationLease> {
        &self.reservations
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

    /// Returns an immutable rolling performance telemetry snapshot (Milestone 4a).
    pub fn perf_snapshot(&self) -> PerfSnapshot {
        self.perf.snapshot()
    }

    /// Clears rolling performance timing samples (e.g. after a one-time world setup burst).
    pub fn reset_perf(&mut self) {
        self.perf.reset();
    }

    /// Updates reported Wasmtime fuel & linear memory footprint for `slice_id`.
    pub fn record_slice_resource_usage(
        &mut self,
        slice_id: &str,
        fuel_used: u64,
        memory_bytes: u64,
    ) {
        self.perf
            .record_slice_resource_usage(slice_id, fuel_used, memory_bytes);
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

    /// Enqueues a strongly typed Tier 4 slice command for the upcoming tick via [`CoreCommand::DispatchContract`].
    pub fn dispatch_contract_command<C: SliceContractCommand>(&mut self, command: &C) {
        self.enqueue_command(CoreCommand::dispatch_contract(command));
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

    /// Executes exactly one deterministic simulation tick with bounded intra-tick
    /// reactive sub-passes and emits a typed [`RenderDelta`].
    pub fn sim_tick(&mut self) -> RenderDelta {
        let tick_start = Instant::now();
        let current_tick = self.tick;
        let mut delta = RenderDelta::new(current_tick);
        self.last_swap_reports.clear();
        self.last_contract_errors.clear();

        // 0. Atomic tick-barrier mounting/unmounting (zero mid-tick race conditions).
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

        // Prune expired or orphaned resource leases at tick start.
        self.expire_reservations(current_tick);

        // Freeze Tier 3 TypedStore read snapshot for this tick (double-buffered reads).
        self.store.begin_tick();

        // Collect and publish Tick N initial events on the central bus.
        self.bus.begin_tick(current_tick);

        // Per-slice cumulative execution time across Phase 1 + Phase 2 sub-passes (nanoseconds).
        let mut slice_tick_ns: Vec<u128> = vec![0; self.slices.len()];
        let mut subpass_count: usize = 0;

        // =====================================================================
        // Phase 1: Initial tick batch + external/slice commands & reservations
        // =====================================================================
        let mut command_batches: Vec<CommandBatch> = Vec::with_capacity(self.slices.len() + 1);
        let mut reactive_events: Vec<CoreEvent> = Vec::new();

        if !self.external_commands.is_empty() {
            command_batches.push(CommandBatch {
                slice_id: "shell".to_string(),
                commands: std::mem::take(&mut self.external_commands),
            });
        }

        for (slice_idx, slice) in self.slices.iter_mut().enumerate() {
            let batch = self.bus.filter_for_slice(
                slice.subscriptions(),
                slice.contract_subscriptions(),
                slice.handled_contract_commands(),
            );
            let world_view = SimWorldView {
                entities: &self.entities,
                voxels: &self.voxels,
                fallbacks: &self.fallbacks,
                reservations: &self.reservations,
                current_tick,
            };
            let mut scoped = self.store.scoped(slice.id());
            let slice_start = Instant::now();
            let output = slice.on_tick(current_tick, &batch, &world_view, &mut scoped);
            slice_tick_ns[slice_idx] =
                slice_tick_ns[slice_idx].saturating_add(slice_start.elapsed().as_nanos());
            if !output.commands.is_empty() {
                command_batches.push(CommandBatch {
                    slice_id: slice.id().to_string(),
                    commands: output.commands,
                });
            }
            for ev in output.events {
                if let Some(valid) = self.bus.validate_event(ev) {
                    reactive_events.push(valid);
                }
            }
        }

        for batch in command_batches {
            for cmd in batch.commands {
                self.apply_command(
                    current_tick,
                    &batch.slice_id,
                    cmd,
                    &mut delta,
                    &mut reactive_events,
                );
            }
        }

        // =====================================================================
        // Phase 2: Bounded intra-tick reactive sub-passes (depth <= 3)
        // =====================================================================
        for _depth in 0..MAX_REACTIVE_SUBPASS_DEPTH {
            if reactive_events.is_empty() {
                break;
            }
            subpass_count += 1;
            let wave = std::mem::take(&mut reactive_events);
            let mut subpass_batches: Vec<CommandBatch> = Vec::new();
            let mut next_wave: Vec<CoreEvent> = Vec::new();

            for (slice_idx, slice) in self.slices.iter_mut().enumerate() {
                let filtered = self.bus.filter_batch_for_slice(
                    &wave,
                    slice.subscriptions(),
                    slice.contract_subscriptions(),
                    slice.handled_contract_commands(),
                );
                if filtered.is_empty() {
                    continue;
                }
                let world_view = SimWorldView {
                    entities: &self.entities,
                    voxels: &self.voxels,
                    fallbacks: &self.fallbacks,
                    reservations: &self.reservations,
                    current_tick,
                };
                let mut scoped = self.store.scoped(slice.id());
                let slice_start = Instant::now();
                let output = slice.on_tick(current_tick, &filtered, &world_view, &mut scoped);
                slice_tick_ns[slice_idx] =
                    slice_tick_ns[slice_idx].saturating_add(slice_start.elapsed().as_nanos());
                if !output.commands.is_empty() {
                    subpass_batches.push(CommandBatch {
                        slice_id: slice.id().to_string(),
                        commands: output.commands,
                    });
                }
                for ev in output.events {
                    if let Some(valid) = self.bus.validate_event(ev) {
                        next_wave.push(valid);
                    }
                }
            }

            for batch in subpass_batches {
                for cmd in batch.commands {
                    self.apply_command(
                        current_tick,
                        &batch.slice_id,
                        cmd,
                        &mut delta,
                        &mut next_wave,
                    );
                }
            }

            reactive_events = next_wave;
        }

        // Overflow events beyond MAX_REACTIVE_SUBPASS_DEPTH queue cleanly for Tick N + 1.
        if !reactive_events.is_empty() {
            self.bus.extend_next(reactive_events);
        }

        // =====================================================================
        // Phase 3: Expression stack resolution, RenderDelta & TypedStore commit
        // =====================================================================
        for record in self.entities.iter_mut() {
            if let Some(effective) = record.resolve_expression(current_tick) {
                delta.expression_updates.push(ExpressionDelta {
                    entity: record.id,
                    expression: effective,
                    atlas_index: effective.atlas_index(),
                });
                self.bus
                    .enqueue_next(CoreEvent::ExpressionChanged(ExpressionChangedEvent {
                        entity: record.id,
                        expression: effective,
                    }));
            }
        }

        self.last_contract_errors
            .extend(self.bus.take_rejected_contracts());

        // Commit staged TypedStore writes atomically at tick boundary.
        self.store.commit_tick();

        // Drain dirty voxel chunks as COW snapshots into RenderDelta and advance tick counter.
        delta.dirty_chunks = self.voxels.take_dirty_chunk_snapshots();
        self.tick += 1;

        let total_tick_us = u64::try_from(tick_start.elapsed().as_micros()).unwrap_or(u64::MAX);
        let delta_counts = RenderDeltaMetrics {
            dirty_chunks: delta.dirty_chunks.len(),
            spawned: delta.spawned_renderables.len(),
            transforms: delta.transform_updates.len(),
            sparks: delta.spark_effects.len(),
            lights: delta.light_deltas.len(),
            active_entities: self.entities.len(),
            subpass_count,
        };
        let slice_samples: Vec<(&str, u64)> = self
            .slices
            .iter()
            .zip(slice_tick_ns.iter())
            .map(|(slice, &ns)| (slice.id(), u64::try_from(ns / 1_000).unwrap_or(u64::MAX)))
            .collect();
        self.perf
            .record_tick(current_tick, total_tick_us, delta_counts, &slice_samples);

        delta
    }

    fn expire_reservations(&mut self, current_tick: u64) {
        self.reservations.retain(|&target, lease| {
            lease.expires_at_tick > current_tick
                && self.entities.is_alive(target)
                && self.entities.is_alive(lease.claimant)
        });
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
            .chain(slice.handled_contract_commands().iter())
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
            .chain(slice.handled_contract_commands().iter())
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
            self.perf.remove_slice(&slice_id);
            for entity in self.entities.iter_mut() {
                entity.expression_slots.remove(&slice_id);
            }
        }

        self.fallbacks.register_slice(&slice_id, elements.clone());
        self.data_only_elements.insert(slice_id.clone(), elements);
        self.reconcile_entities_after_slice_update(&slice_id, &prev_blob);
        self.bus.enqueue_next(CoreEvent::SliceMounted(slice_id));
    }

    fn reconcile_entities_after_slice_update(&mut self, slice_id: &str, serialized_blob: &[u8]) {
        self.restore_tombstones_for_slice(slice_id);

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

        let load_res = {
            let mut scoped = self.store.scoped(&slice_id);
            slice.on_load(&mut scoped)
        };
        if let Err(err) = load_res {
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
        self.perf.remove_slice(slice_id);
        let removed_elements = self.fallbacks.unregister_slice(slice_id);

        for entity in self.entities.iter_mut() {
            // Drop any expression slots owned by the unmounted slice.
            entity.expression_slots.remove(slice_id);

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

    fn apply_command(
        &mut self,
        current_tick: u64,
        source_slice_id: &str,
        command: CoreCommand,
        delta: &mut RenderDelta,
        emitted_events: &mut Vec<CoreEvent>,
    ) {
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
                emitted_events.push(CoreEvent::EntitySpawned(EntitySpawnedEvent {
                    entity,
                    element_id: cmd.element_id,
                    transform: cmd.transform,
                    mesh: cmd.mesh,
                }));
            }
            CoreCommand::DespawnEntity(id) => {
                if self.entities.despawn(id).is_some() {
                    self.reservations
                        .retain(|&target, lease| target != id && lease.claimant != id);
                    delta.despawned_entities.push(id);
                    emitted_events.push(CoreEvent::EntityDespawned(id));
                }
            }
            CoreCommand::SetVoxel(cmd) => {
                let (old_material, changed) = self.voxels.set(cmd.pos, cmd.material);
                if changed {
                    emitted_events.push(CoreEvent::VoxelChanged(VoxelChangedEvent {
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
                    emitted_events.push(CoreEvent::EntityMoved(EntityMovedEvent {
                        entity: cmd.entity,
                        from,
                        to: cmd.transform,
                    }));
                }
            }
            CoreCommand::DispenseItem(cmd) => {
                if self.entities.is_alive(cmd.dispenser) && self.entities.is_alive(cmd.recipient) {
                    let position = self
                        .entities
                        .get(cmd.dispenser)
                        .map_or(Vec3::ZERO, |r| r.transform.position);
                    emitted_events.push(CoreEvent::ItemDispensed(ItemDispensedEvent {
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
                emitted_events.push(CoreEvent::SparkEffect(spark));
            }
            CoreCommand::SetExpression(expr) => {
                if let Some(record) = self.entities.get_mut(expr.entity) {
                    // Slices always own their own slot; shell commands may specify an explicit source.
                    let owner = if source_slice_id == "shell" && !expr.source_slice.is_empty() {
                        expr.source_slice
                    } else {
                        source_slice_id.to_string()
                    };
                    record.set_expression_slot(
                        owner,
                        expr.expression,
                        expr.priority,
                        expr.ttl_ticks,
                        current_tick,
                    );
                }
            }
            CoreCommand::TryReserve(cmd) => {
                if cmd.ttl_ticks == 0
                    || !self.entities.is_alive(cmd.target)
                    || !self.entities.is_alive(cmd.claimant)
                {
                    return;
                }
                if let Some(existing) = self.reservations.get(&cmd.target)
                    && existing.expires_at_tick > current_tick
                    && self.entities.is_alive(existing.claimant)
                    && existing.claimant != cmd.claimant
                {
                    emitted_events.push(CoreEvent::ReservationDenied(ReservationDeniedEvent {
                        target: cmd.target,
                        claimant: cmd.claimant,
                        current_holder: existing.claimant,
                    }));
                    return;
                }
                let expires_at_tick = current_tick.saturating_add(u64::from(cmd.ttl_ticks));
                self.reservations.insert(
                    cmd.target,
                    ReservationLease {
                        claimant: cmd.claimant,
                        expires_at_tick,
                    },
                );
                emitted_events.push(CoreEvent::ReservationGranted(ReservationGrantedEvent {
                    target: cmd.target,
                    claimant: cmd.claimant,
                    expires_at_tick,
                }));
            }
            CoreCommand::ReleaseReservation(cmd) => {
                if self
                    .reservations
                    .get(&cmd.target)
                    .is_some_and(|lease| lease.claimant == cmd.claimant)
                {
                    self.reservations.remove(&cmd.target);
                    emitted_events.push(CoreEvent::ReservationReleased(ReservationReleasedEvent {
                        target: cmd.target,
                        claimant: cmd.claimant,
                    }));
                }
            }
            CoreCommand::DispatchContract(envelope) => {
                if let Some(valid) = self
                    .bus
                    .validate_event(CoreEvent::ContractCommand(envelope))
                {
                    emitted_events.push(valid);
                }
            }
        }
    }

    /// Convenience helper returning all currently alive entity IDs in deterministic order.
    pub fn entity_ids(&self) -> Vec<EntityId> {
        self.entities.iter().map(|r| r.id).collect()
    }
}
