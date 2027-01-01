//! Deterministic Fixed-Timestep Simulation Kernel (`sim_tick`).

use std::collections::BTreeMap;

use chromaturm_slice_sdk::{
    ContractError, ContractTopic, CoreCommand, CoreEvent, ElementRegistration, EntityId,
    RequestAsyncPathCmd, Slice, SliceContractCommand, SliceContractEvent, SliceError, Snapshot,
    Transform, Vec3, VoxelMaterialId, VoxelPos, WorldQuery,
};

use crate::bus::EventBus;
use crate::entity::EntityRegistry;
use crate::fallback::{FallbackRegistry, RemovalWarning};
use crate::hot_reload::{AppliedSwapReport, SliceStageQueue};
use crate::pathfinding::AsyncPathPool;
use crate::perf::{PerfSnapshot, PerfTracker};
use crate::render_delta::RenderDelta;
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
    // All slices in a wave see the same registry. Recreate this view after commands.
    by_tag: std::cell::RefCell<BTreeMap<String, Vec<EntityId>>>,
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
        let mut cache = self.by_tag.borrow_mut();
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
    /// Last emitted `PawnRigSnapshot` FNV-1a hash per entity (diffed into `RenderDelta::rig_updates`).
    last_rig_hashes: BTreeMap<EntityId, u64>,
    /// Domain-agnostic background COW batch pathfinding worker pool.
    path_pool: AsyncPathPool,
    /// Path requests collected during the current tick, submitted as one COW batch at Phase 3.
    pending_path_requests: Vec<(u64, RequestAsyncPathCmd)>,
    /// When `true` (default), `sim_tick` waits at the Tick `N+1` barrier for Tick `N`'s path batch
    /// so headless tests are 100% deterministic; set `false` for non-blocking live-frame draining.
    deterministic_path_barrier: bool,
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
            last_rig_hashes: BTreeMap::new(),
            path_pool: AsyncPathPool::default(),
            pending_path_requests: Vec::new(),
            deterministic_path_barrier: true,
        }
    }

    fn world_view(&self, current_tick: u64) -> SimWorldView<'_> {
        SimWorldView {
            by_tag: Default::default(),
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

    /// Returns a reference to the background async COW pathfinding worker pool.
    pub fn path_pool(&self) -> &AsyncPathPool {
        &self.path_pool
    }

    /// Controls whether `sim_tick` waits at the Tick `N+1` barrier for prior async path batches
    /// (`true`, deterministic default) or drains non-blockingly (`false`).
    pub fn set_deterministic_path_barrier(&mut self, deterministic: bool) {
        self.deterministic_path_barrier = deterministic;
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
        self.purge_dormant_tombstones(None)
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

    /// Convenience helper returning all currently alive entity IDs in deterministic order.
    pub fn entity_ids(&self) -> Vec<EntityId> {
        self.entities.iter().map(|r| r.id).collect()
    }
}

mod save_load;
mod slices;
mod tick;
