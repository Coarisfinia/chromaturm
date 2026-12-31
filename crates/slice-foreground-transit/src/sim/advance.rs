//! Deterministic per-tick vehicle motion, drop/boarding lifecycle, and entity despawn cleanup
//! for `slice-foreground-transit`.

use chromaturm_slice_sdk::{EntityId, TickOutput};
use lib_transit_contract::{
    DEFAULT_BOULEVARD_MAX_X, DEFAULT_BOULEVARD_MIN_X, InterTowerTransitBoardedEvent,
    TransitMission, TransitPassengersDisembarkedEvent, TransitVehicleArrivedEvent, VehiclePhase,
};

use crate::state::TransitState;

/// Ticks a mission vehicle pauses at the curb or sky-dock while passengers disembark or board.
pub(super) const DEFAULT_DWELL_TICKS: u8 = 2;

/// Prunes despawned entities from active vehicle passenger lists and aborts orphaned hails.
pub(super) fn handle_entity_despawned(state: &mut TransitState, dead: EntityId) {
    for veh in state.vehicles.values_mut() {
        veh.passenger_ids.retain(|&id| id != dead);
        if veh.hail_requester == Some(dead) {
            veh.hail_requester = None;
            if veh.mission == TransitMission::InterTowerHail
                && veh.passenger_ids.is_empty()
                && veh.phase != VehiclePhase::Departing
            {
                veh.phase = VehiclePhase::Departing;
                veh.dwell_ticks_remaining = 0;
            }
        }
    }
}

/// Advances all active foreground `+Z` vehicles one deterministic simulation tick.
pub(super) fn advance_vehicles(state: &mut TransitState, out: &mut TickOutput) {
    let mut to_remove = Vec::new();
    let focus_bounds = state.focus_bounds;
    let lanes = &state.lanes;

    for (&id, veh) in &mut state.vehicles {
        let lane_speed = lanes
            .get(&veh.lane_id)
            .map_or(veh.vel_x.abs().max(0.5), |l| l.speed_x);
        let lane_dir = lanes
            .get(&veh.lane_id)
            .map_or(if veh.vel_x >= 0.0 { 1i8 } else { -1i8 }, |l| l.direction);

        match veh.phase {
            VehiclePhase::Cruising => {
                let step_x = lane_speed * f32::from(lane_dir);
                veh.vel_x = step_x;
                veh.pos[0] += step_x;
                if lane_dir >= 0 && veh.pos[0] > DEFAULT_BOULEVARD_MAX_X {
                    veh.pos[0] = DEFAULT_BOULEVARD_MIN_X;
                } else if lane_dir < 0 && veh.pos[0] < DEFAULT_BOULEVARD_MIN_X {
                    veh.pos[0] = DEFAULT_BOULEVARD_MAX_X;
                }
            }
            VehiclePhase::ApproachingDrop => {
                let step_x = lane_speed * f32::from(lane_dir);
                veh.vel_x = step_x;
                if let Some(target_x) = veh.target_drop_x {
                    let next_x = veh.pos[0] + step_x;
                    let arrived = if lane_dir >= 0 {
                        next_x >= target_x
                    } else {
                        next_x <= target_x
                    };
                    if arrived {
                        veh.pos[0] = target_x;
                        veh.vel_x = 0.0;
                        veh.phase = VehiclePhase::Disembarking;
                        veh.dwell_ticks_remaining = DEFAULT_DWELL_TICKS;
                        out.push_contract_event(&TransitVehicleArrivedEvent {
                            vehicle_id: id,
                            kind: veh.kind,
                            lane_id: veh.lane_id,
                            mission: veh.mission,
                            arrival_pos: veh.pos,
                        });
                    } else {
                        veh.pos[0] = next_x;
                    }
                } else {
                    veh.phase = VehiclePhase::Cruising;
                }
            }
            VehiclePhase::Disembarking => {
                veh.vel_x = 0.0;
                if veh.dwell_ticks_remaining > 1 {
                    veh.dwell_ticks_remaining -= 1;
                } else {
                    veh.dwell_ticks_remaining = 0;
                    if veh.mission == TransitMission::InterTowerHail {
                        if let Some(requester_id) = veh.hail_requester {
                            out.push_contract_event(&InterTowerTransitBoardedEvent {
                                vehicle_id: id,
                                requester_id,
                                passenger_ids: veh.passenger_ids.clone(),
                                pickup_pos: veh.disembark_pos,
                                destination_tower: veh.destination_tower.clone(),
                            });
                            state.total_boarded = state
                                .total_boarded
                                .saturating_add(veh.passenger_ids.len().max(1) as u64);
                        }
                    } else {
                        let passengers = std::mem::take(&mut veh.passenger_ids);
                        state.total_disembarked = state
                            .total_disembarked
                            .saturating_add(passengers.len() as u64);
                        out.push_contract_event(&TransitPassengersDisembarkedEvent {
                            vehicle_id: id,
                            kind: veh.kind,
                            mission: veh.mission,
                            disembark_pos: veh.disembark_pos,
                            passenger_ids: passengers,
                        });
                    }
                    veh.phase = VehiclePhase::Departing;
                }
            }
            VehiclePhase::Departing => {
                let step_x = (lane_speed * 1.35) * f32::from(lane_dir);
                veh.vel_x = step_x;
                veh.pos[0] += step_x;
                if (lane_dir >= 0 && veh.pos[0] > DEFAULT_BOULEVARD_MAX_X + 2.0)
                    || (lane_dir < 0 && veh.pos[0] < DEFAULT_BOULEVARD_MIN_X - 2.0)
                {
                    to_remove.push(id);
                }
            }
        }

        veh.recompute_depth_fade(focus_bounds);
    }

    for id in to_remove {
        state.vehicles.remove(&id);
    }
}
