use std::time::Instant;

use chromaturm_slice_sdk::{
    CoreCommand, CoreEvent, EntityMovedEvent, EntitySpawnedEvent, ExpressionChangedEvent,
    ItemDispensedEvent, RawTypedStore, ReservationDeniedEvent, ReservationGrantedEvent,
    ReservationReleasedEvent, SchemaTyped, Vec3, VoxelChangedEvent, entity_pawn_rig_key, fnv1a_64,
};

use crate::bus::CommandBatch;
use crate::perf::{RenderDeltaMetrics, TickWorkCounters};
use crate::render_delta::{
    ExpressionDelta, LightDelta, PawnRigDelta, RenderDelta, RenderableSpawn, TransformDelta,
};

use super::{
    MAX_REACTIVE_SUBPASS_DEPTH, PendingSliceOp, ReservationLease, SimWorldView, Simulation,
};

impl Simulation {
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

        // Drain completed async COW pathfinding results at the deterministic tick barrier
        // (sorted strictly by `(origin_tick, request_id)`).
        let resolved_paths = if self.deterministic_path_barrier {
            self.path_pool.drain_all_blocking()
        } else {
            self.path_pool.drain_ready_non_blocking()
        };
        for resolved in resolved_paths {
            self.bus
                .enqueue_next(CoreEvent::AsyncPathResolved(resolved));
        }

        // Freeze Tier 3 TypedStore read snapshot for this tick (double-buffered reads).
        self.store.begin_tick();

        // Collect and publish Tick N initial events on the central bus.
        self.bus.begin_tick(current_tick);

        // Per-slice cumulative execution time (ns) and Wasmtime fuel across Phase 1 + Phase 2.
        let mut slice_tick_ns: Vec<u128> = vec![0; self.slices.len()];
        let mut slice_tick_fuel: Vec<u64> = vec![0; self.slices.len()];
        let mut subpass_count: usize = 0;
        let mut events_dispatched: u64 = 0;
        let mut commands_applied: u64 = 0;
        let mut wasm_fuel_consumed: u64 = 0;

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
            events_dispatched = events_dispatched.saturating_add(batch.len() as u64);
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
            let fuel = slice.last_tick_fuel_consumed();
            if fuel > 0 {
                slice_tick_fuel[slice_idx] = slice_tick_fuel[slice_idx].saturating_add(fuel);
                wasm_fuel_consumed = wasm_fuel_consumed.saturating_add(fuel);
            }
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
                commands_applied = commands_applied.saturating_add(1);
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
                events_dispatched = events_dispatched.saturating_add(filtered.len() as u64);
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
                let fuel = slice.last_tick_fuel_consumed();
                if fuel > 0 {
                    slice_tick_fuel[slice_idx] = slice_tick_fuel[slice_idx].saturating_add(fuel);
                    wasm_fuel_consumed = wasm_fuel_consumed.saturating_add(fuel);
                }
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
                    commands_applied = commands_applied.saturating_add(1);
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
        let kv_stats = self.store.commit_tick();

        // Diff committed procedural pawn rig snapshots into `RenderDelta::rig_updates`.
        // Hash raw committed bytes first so unchanged rigs incur zero decode/re-encode work.
        self.last_rig_hashes
            .retain(|&id, _| self.entities.is_alive(id));
        for record in self.entities.iter() {
            let header = entity_pawn_rig_key(record.id).to_header();
            if let Ok(Some(raw_bytes)) = self.store.get_raw(&header) {
                let hash = fnv1a_64(&raw_bytes);
                if self.last_rig_hashes.get(&record.id).copied() != Some(hash)
                    && let Ok(rig) = lib_render_desc::PawnRigSnapshot::decode(&raw_bytes)
                {
                    self.last_rig_hashes.insert(record.id, hash);
                    delta.rig_updates.push(PawnRigDelta {
                        entity: record.id,
                        rig,
                    });
                }
            }
        }

        // Dispatch any async path requests submitted during Tick N as a single zero-copy
        // COW `Arc<VoxelChunk>` batch onto the background worker pool.
        if !self.pending_path_requests.is_empty() {
            let batch = std::mem::take(&mut self.pending_path_requests);
            let cow_chunks = self.voxels.chunks_cow_snapshot();
            self.path_pool.submit_batch(cow_chunks, batch);
        }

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
        let work_counters = TickWorkCounters {
            events_dispatched,
            commands_applied,
            kv_writes: kv_stats.writes,
            kv_bytes_written: kv_stats.bytes_written,
            render_delta_bytes: delta.estimated_serialized_bytes(),
            wasm_fuel_consumed,
        };
        let slice_samples: Vec<(&str, u64)> = self
            .slices
            .iter()
            .zip(slice_tick_ns.iter())
            .map(|(slice, &ns)| (slice.id(), u64::try_from(ns / 1_000).unwrap_or(u64::MAX)))
            .collect();
        self.perf.record_tick_with_work(
            current_tick,
            total_tick_us,
            delta_counts,
            work_counters,
            &slice_samples,
        );
        for (slice, &fuel) in self.slices.iter().zip(slice_tick_fuel.iter()) {
            if fuel > 0 {
                self.perf.record_slice_resource_usage(slice.id(), fuel, 0);
            }
        }

        delta
    }

    fn expire_reservations(&mut self, current_tick: u64) {
        self.reservations.retain(|&target, lease| {
            lease.expires_at_tick > current_tick
                && self.entities.is_alive(target)
                && self.entities.is_alive(lease.claimant)
        });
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
            CoreCommand::PurgeDormantTombstones { slice_id } => {
                self.purge_dormant_tombstones(slice_id.as_deref());
            }
            CoreCommand::RequestAsyncPath(cmd) => {
                self.pending_path_requests.push((current_tick, cmd));
            }
        }
    }
}
