//! Release benchmark. Timing and wall-clock budgets never influence simulation state.
use super::{RooftopDemoScene, Setup};
use crate::runtime::{Error, city_catalog};
use chromaturm_core::{
    CoreCommand, EntityId, RequestAsyncPathCmd, SetVoxelCmd, Simulation, SimulationConfig,
    TAG_ACTOR_PAWN, TypedKey, TypedStore, VoxelPos,
};
use chromaturm_shell::{
    render_consumer::RenderDeltaConsumer,
    renderer::{Camera, CameraPreset, PointLight, math::Vec3f, mesher::mesh_chunk},
};
use lib_factions_contract::{
    FactionBaseId, FactionId, RaidDoctrine,
    async_pool::{AbstractBaseSnapshot, AsyncFactionPool},
};
use lib_render_desc::slots::{MAT_NEON_AMBER, MAT_NEON_CYAN};
use lib_scenario_contract::city::*;
use lib_ui_contract::UI_TREE_KEY;
use std::{sync::Arc, time::Instant};

fn rank(samples: &[u128], p: usize) -> f64 {
    samples[(samples.len() * p).div_ceil(100) - 1] as f64 / 1e6
}

fn pools(sim: &Simulation, pawns: &[EntityId]) -> Result<(), Error> {
    let requests = pawns
        .iter()
        .enumerate()
        .map(|(i, &entity)| {
            let (x, z) = lane(i);
            (
                sim.tick(),
                RequestAsyncPathCmd {
                    request_id: i as u64,
                    requester_entity: entity,
                    start: VoxelPos::new(x, 1, z),
                    goal: VoxelPos::new((x + 50) % WIDTH, 1, z),
                    cost_profile: Default::default(),
                },
            )
        })
        .collect();
    let chunks = sim.voxels().chunks_cow_snapshot();
    let start = Instant::now();
    sim.path_pool().submit_batch(chunks, requests);
    let paths = sim.path_pool().drain_all_blocking();
    let path_ms = start.elapsed().as_secs_f64() * 1000.;
    let pool = AsyncFactionPool::new(2);
    let bases = Arc::new(
        pawns
            .iter()
            .map(|id| AbstractBaseSnapshot {
                base_id: FactionBaseId(id.to_u64()),
                faction_id: FactionId(1),
                opinion: -10,
                doctrine: RaidDoctrine::NonLethalStunBonkLootCapture,
                garrison_count: 1,
                supplies: 31,
                morale: 79,
                raid_readiness: 5,
            })
            .collect(),
    );
    let start = Instant::now();
    pool.submit_batch(sim.tick(), 1, bases);
    let results = pool.drain_all_blocking();
    let faction_ms = start.elapsed().as_secs_f64() * 1000.;
    println!(
        "city batch={} path_ms={path_ms:.4} faction_ms={faction_ms:.4}",
        pawns.len()
    );
    if paths.len() != pawns.len()
        || paths.iter().any(|r| r.path.is_none())
        || results.len() != pawns.len()
    {
        return Err("incomplete city worker batch".into());
    }
    if !cfg!(debug_assertions) && (path_ms > 500. || faction_ms > 100.) {
        return Err("city worker batch budget exceeded".into());
    }
    Ok(())
}

fn lights() -> Vec<PointLight> {
    (0..64)
        .map(|i| PointLight {
            position: Vec3f::new(7. + (i % 8) as f32 * 12., 6., 7. + (i / 8) as f32 * 12.),
            color: if (i + i / 8) % 2 == 0 {
                Vec3f::new(0.06, 0.8, 1.)
            } else {
                Vec3f::new(1., 0.09, 0.55)
            },
            intensity: 2.,
            radius: 12.,
        })
        .collect()
}

pub fn build_stress_city(cutaway: i32) -> Result<RooftopDemoScene, Error> {
    run(cutaway, 100)
}

fn run(cutaway: i32, samples: usize) -> Result<RooftopDemoScene, Error> {
    let mut sim = Simulation::new(SimulationConfig::default());
    sim.set_deterministic_path_barrier(true);
    let mut consumer = RenderDeltaConsumer::new(cutaway);
    let catalog = city_catalog(&mut sim)?;
    district(&mut Setup(&mut sim, &mut consumer));
    let (props, pawns) = populate(&mut Setup(&mut sim, &mut consumer));
    commute(&mut Setup(&mut sim, &mut consumer), &pawns, false);
    for _ in 0..4 {
        consumer.consume(sim.sim_tick());
    }
    drop(catalog.setup_guard);
    pools(&sim, &pawns)?;
    let dirty_chunks_remeshed = consumer.drain_remesh_queue();
    let mut remesh = Vec::new();
    let mut times = Vec::new();
    sim.reset_perf();
    let outbound: std::collections::BTreeMap<_, _> = pawns
        .iter()
        .enumerate()
        .map(|(i, &id)| (id, lane(i).0 < WIDTH / 2))
        .collect();
    let mut progress = std::collections::BTreeMap::<EntityId, [usize; 2]>::new();
    let leg = samples / 2;
    let edit_interval = leg.min(10);
    for step in 0..samples {
        if step == leg {
            commute(&mut Setup(&mut sim, &mut consumer), &pawns, true);
        }
        if step % edit_interval == 0 {
            for x in 0..WIDTH {
                for z in (6..WIDTH).step_by(PITCH as usize) {
                    sim.enqueue_command(CoreCommand::SetVoxel(SetVoxelCmd {
                        pos: VoxelPos::new(x, 0, z),
                        material: if step % (2 * edit_interval) == 0 {
                            MAT_NEON_CYAN
                        } else {
                            MAT_NEON_AMBER
                        },
                    }));
                }
            }
        }
        let start = Instant::now();
        let delta = sim.sim_tick();
        times.push(start.elapsed().as_nanos());
        // Count distinct ticks of travel in the commanded direction on each leg.
        let returning = step >= leg;
        let mut moved = std::collections::BTreeSet::new();
        for update in &delta.transform_updates {
            let Some(&east) = outbound.get(&update.entity) else {
                continue;
            };
            let dx = update.current.position.x - update.previous.position.x;
            let expected = if east != returning { dx > 0. } else { dx < 0. };
            if expected && moved.insert(update.entity) {
                progress.entry(update.entity).or_default()[usize::from(returning)] += 1;
            }
        }
        consumer.consume(delta);
        for coord in consumer.drain_remesh_queue() {
            let start = Instant::now();
            let mesh = mesh_chunk(consumer.chunks(), coord, &catalog.materials);
            if std::hint::black_box(&mesh).solid_voxels > 0 {
                remesh.push(start.elapsed().as_nanos());
            }
        }
    }
    println!("city independent_waves={}", sim.independent_wave_count());
    let disabled = sim.disabled_slice_ids();
    if !disabled.is_empty() {
        return Err(format!("disabled city guests {disabled:?}").into());
    }
    let perf = sim.perf_snapshot();
    let memory: u64 = perf.slices.iter().map(|s| s.memory_bytes).sum();
    let fuel = perf.work.wasm_fuel_consumed;
    times.sort_unstable();
    remesh.sort_unstable();
    if remesh.len() < 2 * dirty_chunks_remeshed.len() || remesh.is_empty() {
        return Err("incomplete city remesh workload".into());
    }
    let buildings = (0..BLOCKS)
        .flat_map(|x| (0..BLOCKS).map(move |z| (x, z)))
        .filter(|&(x, z)| {
            [3, 6].iter().all(|&y| {
                consumer
                    .chunks()
                    .get(VoxelPos::new(x * PITCH + 2, y, z * PITCH + 2))
                    != 0
            })
        })
        .count();
    let active = pawns
        .iter()
        .filter(|id| {
            progress
                .get(*id)
                .is_some_and(|ticks| ticks.iter().all(|&n| n >= leg.div_ceil(2)))
                && consumer
                    .renderable(**id)
                    .is_some_and(|r| r.tags.iter().any(|t| t == TAG_ACTOR_PAWN))
        })
        .count();
    let prop_count = props
        .iter()
        .filter(|id| consumer.renderable(**id).is_some())
        .count();
    let data = sim.active_data_only_slice_ids().len();
    let accent_lights = lights();
    println!(
        "city buildings={buildings} moving={active} props={prop_count} lights={} WASI={} data={data} linear_bytes={memory}",
        accent_lights.len(),
        perf.slices.len()
    );
    println!(
        "city n={samples} tick_ms p50={:.4} p95={:.4} p99={:.4} fuel_mean={} fuel_peak={} remesh_n={} remesh_ms p50={:.4} p95={:.4} max={:.4}",
        rank(&times, 50),
        rank(&times, 95),
        rank(&times, 99),
        fuel.mean,
        fuel.max,
        remesh.len(),
        rank(&remesh, 50),
        rank(&remesh, 95),
        rank(&remesh, 100)
    );
    for s in perf.slices.iter().take(30) {
        println!(
            "city guest={} p95_us={} max_us={} fuel={}",
            s.slice_id, s.p95_us, s.max_us, s.fuel_used
        );
    }
    let mut probes = 0;
    for id in sim
        .active_slice_ids()
        .into_iter()
        .filter(|id| id.starts_with("city_probe_"))
    {
        probes += 1;
        if sim.store().get(TypedKey::<u64>::new(id, 1))? != Some(sim.tick()) {
            return Err(format!("missing TypedStore heartbeat for {id}").into());
        }
    }
    let ui_tree = sim.store().get(UI_TREE_KEY)?;
    if !ui_tree.as_ref().is_some_and(|tree| {
        tree.panels.iter().any(|p| {
            p.owner_slice == "city_probe_000" && p.title == format!("City pulse {}", sim.tick())
        })
    }) {
        return Err("missing city probe UI update".into());
    }
    if let Some(dead) = perf.slices.iter().find(|s| {
        s.memory_bytes == 0 || (s.fuel_used == 0 && s.slice_id.starts_with("city_probe_"))
    }) {
        return Err(format!("inactive guest {}", dead.slice_id).into());
    }
    if buildings < 100
        || active < 300
        || prop_count < 300
        || data < 20
        || perf.slices.len() < 500
        || accent_lights.len() < 64
        || probes == 0
        || perf.work.kv_writes.last < probes
    {
        return Err("city workload incomplete".into());
    }
    if fuel.max > 160_000_000
        || memory > 700_000_000
        || (!cfg!(debug_assertions) && (rank(&times, 95) > 125. || rank(&remesh, 95) > 18.))
    {
        return Err("city regression budget exceeded".into());
    }
    Ok(RooftopDemoScene {
        sim,
        consumer,
        palette: catalog.materials,
        prefabs: catalog.prefabs,
        dirty_chunks_remeshed,
        vender: props[0],
        runner_vending: pawns[0],
        runner_rooftop: pawns[1],
        neon_bed: props[0],
        rooftop_kiosk: None,
        exit_door: None,
        selected_pawn: None,
        fog_bounds: None,
        weather: None,
        camera: Camera {
            position: Vec3f::new(141., 94., 151.),
            target: Vec3f::new(50., 3., 50.),
            up: Vec3f::Y,
            fov_y_degrees: 43.,
            near: 0.5,
            far: 350.,
        },
        camera_preset: CameraPreset::Tactical,
        interpolation_alpha: 0.5,
        accent_lights,
        ui_tree,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn city_mounts_and_runs_the_full_population() {
        let scene = run(16, 6).unwrap();
        assert!(scene.sim.active_slice_ids().len() >= 500);
        assert_eq!(scene.sim.active_data_only_slice_ids().len(), 20);
        assert!(scene.consumer.renderable_count() >= 600);
        assert_eq!(scene.accent_lights.len(), 64);
        assert_eq!(scene.sim.perf_snapshot().sample_count, 6);
        assert!(scene.sim.independent_wave_count() >= 6);
    }
}
