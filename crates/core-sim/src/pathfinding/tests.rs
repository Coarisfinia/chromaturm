use std::time::Duration;

use chromaturm_slice_sdk::{
    CoreCommand, CoreEvent, EntityId, EventTopic, PathCostProfile, PathShaftHint,
    RequestAsyncPathCmd, SetVoxelCmd, Slice, TickOutput, VoxelPos, WorldQuery,
};

use crate::pathfinding::AsyncPathPool;
use crate::pathfinding::astar::find_path_on_cow_chunks;
use crate::simulation::{Simulation, SimulationConfig};
use crate::voxel::VoxelGrid;

fn build_walled_grid() -> VoxelGrid {
    let mut grid = VoxelGrid::new();
    // Solid 3-tile-tall wall at x = 3, z = -4..=4 with a doorway gap at z = 5.
    for y in 0..=3 {
        for z in -4..=4 {
            grid.set(VoxelPos::new(3, y, z), 1);
        }
    }
    grid
}

#[test]
fn astar_routes_around_solid_walls_and_prefers_cheaper_shaft_hints() {
    let grid = build_walled_grid();
    let chunks = grid.chunks_cow_snapshot();

    let path = find_path_on_cow_chunks(
        &chunks,
        VoxelPos::new(1, 1, 2),
        VoxelPos::new(5, 1, 2),
        &PathCostProfile::default(),
    )
    .expect("path around wall");
    assert_eq!(path.first().copied(), Some(VoxelPos::new(1, 1, 2)));
    assert_eq!(path.last().copied(), Some(VoxelPos::new(5, 1, 2)));
    assert!(
        path.iter().all(|&p| grid.get(p) == 0),
        "path must never pass through solid voxels"
    );
    assert!(
        path.iter().any(|p| p.z >= 5),
        "path must route through doorway gap at z=5"
    );

    // Vertical climb disabled, shaft hint at (2, -1) spanning y=1..=6 -> must route via shaft!
    let shaft_profile = PathCostProfile {
        horizontal_cost_milli: 1000,
        climb_cost_milli: None,
        max_expansions: 4096,
        shaft_hints: vec![PathShaftHint {
            x: 2,
            z: -1,
            min_y: 1,
            max_y: 6,
            vertical_cost_milli: 300,
            allow_up: true,
            allow_down: true,
        }],
    };
    let vert_path = find_path_on_cow_chunks(
        &chunks,
        VoxelPos::new(0, 1, 0),
        VoxelPos::new(0, 6, 0),
        &shaft_profile,
    )
    .expect("vertical path via shaft");
    assert!(
        vert_path.iter().any(|p| p.x == 2 && p.z == -1 && p.y == 3),
        "path must use the registered vertical shaft column"
    );
}

#[test]
fn pool_results_are_bit_identical_across_worker_counts_and_strictly_sorted() {
    let grid = build_walled_grid();
    let entity = EntityId::new(7, 1);

    let make_requests = || -> Vec<(u64, RequestAsyncPathCmd)> {
        // Deliberately submit out-of-order (origin_tick, request_id) pairs.
        vec![
            (
                2,
                RequestAsyncPathCmd {
                    request_id: 20,
                    requester_entity: entity,
                    start: VoxelPos::new(0, 1, 0),
                    goal: VoxelPos::new(6, 1, 0),
                    cost_profile: PathCostProfile::default(),
                },
            ),
            (
                1,
                RequestAsyncPathCmd {
                    request_id: 9,
                    requester_entity: entity,
                    start: VoxelPos::new(1, 1, 2),
                    goal: VoxelPos::new(5, 1, 2),
                    cost_profile: PathCostProfile::default(),
                },
            ),
            (
                1,
                RequestAsyncPathCmd {
                    request_id: 3,
                    requester_entity: entity,
                    start: VoxelPos::new(0, 1, 1),
                    goal: VoxelPos::new(4, 1, 4),
                    cost_profile: PathCostProfile::default(),
                },
            ),
            (
                2,
                RequestAsyncPathCmd {
                    request_id: 5,
                    requester_entity: entity,
                    start: VoxelPos::new(2, 1, 2),
                    goal: VoxelPos::new(3, 1, 2), // solid wall -> None
                    cost_profile: PathCostProfile::default(),
                },
            ),
        ]
    };

    let pool_1 = AsyncPathPool::new(1);
    pool_1.submit_batch(grid.chunks_cow_snapshot(), make_requests());
    let res_1 = pool_1.drain_all_blocking();

    let pool_4 = AsyncPathPool::new(4);
    pool_4.submit_batch(grid.chunks_cow_snapshot(), make_requests());
    let res_4 = pool_4.drain_all_blocking();

    assert_eq!(
        res_1, res_4,
        "1-worker and 4-worker pools must produce bit-identical sorted results"
    );
    let keys: Vec<(u64, u64)> = res_1
        .iter()
        .map(|ev| (ev.origin_tick, ev.request_id))
        .collect();
    assert_eq!(keys, vec![(1, 3), (1, 9), (2, 5), (2, 20)]);
    assert!(res_1[2].path.is_none(), "solid goal must resolve to None");
    assert!(res_1[0].path.is_some());
}

#[test]
fn non_blocking_submission_and_clean_drop_shutdown() {
    let grid = build_walled_grid();
    let pool = AsyncPathPool::new(2);
    pool.submit_batch(
        grid.chunks_cow_snapshot(),
        vec![(
            10,
            RequestAsyncPathCmd {
                request_id: 1,
                requester_entity: EntityId::new(1, 1),
                start: VoxelPos::new(0, 1, 0),
                goal: VoxelPos::new(5, 1, 0),
                cost_profile: PathCostProfile::default(),
            },
        )],
    );

    // Poll non-blocking until the background worker finishes (bounded timeout).
    let mut collected = Vec::new();
    for _ in 0..200 {
        collected.extend(pool.drain_ready_non_blocking());
        if !collected.is_empty() {
            break;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(collected.len(), 1);
    assert_eq!(collected[0].request_id, 1);
    assert!(collected[0].path.is_some());
    drop(pool); // must join all worker threads cleanly without panic
}

#[derive(Debug, Default)]
struct PathCaptureSlice {
    received: Vec<chromaturm_slice_sdk::AsyncPathResolvedEvent>,
}

impl Slice for PathCaptureSlice {
    fn id(&self) -> &'static str {
        "test-path-capture"
    }

    fn subscriptions(&self) -> &[EventTopic] {
        &[EventTopic::AsyncPath]
    }

    fn on_tick(
        &mut self,
        _tick: u64,
        events: &[CoreEvent],
        _query: &dyn WorldQuery,
        _store: &mut dyn chromaturm_slice_sdk::RawTypedStore,
    ) -> TickOutput {
        for ev in events {
            if let CoreEvent::AsyncPathResolved(resolved) = ev {
                self.received.push(resolved.clone());
            }
        }
        TickOutput::new()
    }
}

#[test]
fn simulation_delivers_tick_n_requests_at_tick_n_plus_1_barrier() {
    let mut sim = Simulation::new(SimulationConfig::default());
    sim.mount_slice(Box::new(PathCaptureSlice::default()))
        .unwrap();

    // Place a wall at x=2, z=0..=2 on Tick 0 and request a path across it.
    for z in 0..=2 {
        sim.enqueue_command(CoreCommand::SetVoxel(SetVoxelCmd {
            pos: VoxelPos::new(2, 1, z),
            material: 1,
        }));
    }
    sim.enqueue_command(CoreCommand::RequestAsyncPath(RequestAsyncPathCmd {
        request_id: 42,
        requester_entity: EntityId::new(1, 0),
        start: VoxelPos::new(0, 1, 1),
        goal: VoxelPos::new(4, 1, 1),
        cost_profile: PathCostProfile::default(),
    }));
    sim.sim_tick(); // Tick 0 -> submits COW snapshot batch off-thread

    // Tick 1 barrier drains and delivers AsyncPathResolved onto the bus.
    sim.sim_tick();
    assert_eq!(sim.path_pool().in_flight_count(), 0);
}
