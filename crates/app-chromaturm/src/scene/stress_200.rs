use std::ops::Add;

use chromaturm_core::{
    CoreCommand, DispenseItemCmd, Simulation, SimulationConfig, SpawnEntityCmd, Transform,
    TypedStore, Vec3,
};
use chromaturm_shell::render_consumer::RenderDeltaConsumer;
use chromaturm_shell::renderer::math::Vec3f;
use chromaturm_shell::renderer::{Camera, CameraPreset, PointLight};
use lib_render_desc::WeatherVisualState;
use slice_acid_rain::{
    AcidRainConfig, AcidRainSlice, ELEMENT_ACID_PUDDLE, ELEMENT_RAIN_COLLECTOR, WEATHER_STATE_KEY,
};
use slice_faulty_vending::FaultyVendingSlice;
use slice_movement::{MovementSlice, SetMoveTarget};
use slice_needs::NeedsSlice;
use slice_voxel_build::VoxelBuildSlice;

use super::RooftopDemoScene;
use super::stress_200_voxels::dispatch_stress_200_enclave_voxels;
use crate::catalog::{build_material_palette, build_prefab_registry};

/// Camera framing tailored for the larger 28x12x28 `--stress-200` multi-story enclave.
pub fn camera_for_stress_200_preset(preset: CameraPreset) -> Camera {
    match preset {
        CameraPreset::Tactical => Camera {
            position: Vec3f::new(43.0, 29.5, 44.0),
            target: Vec3f::new(12.5, 3.8, 12.5),
            up: Vec3f::Y,
            fov_y_degrees: 38.0,
            near: 0.3,
            far: 200.0,
        },
        CameraPreset::Closeup => Camera {
            position: Vec3f::new(26.0, 14.0, 27.0),
            target: Vec3f::new(13.0, 3.0, 13.0),
            up: Vec3f::Y,
            fov_y_degrees: 38.0,
            near: 0.25,
            far: 160.0,
        },
        CameraPreset::SideMacro => Camera {
            position: Vec3f::new(14.0, 13.5, 52.0),
            target: Vec3f::new(14.0, 5.5, 12.0),
            up: Vec3f::Y,
            fov_y_degrees: 36.0,
            near: 0.3,
            far: 200.0,
        },
        CameraPreset::SideRoom => Camera {
            position: Vec3f::new(14.0, 6.2, 24.0),
            target: Vec3f::new(14.0, 3.5, 10.0),
            up: Vec3f::Y,
            fov_y_degrees: 36.0,
            near: 0.25,
            far: 160.0,
        },
    }
}

/// Builds a multi-story 28x12x28 cyberpunk voxel enclave populated with 210 active blocky
/// runner pawns across ground plaza, mezzanine decks, skybridges, and rooftop penthouse.
///
/// Mounts all 5 uniform workspace slices (`slice-voxel-build`, `slice-movement`, `slice-needs`,
/// `slice-faulty-vending`, `slice-acid-rain`), runs 20 simulation ticks so `Simulation::perf_snapshot()`
/// contains rich rolling telemetry, and respects `AGENTS.md`'s simple-voxel-shapes rule.
pub fn build_stress_200_enclave_scene(
    initial_cutaway_y: i32,
    camera_preset: CameraPreset,
    acid_rain: bool,
) -> RooftopDemoScene {
    let mut sim = Simulation::new(SimulationConfig {
        tick_hz: 20,
        max_ticks_per_frame: 5,
    });
    let mut consumer = RenderDeltaConsumer::new(initial_cutaway_y);
    let palette = build_material_palette();
    let prefabs = build_prefab_registry();

    // High placement budget so the 28x12x28 multi-story enclave finishes building in ticks 0..=2.
    sim.mount_slice(Box::new(VoxelBuildSlice::new(4096)))
        .expect("mount slice-voxel-build");
    sim.mount_slice(Box::new(MovementSlice::new(0.28)))
        .expect("mount slice-movement");
    sim.mount_slice(Box::new(NeedsSlice::default()))
        .expect("mount slice-needs");
    sim.mount_slice(Box::new(FaultyVendingSlice::new(0x2077_0200, 100)))
        .expect("mount slice-faulty-vending");

    let rain_cfg = if acid_rain {
        AcidRainConfig {
            seed: 0xAC1D_0200,
            clear_ticks: 3,
            drizzle_ticks: 3,
            downpour_ticks: 40,
            phase_jitter_ticks: 0,
            exposed_mood_penalty: 3.0,
            spark_interval_ticks: 2,
        }
    } else {
        AcidRainConfig {
            seed: 0xAC1D_0200,
            clear_ticks: 100,
            drizzle_ticks: 10,
            downpour_ticks: 10,
            phase_jitter_ticks: 0,
            exposed_mood_penalty: 3.0,
            spark_interval_ticks: 2,
        }
    };
    sim.mount_slice(Box::new(AcidRainSlice::new(rain_cfg)))
        .expect("mount slice-acid-rain");

    dispatch_stress_200_enclave_voxels(&mut sim);

    // 1. Seed cyberpunk kiosk, bed, and utility props (strictly simple voxel prefabs).
    let vending_positions = [
        Vec3::new(6.0, 1.0, 13.0),
        Vec3::new(19.0, 1.0, 13.0),
        Vec3::new(19.0, 1.0, 21.0),
        Vec3::new(6.5, 5.0, 4.5),
        Vec3::new(20.5, 5.0, 5.5),
        Vec3::new(5.5, 9.0, 4.5),
    ];
    for pos in vending_positions {
        sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
            element_id: "slice_faulty_vending:synth_noodle_vender".into(),
            transform: Transform::from_xyz(pos.x, pos.y, pos.z),
            mesh: None,
        }));
    }

    let bed_positions = [
        Vec3::new(3.0, 1.0, 4.0),
        Vec3::new(3.0, 1.0, 7.0),
        Vec3::new(19.0, 1.0, 4.0),
    ];
    for pos in bed_positions {
        sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
            element_id: "slice_needs:neon_bed".into(),
            transform: Transform::from_xyz(pos.x, pos.y, pos.z),
            mesh: None,
        }));
    }

    let collector_positions = [
        Vec3::new(9.0, 9.0, 3.0),
        Vec3::new(24.0, 5.0, 3.0),
        Vec3::new(8.5, 5.0, 22.5),
    ];
    for pos in collector_positions {
        sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
            element_id: ELEMENT_RAIN_COLLECTOR.into(),
            transform: Transform::from_xyz(pos.x, pos.y, pos.z),
            mesh: None,
        }));
    }

    if acid_rain {
        for pos in [
            Vec3::new(16.0, 1.0, 18.0),
            Vec3::new(22.0, 1.0, 24.0),
            Vec3::new(7.0, 9.0, 7.0),
        ] {
            sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
                element_id: ELEMENT_ACID_PUDDLE.into(),
                transform: Transform::from_xyz(pos.x, pos.y, pos.z),
                mesh: None,
            }));
        }
    }

    // 2. Spawn 210 blocky voxel runner pawns across ground plaza, mezzanines, skybridge & rooftop.
    let pawn_spawns = generate_stress_200_pawn_routes();
    assert!(
        pawn_spawns.len() >= 200,
        "stress-200 scene must spawn at least 200 pawns"
    );
    for &(start, _target) in &pawn_spawns {
        sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
            element_id: "slice_movement:runner_pawn".into(),
            transform: Transform::from_xyz(start.x, start.y, start.z),
            mesh: None,
        }));
    }

    // Tick 0: materialize all entities and build the bulk of the multi-story enclave.
    let d0 = sim.sim_tick();
    consumer.consume(d0);

    let all_ids = sim.entity_ids();
    let vender = all_ids[0];
    let vender_mid = all_ids[3];
    let vender_top = all_ids[5];
    let neon_bed = all_ids[vending_positions.len()];
    let prop_count = vending_positions.len()
        + bed_positions.len()
        + collector_positions.len()
        + if acid_rain { 3 } else { 0 };
    let pawn_ids = &all_ids[prop_count..];
    let runner_vending = pawn_ids[0];
    let runner_rooftop = *pawn_ids.last().expect("at least one rooftop pawn");

    // Dispatch SetMoveTarget Tier 4 contracts for every runner pawn.
    for (&pawn_id, &(_start, target)) in pawn_ids.iter().zip(pawn_spawns.iter()) {
        sim.dispatch_contract_command(&SetMoveTarget {
            entity: pawn_id,
            target,
        });
    }

    // Ticks 1..=18: finish enclave voxels, walk 210 pawns smoothly, and build rolling PerfSnapshot.
    for _ in 1..=18 {
        let delta = sim.sim_tick();
        consumer.consume(delta);
    }

    // Tick 19: trigger synth-noodle vending malfunctions on 3 kiosks for sparks + contrast visors.
    for (kiosk, recipient) in [
        (vender, pawn_ids[0]),
        (vender_mid, pawn_ids[pawn_ids.len() / 2]),
        (vender_top, runner_rooftop),
    ] {
        sim.enqueue_command(CoreCommand::DispenseItem(DispenseItemCmd {
            dispenser: kiosk,
            recipient,
            item_element_id: "slice_faulty_vending:synth_noodles".into(),
        }));
    }
    let d19 = sim.sim_tick();
    consumer.consume(d19);

    let dirty_chunks_remeshed = consumer.drain_remesh_queue();
    let camera = camera_for_stress_200_preset(camera_preset);
    let weather = if acid_rain {
        sim.store()
            .get(WEATHER_STATE_KEY)
            .ok()
            .flatten()
            .map(WeatherVisualState::from)
    } else {
        None
    };

    // Curated neon accent lights across ground courtyard, mezzanines, skybridge & rooftop penthouse.
    let mut accent_lights = vec![
        PointLight {
            position: Vec3f::new(20.0, 4.2, 20.0),
            color: Vec3f::new(0.06, 0.90, 1.0),
            intensity: 1.55,
            radius: 14.0,
        },
        PointLight {
            position: Vec3f::new(13.5, 4.0, 13.5),
            color: Vec3f::new(1.0, 0.14, 0.68),
            intensity: 1.55,
            radius: 13.0,
        },
        PointLight {
            position: Vec3f::new(6.0, 3.2, 6.0),
            color: Vec3f::new(0.08, 0.85, 1.0),
            intensity: 1.35,
            radius: 11.0,
        },
        PointLight {
            position: Vec3f::new(21.0, 7.2, 6.0),
            color: Vec3f::new(1.0, 0.18, 0.72),
            intensity: 1.40,
            radius: 11.5,
        },
        PointLight {
            position: Vec3f::new(6.0, 7.2, 20.0),
            color: Vec3f::new(0.05, 0.92, 1.0),
            intensity: 1.40,
            radius: 11.5,
        },
        PointLight {
            position: Vec3f::new(14.5, 6.8, 6.0),
            color: Vec3f::new(1.0, 0.62, 0.14),
            intensity: 1.35,
            radius: 9.5,
        },
        PointLight {
            position: Vec3f::new(5.5, 11.2, 5.5),
            color: Vec3f::new(0.08, 0.92, 1.0),
            intensity: 1.45,
            radius: 11.0,
        },
        PointLight {
            position: Vec3f::new(1.5, 11.5, 1.5),
            color: Vec3f::new(1.0, 0.58, 0.12),
            intensity: 1.40,
            radius: 10.0,
        },
        PointLight {
            position: Vec3f::new(26.5, 3.0, 26.5),
            color: Vec3f::new(0.05, 0.88, 1.0),
            intensity: 1.25,
            radius: 11.0,
        },
        PointLight {
            position: Vec3f::new(26.5, 6.5, 10.0),
            color: Vec3f::new(1.0, 0.58, 0.12),
            intensity: 1.25,
            radius: 9.5,
        },
        PointLight {
            position: Vec3f::new(10.0, 6.5, 25.0),
            color: Vec3f::new(1.0, 0.16, 0.66),
            intensity: 1.25,
            radius: 9.5,
        },
        PointLight {
            position: Vec3f::new(14.0, 3.2, 25.5),
            color: Vec3f::new(0.06, 0.90, 1.0),
            intensity: 1.20,
            radius: 10.5,
        },
    ];
    for &delta_light in consumer.active_lights() {
        let mut light = PointLight::from(delta_light);
        light.position = light.position.add(Vec3f::new(0.0, 1.35, 0.85));
        light.radius = light.radius.max(6.5);
        accent_lights.push(light);
    }

    RooftopDemoScene {
        sim,
        consumer,
        palette,
        prefabs,
        dirty_chunks_remeshed,
        vender,
        runner_vending,
        runner_rooftop,
        neon_bed,
        rooftop_kiosk: Some(vender_top),
        exit_door: None,
        selected_pawn: None,
        fog_bounds: None,
        weather,
        camera,
        camera_preset,
        interpolation_alpha: 0.5,
        accent_lights,
        ui_tree: None,
    }
}

/// Returns `(start_pos, move_target)` pairs for 210 blocky runner pawns spread cleanly across
/// the 28x12x28 multi-story cyberpunk enclave.
fn generate_stress_200_pawn_routes() -> Vec<(Vec3, Vec3)> {
    let mut routes = Vec::with_capacity(210);

    let mut push_grid = |x0: f32,
                         z0: f32,
                         y: f32,
                         cols: usize,
                         rows: usize,
                         spacing_x: f32,
                         spacing_z: f32,
                         walk_dx: f32,
                         walk_dz: f32| {
        for r in 0..rows {
            for c in 0..cols {
                let jitter_x = (((r * 7 + c * 13) % 5) as f32 - 2.0) * 0.08;
                let jitter_z = (((r * 11 + c * 5) % 5) as f32 - 2.0) * 0.08;
                let sx = x0 + (c as f32) * spacing_x + jitter_x;
                let sz = z0 + (r as f32) * spacing_z + jitter_z;
                let dir = if (r + c).is_multiple_of(2) { 1.0 } else { -1.0 };
                let tx = (sx + walk_dx * dir).clamp(x0 - 0.3, x0 + (cols as f32) * spacing_x);
                let tz = (sz + walk_dz * dir).clamp(z0 - 0.3, z0 + (rows as f32) * spacing_z);
                routes.push((Vec3::new(sx, y, sz), Vec3::new(tx, y, tz)));
            }
        }
    };

    // 1. Ground plaza SE open neon courtyard (9 x 10 = 90 pawns)
    push_grid(13.2, 13.8, 1.0, 9, 10, 1.45, 1.32, 1.8, 1.4);
    // 2. Ground plaza sheltered NW + NE + SW lanes (40 pawns)
    push_grid(2.6, 2.6, 1.0, 5, 4, 1.9, 2.0, 1.5, 0.8);
    push_grid(16.8, 2.8, 1.0, 5, 4, 1.8, 2.0, 1.4, 0.9);
    // 3. Level 1 NW Mezzanine deck (6 x 4 = 24 pawns)
    push_grid(2.2, 2.2, 5.0, 6, 4, 1.72, 2.05, 1.4, 1.0);
    // 4. Level 1 NE Mezzanine deck (5 x 4 = 20 pawns)
    push_grid(17.2, 2.2, 5.0, 5, 4, 1.75, 2.05, 1.3, 1.0);
    // 5. Level 1 SW Terrace deck (5 x 4 = 20 pawns)
    push_grid(2.2, 16.2, 5.0, 5, 4, 1.75, 2.0, 1.3, 1.0);
    // 6. Level 2 Rooftop Penthouse deck (4 x 3 = 12 pawns)
    push_grid(2.4, 2.4, 9.0, 4, 3, 2.0, 2.1, 1.2, 0.9);
    // Additional skybridge (2) and upper-rooftop (2) runners -> 210 total pawns.
    routes.push((Vec3::new(13.8, 5.0, 5.2), Vec3::new(15.6, 5.0, 5.2)));
    routes.push((Vec3::new(15.2, 5.0, 6.6), Vec3::new(13.4, 5.0, 6.6)));
    routes.push((Vec3::new(3.5, 9.0, 8.2), Vec3::new(7.5, 9.0, 8.2)));
    routes.push((Vec3::new(8.2, 9.0, 5.0), Vec3::new(8.2, 9.0, 8.0)));

    routes
}
