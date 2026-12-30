use chromaturm_slice_sdk::{
    EntityId, PathCostProfile, PathShaftHint, RequestAsyncPathCmd, Vec3, VoxelPos,
};
use lib_stat_contract::StatTableSnapshot;
use lib_transport_contract::{CargoClass, TransportNetworkSnapshot};

use super::evaluate_climb_speed;

/// Converts a world-space [`Vec3`] position to its integer [`VoxelPos`] grid cell.
pub(crate) fn vec3_to_voxel(pos: Vec3) -> VoxelPos {
    VoxelPos::new(
        pos.x.floor() as i32,
        pos.y.floor() as i32,
        pos.z.floor() as i32,
    )
}

/// Converts an integer [`VoxelPos`] waypoint back to a world-space target point.
pub(crate) fn voxel_to_waypoint_vec3(wp: VoxelPos) -> Vec3 {
    Vec3::new(wp.x as f32 + 0.5, wp.y as f32, wp.z as f32 + 0.5)
}

/// Builds a strictly domain-agnostic [`PathCostProfile`] from a pawn's anatomy-derived
/// climbing speed and the active `-Z` [`TransportNetworkSnapshot`] shafts.
pub(crate) fn build_cost_profile(
    base_walk_speed: f32,
    cargo: CargoClass,
    stats: Option<&StatTableSnapshot>,
    network: Option<&TransportNetworkSnapshot>,
) -> PathCostProfile {
    let horizontal_cost_milli = 1000_u32;
    let (climb_capable, climb_speed) = evaluate_climb_speed(base_walk_speed, stats);

    let climb_cost_milli = if !climb_capable || cargo == CargoClass::HeavyFreight {
        None
    } else {
        let ratio = (base_walk_speed / climb_speed.max(0.01)).clamp(0.5, 20.0);
        Some((ratio * 1000.0).round() as u32)
    };

    let mut shaft_hints = Vec::new();
    if let Some(net) = network {
        for shaft in &net.shafts {
            let up_speed = shaft
                .kind
                .vertical_speed_per_tick(true, shaft.powered, cargo);
            let down_speed = shaft
                .kind
                .vertical_speed_per_tick(false, shaft.powered, cargo);
            if up_speed.is_none() && down_speed.is_none() {
                continue;
            }
            let best_speed = up_speed
                .unwrap_or(0.0)
                .max(down_speed.unwrap_or(0.0))
                .max(0.05);
            let ratio = (base_walk_speed / best_speed).clamp(0.10, 5.0);
            shaft_hints.push(PathShaftHint {
                x: shaft.x,
                z: shaft.z,
                min_y: shaft.min_y,
                max_y: shaft.max_y,
                vertical_cost_milli: (ratio * 1000.0).round() as u32,
                allow_up: up_speed.is_some(),
                allow_down: down_speed.is_some(),
            });
        }
    }

    PathCostProfile {
        horizontal_cost_milli,
        climb_cost_milli,
        max_expansions: 4096,
        shaft_hints,
    }
}

/// Constructs a typed [`RequestAsyncPathCmd`] for `entity`.
pub(crate) fn make_async_path_request(
    request_id: u64,
    entity: EntityId,
    state: &crate::state::MoverState,
    target: Vec3,
    stats: Option<&StatTableSnapshot>,
    network: Option<&TransportNetworkSnapshot>,
) -> RequestAsyncPathCmd {
    RequestAsyncPathCmd {
        request_id,
        requester_entity: entity,
        start: vec3_to_voxel(state.position),
        goal: vec3_to_voxel(target),
        cost_profile: build_cost_profile(state.speed_per_tick, state.cargo, stats, network),
    }
}
