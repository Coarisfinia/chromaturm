mod pathing;

use std::collections::BTreeMap;

use chromaturm_slice_sdk::{
    ContractTopic, CoreCommand, CoreEvent, CorePrimitive, ElementRegistration, EventTopic,
    FallbackChain, MoveEntityCmd, RawTypedStore, Slice, SliceError, Snapshot, TAG_ACTOR_PAWN,
    TickOutput, Transform, TypedStore, Vec3, WorldQuery, decode_contract_commands,
};
use lib_stat_contract::tags::TEMPO;
use lib_stat_contract::{BodyPartId, StatTableSnapshot, entity_stat_snapshot_key};
use lib_transport_contract::{
    CargoClass, SetMoveTarget, SetPawnCargoCmd, TRANSPORT_NETWORK_KEY, TransportNetworkSnapshot,
    TransportRejectReason, TransportRejectedEvent, VerticalTravelMode, entity_movement_status_key,
};

use crate::state::{CachedPawnPath, MovementSlice, MoverState, voxel_to_chunk_coord};

use self::pathing::{make_async_path_request, voxel_to_waypoint_vec3};

const VERTICAL_EPS: f32 = 0.15;
const HORIZ_EPS: f32 = 0.15;
const BASE_CLIMB_WALK_RATIO: f32 = 0.35;
const BASELINE_TEMPO: f32 = 15.0;

/// Evaluates whether a pawn can climb/vault vertically and computes its anatomy-driven
/// vertical climbing speed (tiles/tick) from intact limbs (`LeftArm`, `RightArm`,
/// `LeftHand`, `RightHand`, `LeftLeg`, `RightLeg`) and `Tempo`.
pub fn evaluate_climb_speed(
    base_walk_speed: f32,
    stats: Option<&StatTableSnapshot>,
) -> (bool, f32) {
    let Some(snap) = stats else {
        return (true, base_walk_speed * BASE_CLIMB_WALK_RATIO);
    };

    let limb_ratio = |part: BodyPartId| -> f32 {
        snap.effective_body_part(part)
            .map_or(1.0, |hp| (hp / part.max_hp()).clamp(0.0, 1.0))
    };

    let left_arm = limb_ratio(BodyPartId::LeftArm);
    let right_arm = limb_ratio(BodyPartId::RightArm);
    let left_hand = limb_ratio(BodyPartId::LeftHand);
    let right_hand = limb_ratio(BodyPartId::RightHand);
    let left_leg = limb_ratio(BodyPartId::LeftLeg);
    let right_leg = limb_ratio(BodyPartId::RightLeg);

    let has_any_arm = left_arm > 0.0 || right_arm > 0.0;
    let has_any_leg = left_leg > 0.0 || right_leg > 0.0;
    if !has_any_arm || !has_any_leg {
        return (false, 0.0);
    }

    let limb_factor = left_arm * 0.20
        + right_arm * 0.20
        + left_hand * 0.12
        + right_hand * 0.12
        + left_leg * 0.18
        + right_leg * 0.18;

    let tempo = snap.effective(TEMPO).unwrap_or(BASELINE_TEMPO).max(1.0);
    let tempo_factor = tempo / BASELINE_TEMPO;
    let climb_speed =
        (base_walk_speed * BASE_CLIMB_WALK_RATIO * limb_factor * tempo_factor).max(0.01);
    (true, climb_speed)
}

fn step_horizontal(pos: Vec3, dest_x: f32, dest_z: f32, max_step: f32) -> Vec3 {
    let dx = dest_x - pos.x;
    let dz = dest_z - pos.z;
    let dist = dx.hypot(dz);
    if dist <= max_step || dist <= f32::EPSILON {
        Vec3::new(dest_x, pos.y, dest_z)
    } else {
        let ratio = max_step / dist;
        Vec3::new(pos.x + dx * ratio, pos.y, pos.z + dz * ratio)
    }
}

fn step_vertical(pos: Vec3, dest_y: f32, max_step: f32) -> Vec3 {
    let dy = dest_y - pos.y;
    if dy.abs() <= max_step {
        Vec3::new(pos.x, dest_y, pos.z)
    } else {
        Vec3::new(pos.x, pos.y + dy.signum() * max_step, pos.z)
    }
}

fn publish_status_if_needed(
    entity: chromaturm_slice_sdk::EntityId,
    state: &mut MoverState,
    store: &mut dyn RawTypedStore,
) {
    let status = state.status_snapshot();
    let should_publish = state.last_published_status != Some(status)
        && (status.mode != VerticalTravelMode::Walking
            || status.cargo != CargoClass::None
            || state.last_published_status.is_some());
    if should_publish {
        let _ = store.set(entity_movement_status_key(entity), &status);
        state.last_published_status = Some(status);
    }
}

impl Slice for MovementSlice {
    fn visuals(&self) -> lib_render_desc::Visuals {
        let mut out = lib_render_desc::Visuals::default();
        crate::content::register(&mut out.prefabs);
        out
    }
    fn id(&self) -> &'static str {
        "slice-movement"
    }

    fn subscriptions(&self) -> &[EventTopic] {
        &[
            EventTopic::TickStarted,
            EventTopic::EntityLifecycle,
            EventTopic::EntityMoved,
            EventTopic::VoxelChanged,
            EventTopic::AsyncPath,
        ]
    }

    fn handled_contract_commands(&self) -> &[ContractTopic] {
        const COMMANDS: &[ContractTopic] = &[
            ContractTopic::of_command::<SetMoveTarget>(),
            ContractTopic::of_command::<SetPawnCargoCmd>(),
        ];
        COMMANDS
    }

    fn registered_elements(&self) -> Vec<ElementRegistration> {
        vec![
            ElementRegistration::new(
                "slice_movement:runner_pawn",
                FallbackChain::builder()
                    .prefer_tag("tag:colonist_pawn")
                    .floor(CorePrimitive::ActorPawn),
            )
            .with_tag(TAG_ACTOR_PAWN)
            .with_tag("colonist_pawn")
            .with_tag("humanoid"),
        ]
    }

    fn on_tick(
        &mut self,
        _tick: u64,
        events: &[CoreEvent],
        query: &dyn WorldQuery,
        store: &mut dyn RawTypedStore,
    ) -> TickOutput {
        let mut out = TickOutput::new();
        let mut saw_tick_started = false;
        // A path can become valid again only when a new async result arrives.
        let mut invalidated = std::collections::BTreeSet::new();

        for event in events {
            match event {
                CoreEvent::TickStarted(_) => {
                    saw_tick_started = true;
                }
                CoreEvent::EntitySpawned(spawned) => {
                    self.movers
                        .entry(spawned.entity)
                        .and_modify(|s| s.position = spawned.transform.position)
                        .or_insert_with(|| {
                            MoverState::new(
                                spawned.transform.position,
                                None,
                                self.default_speed_per_tick,
                            )
                        });
                }
                CoreEvent::EntityDespawned(id) => {
                    self.movers.remove(id);
                }
                CoreEvent::EntityMoved(moved) => {
                    if let Some(state) = self.movers.get_mut(&moved.entity) {
                        state.position = moved.to.position;
                    }
                }
                CoreEvent::VoxelChanged(changed) => {
                    let dirty_chunk = voxel_to_chunk_coord(changed.pos);
                    if !invalidated.insert(dirty_chunk) {
                        continue;
                    }
                    for state in self.movers.values_mut() {
                        if state
                            .cached_path
                            .as_ref()
                            .is_some_and(|p| p.touched_chunks.contains(&dirty_chunk))
                        {
                            state.invalidate_path();
                            self.dirty_invalidations_count =
                                self.dirty_invalidations_count.saturating_add(1);
                        }
                    }
                }
                CoreEvent::AsyncPathResolved(resolved) => {
                    if let Some(state) = self.movers.get_mut(&resolved.requester_entity)
                        && state.pending_path_request_id == Some(resolved.request_id)
                    {
                        invalidated.clear();
                        state.pending_path_request_id = None;
                        state.cached_path = resolved
                            .path
                            .as_ref()
                            .filter(|steps| steps.len() >= 2)
                            .map(|steps| CachedPawnPath::from_waypoints(steps.clone()));
                    }
                }
                _ => {}
            }
        }

        // Apply typed Tier 4 SetPawnCargoCmd commands immediately.
        for cmd in decode_contract_commands::<SetPawnCargoCmd>(events)
            .into_iter()
            .flatten()
        {
            let pos = query
                .entity_transform(cmd.entity)
                .map(|tf| tf.position)
                .or_else(|| self.movers.get(&cmd.entity).map(|m| m.position));
            if let Some(pos) = pos {
                let state = self
                    .movers
                    .entry(cmd.entity)
                    .or_insert_with(|| MoverState::new(pos, None, self.default_speed_per_tick));
                state.cargo = cmd.cargo;
                state.rejection_reported = false;
                state.invalidate_path();
                publish_status_if_needed(cmd.entity, state, store);
            }
        }

        // Apply typed Tier 4 SetMoveTarget commands immediately.
        for cmd in decode_contract_commands::<SetMoveTarget>(events)
            .into_iter()
            .flatten()
        {
            let current_pos = query
                .entity_transform(cmd.entity)
                .map(|tf| tf.position)
                .or_else(|| self.movers.get(&cmd.entity).map(|m| m.position));
            if let Some(pos) = current_pos {
                self.movers
                    .entry(cmd.entity)
                    .and_modify(|state| {
                        state.position = pos;
                        state.target = Some(cmd.target);
                        state.rejection_reported = false;
                        state.invalidate_path();
                    })
                    .or_insert_with(|| {
                        MoverState::new(pos, Some(cmd.target), self.default_speed_per_tick)
                    });
            }
        }

        if !saw_tick_started {
            return out;
        }

        let network: Option<TransportNetworkSnapshot> =
            store.get(TRANSPORT_NETWORK_KEY).ok().flatten();
        let mut shaft_occupancy: BTreeMap<u32, u8> = BTreeMap::new();

        // Collect entity IDs first so we can allocate request IDs cleanly without borrow conflicts.
        let mover_ids: Vec<_> = self.movers.keys().copied().collect();
        for (id, pos) in query.positions(&mover_ids, false) {
            if let Some(state) = self.movers.get_mut(&id) {
                state.position = pos;
            }
        }
        let requests: Vec<_> = self
            .movers
            .iter()
            .filter_map(|(&entity, state)| {
                let target = state.target?;
                (state.needs_repath
                    && state.pending_path_request_id.is_none()
                    && state.position.distance(target) > HORIZ_EPS)
                    .then_some((entity, target))
            })
            .collect();
        let stats =
            store.read_projections(requests.iter().map(|(id, _)| entity_stat_snapshot_key(*id)));
        for ((entity, target), stats_snap) in requests.into_iter().zip(stats) {
            let req_id = self.allocate_path_request_id();
            if let Some(state) = self.movers.get_mut(&entity) {
                state.pending_path_request_id = Some(req_id);
                state.needs_repath = false;
                out.push_command(CoreCommand::RequestAsyncPath(make_async_path_request(
                    req_id,
                    entity,
                    state,
                    target,
                    stats_snap.as_ref(),
                    network.as_ref(),
                )));
            }
        }

        for (&entity, state) in &mut self.movers {
            let Some(final_target) = state.target else {
                continue;
            };

            let dist_to_final = state.position.distance(final_target);
            if dist_to_final <= f32::EPSILON {
                state.target = None;
                state.cached_path = None;
                state.pending_path_request_id = None;
                state.needs_repath = false;
                state.mode = VerticalTravelMode::Walking;
                state.active_shaft_id = None;
                state.last_vertical_speed = 0.0;
                publish_status_if_needed(entity, state, store);
                continue;
            }

            // Advance cached path waypoints when reached; follow the active waypoint if present.
            let mut active_target = final_target;
            let mut following_intermediate_waypoint = false;
            if let Some(path) = state.cached_path.as_mut() {
                while let Some(wp) = path.current_waypoint() {
                    let wp_vec = if path.is_final_waypoint() {
                        final_target
                    } else {
                        voxel_to_waypoint_vec3(wp)
                    };
                    let dx = (wp_vec.x - state.position.x).hypot(wp_vec.z - state.position.z);
                    let dy = (wp_vec.y - state.position.y).abs();
                    if !path.is_final_waypoint() && dx <= HORIZ_EPS && dy <= VERTICAL_EPS {
                        path.next_index += 1;
                    } else {
                        active_target = wp_vec;
                        following_intermediate_waypoint = !path.is_final_waypoint();
                        break;
                    }
                }
            }

            let dy = active_target.y - state.position.y;
            if dy.abs() <= VERTICAL_EPS {
                let dist = state.position.distance(active_target);
                let next_pos = if dist <= state.speed_per_tick {
                    if !following_intermediate_waypoint {
                        state.target = None;
                        state.cached_path = None;
                    }
                    active_target
                } else {
                    let ratio = state.speed_per_tick / dist;
                    state.position.lerp(active_target, ratio)
                };
                let cell = pathing::vec3_to_voxel;
                if cell(next_pos) != cell(state.position) && query.get_voxel(cell(next_pos)) != 0 {
                    continue;
                }
                state.position = next_pos;
                state.mode = VerticalTravelMode::Walking;
                state.active_shaft_id = None;
                state.last_vertical_speed = 0.0;
                publish_status_if_needed(entity, state, store);
                out.push_command(CoreCommand::MoveEntity(MoveEntityCmd {
                    entity,
                    transform: Transform {
                        position: next_pos,
                        ..Transform::IDENTITY
                    },
                }));
                continue;
            }

            // Cross-floor vertical locomotion: prefer fastest compatible background `-Z`
            // transport shaft, falling back to anatomy-driven vertical climbing/vaulting.
            let going_up = dy > 0.0;
            let stats_snap = store.get(entity_stat_snapshot_key(entity)).ok().flatten();
            let (climb_capable, climb_speed) =
                evaluate_climb_speed(state.speed_per_tick, stats_snap.as_ref());
            state.climb_capable = climb_capable;

            let best_shaft = network.as_ref().and_then(|net| {
                net.best_shaft_for_with_occupancy(
                    state.position,
                    final_target,
                    state.cargo,
                    &shaft_occupancy,
                )
            });

            let use_shaft = best_shaft.filter(|&(_, shaft_speed)| {
                shaft_speed > climb_speed
                    || !climb_capable
                    || state.cargo == CargoClass::HeavyFreight
            });

            if let Some((shaft, shaft_speed)) = use_shaft {
                *shaft_occupancy.entry(shaft.shaft_id).or_insert(0) = shaft_occupancy
                    .get(&shaft.shaft_id)
                    .copied()
                    .unwrap_or(0)
                    .saturating_add(1);
                let (sx, sz) = shaft.entrance_xz();
                let horiz_dist = (sx - state.position.x).hypot(sz - state.position.z);
                let next_pos = if horiz_dist > HORIZ_EPS {
                    step_horizontal(state.position, sx, sz, state.speed_per_tick)
                } else {
                    step_vertical(state.position, final_target.y, shaft_speed)
                };
                state.position = next_pos;
                state.mode = VerticalTravelMode::for_shaft(shaft.kind, going_up, shaft.powered);
                state.active_shaft_id = Some(shaft.shaft_id);
                state.last_vertical_speed = shaft_speed;
                if next_pos.distance(final_target) <= f32::EPSILON {
                    state.target = None;
                    state.cached_path = None;
                }
                publish_status_if_needed(entity, state, store);
                out.push_command(CoreCommand::MoveEntity(MoveEntityCmd {
                    entity,
                    transform: Transform {
                        position: next_pos,
                        ..Transform::IDENTITY
                    },
                }));
                continue;
            }

            if state.cargo == CargoClass::HeavyFreight {
                state.mode = VerticalTravelMode::BlockedHeavyCargoNoLift;
                state.active_shaft_id = None;
                state.last_vertical_speed = 0.0;
                if !state.rejection_reported
                    && let Some(rej_shaft) = network.as_ref().and_then(|net| {
                        net.heavy_cargo_rejecting_shaft(state.position.y, final_target.y)
                    })
                {
                    state.rejection_reported = true;
                    out.push_contract_event(&TransportRejectedEvent {
                        entity,
                        shaft_id: rej_shaft.shaft_id,
                        kind: rej_shaft.kind,
                        reason: TransportRejectReason::OversizedHeavyCargo,
                    });
                }
                publish_status_if_needed(entity, state, store);
                continue;
            }

            if !climb_capable {
                state.mode = VerticalTravelMode::BlockedMissingLimbs;
                state.active_shaft_id = None;
                state.last_vertical_speed = 0.0;
                publish_status_if_needed(entity, state, store);
                continue;
            }

            let next_pos = step_vertical(state.position, active_target.y, climb_speed);
            state.position = next_pos;
            state.mode = VerticalTravelMode::Climbing;
            state.active_shaft_id = None;
            state.last_vertical_speed = climb_speed;
            if next_pos.distance(final_target) <= f32::EPSILON {
                state.target = None;
                state.cached_path = None;
            }
            publish_status_if_needed(entity, state, store);
            out.push_command(CoreCommand::MoveEntity(MoveEntityCmd {
                entity,
                transform: Transform {
                    position: next_pos,
                    ..Transform::IDENTITY
                },
            }));
        }

        out
    }

    fn save(&self) -> Result<Snapshot, SliceError> {
        self.save_state()
    }

    fn load(&mut self, snapshot: Snapshot) -> Result<(), SliceError> {
        self.load_state(snapshot)
    }
}
