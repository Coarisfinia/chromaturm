//! Cyberpunk Rooftop Demo Scene composed inside `app-chromaturm`.
//!
//! Wires `core-sim`, `core-shell`, `lib-render-desc`, and the five uniform vertical
//! slices strictly through the Central Event Bus and `RenderDelta` COW chunk stream
//! (the renderer never reads `Simulation::voxels()` directly).

use std::ops::Add;

use chromaturm_core::{
    ChunkCoord, CoreCommand, DispenseItemCmd, EntityId, Simulation, SimulationConfig,
    SpawnEntityCmd, Transform, TypedStore, Vec3, VoxelPos,
};
use chromaturm_shell::render_consumer::RenderDeltaConsumer;
use chromaturm_shell::renderer::math::Vec3f;
use chromaturm_shell::renderer::{Camera, CameraPreset, PointLight};
use lib_render_desc::{MaterialPalette, VoxelPrefabRegistry, WeatherVisualState};
use slice_acid_rain::{
    AcidRainConfig, AcidRainSlice, ELEMENT_ACID_PUDDLE, ELEMENT_RAIN_COLLECTOR, WEATHER_STATE_KEY,
};
use slice_faulty_vending::FaultyVendingSlice;
use slice_movement::{MovementSlice, SetMoveTarget};
use slice_needs::NeedsSlice;
use slice_voxel_build::{
    DesignateBuild, MAT_CATWALK_GRATE, MAT_CHROME_STEEL, MAT_NEON_AMBER, MAT_NEON_CONCRETE,
    MAT_NEON_CYAN, MAT_NEON_MAGENTA, VoxelBuildSlice,
};

use crate::catalog::{build_material_palette, build_prefab_registry};

/// Built simulation world + shell delta consumer + data-driven render descriptors.
#[derive(Debug)]
pub struct RooftopDemoScene {
    pub sim: Simulation,
    pub consumer: RenderDeltaConsumer,
    pub palette: MaterialPalette,
    pub prefabs: VoxelPrefabRegistry,
    pub dirty_chunks_remeshed: Vec<ChunkCoord>,
    pub vender: EntityId,
    pub runner_vending: EntityId,
    pub runner_rooftop: EntityId,
    pub neon_bed: EntityId,
    pub rooftop_kiosk: Option<EntityId>,
    pub weather: Option<WeatherVisualState>,
    pub camera: Camera,
    pub camera_preset: CameraPreset,
    pub interpolation_alpha: f32,
    pub accent_lights: Vec<PointLight>,
}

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
        weather,
        camera,
        camera_preset,
        interpolation_alpha: 0.5,
        accent_lights,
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

fn dispatch_stress_200_enclave_voxels(sim: &mut Simulation) {
    let mut designate = |pos: VoxelPos, material| {
        sim.dispatch_contract_command(&DesignateBuild { pos, material });
    };

    // 1. Ground plaza slab (y = 0, 28x28) with neon avenue grids & catwalk lanes.
    for x in 0..28 {
        for z in 0..28 {
            let mat = if (x == 27 && (2..26).contains(&z)) || (z == 27 && (2..26).contains(&x)) {
                MAT_NEON_CYAN
            } else if (x == 12 && (2..26).contains(&z)) || (z == 12 && (2..26).contains(&x)) {
                MAT_NEON_MAGENTA
            } else if (x == 13 || x == 14) && (2..26).contains(&z)
                || (z == 13 || z == 14) && (2..26).contains(&x)
            {
                MAT_CATWALK_GRATE
            } else if (x == 0 || x == 27) && (z == 0 || z == 27) {
                MAT_CHROME_STEEL
            } else {
                MAT_NEON_CONCRETE
            };
            designate(VoxelPos::new(x, 0, z), mat);
        }
    }

    // Protruding cantilevered perimeter catwalks around open front edges (y = 0).
    for i in 1..27 {
        designate(VoxelPos::new(28, 0, i), MAT_CATWALK_GRATE);
        designate(VoxelPos::new(i, 0, 28), MAT_CATWALK_GRATE);
    }
    for (x, z) in [(28, 0), (28, 27), (0, 28), (27, 28), (28, 28)] {
        designate(VoxelPos::new(x, 0, z), MAT_CHROME_STEEL);
    }

    // 2. Corner steel megastructure spine (y = 0..11) + glowing amber rooftop beacon.
    for y in 0..11 {
        designate(VoxelPos::new(0, y, 0), MAT_CHROME_STEEL);
    }
    designate(VoxelPos::new(0, 11, 0), MAT_NEON_AMBER);

    // 3. Stepped backdrop walls along x=0 and z=0 with glowing neon billboard bands.
    for z in 1..28 {
        let max_y = if z <= 11 {
            11
        } else if z <= 22 {
            7
        } else {
            4
        };
        for y in 1..max_y {
            let mat = if z % 6 == 0 || z == 27 {
                MAT_CHROME_STEEL
            } else if y == 3 && (2..25).contains(&z) {
                MAT_NEON_CYAN
            } else if y == 6 && (2..21).contains(&z) {
                MAT_NEON_MAGENTA
            } else if y == 9 && (2..10).contains(&z) {
                MAT_NEON_CYAN
            } else {
                MAT_NEON_CONCRETE
            };
            designate(VoxelPos::new(0, y, z), mat);
        }
    }
    for x in 1..28 {
        let max_y = if x <= 11 {
            11
        } else if x <= 22 {
            7
        } else {
            4
        };
        for y in 1..max_y {
            let mat = if x % 6 == 0 || x == 27 {
                MAT_CHROME_STEEL
            } else if y == 3 && (2..25).contains(&x) {
                MAT_NEON_MAGENTA
            } else if y == 6 && (2..21).contains(&x) {
                MAT_NEON_CYAN
            } else if y == 9 && (2..10).contains(&x) {
                MAT_NEON_MAGENTA
            } else {
                MAT_NEON_CONCRETE
            };
            designate(VoxelPos::new(x, y, 0), mat);
        }
    }

    // 4. Level 1 Mezzanine Decks (y = 4) + connecting skybridges + steel columns.
    // 4a. NW Mezzanine (x=1..13, z=1..11)
    for x in 1..13 {
        for z in 1..11 {
            let mat = if (x == 12 && (1..10).contains(&z)) || (z == 10 && (1..12).contains(&x)) {
                MAT_NEON_CYAN
            } else if x == 12 && z == 10 {
                MAT_CHROME_STEEL
            } else {
                MAT_NEON_CONCRETE
            };
            designate(VoxelPos::new(x, 4, z), mat);
        }
    }
    // 4b. NE Mezzanine (x=16..26, z=1..11)
    for x in 16..26 {
        for z in 1..11 {
            let mat = if (x == 25 && (1..10).contains(&z))
                || (z == 10 && (16..25).contains(&x))
                || (x == 16 && (1..10).contains(&z))
            {
                MAT_NEON_MAGENTA
            } else if (x == 25 || x == 16) && z == 10 {
                MAT_CHROME_STEEL
            } else {
                MAT_NEON_CONCRETE
            };
            designate(VoxelPos::new(x, 4, z), mat);
        }
    }
    // 4c. Catwalk Skybridge connecting NW & NE decks (x=13..16, z=4..8)
    for x in 13..16 {
        for z in 4..8 {
            let mat = if z == 4 || z == 7 {
                MAT_NEON_AMBER
            } else {
                MAT_CATWALK_GRATE
            };
            designate(VoxelPos::new(x, 4, z), mat);
        }
    }
    // 4d. SW Terrace Deck (x=1..11, z=15..25) + connecting catwalk bridge (x=4..8, z=11..15)
    for x in 1..11 {
        for z in 15..25 {
            let mat = if (x == 10 && (15..24).contains(&z)) || (z == 24 && (1..10).contains(&x)) {
                MAT_NEON_CYAN
            } else if x == 10 && z == 24 {
                MAT_CHROME_STEEL
            } else {
                MAT_NEON_CONCRETE
            };
            designate(VoxelPos::new(x, 4, z), mat);
        }
    }
    for x in 4..8 {
        for z in 11..15 {
            let mat = if x == 4 || x == 7 {
                MAT_NEON_AMBER
            } else {
                MAT_CATWALK_GRATE
            };
            designate(VoxelPos::new(x, 4, z), mat);
        }
    }

    // Ground-to-Level-1 steel support pillars.
    for &(cx, cz) in &[
        (12, 10),
        (12, 1),
        (1, 10),
        (16, 10),
        (25, 10),
        (25, 1),
        (10, 15),
        (10, 24),
        (1, 24),
    ] {
        for y in 1..4 {
            designate(VoxelPos::new(cx, y, cz), MAT_CHROME_STEEL);
        }
    }
    // Mezzanine corner amber beacons.
    designate(VoxelPos::new(25, 5, 10), MAT_NEON_AMBER);
    designate(VoxelPos::new(10, 5, 24), MAT_NEON_AMBER);
    designate(VoxelPos::new(12, 5, 10), MAT_NEON_AMBER);

    // 5. Level 2 Rooftop Penthouse Deck (y = 8, x=1..11, z=1..10) + steel pillars.
    for x in 1..11 {
        for z in 1..10 {
            let mat = if (x == 10 && (1..9).contains(&z)) || (z == 9 && (1..10).contains(&x)) {
                MAT_NEON_MAGENTA
            } else if x == 10 && z == 9 {
                MAT_CHROME_STEEL
            } else {
                MAT_NEON_CONCRETE
            };
            designate(VoxelPos::new(x, 8, z), mat);
        }
    }
    for &(cx, cz) in &[(10, 9), (10, 1), (1, 9)] {
        for y in 5..8 {
            designate(VoxelPos::new(cx, y, cz), MAT_CHROME_STEEL);
        }
    }
    designate(VoxelPos::new(10, 9, 9), MAT_NEON_AMBER);

    // Upper rooftop cornice accents (y = 10).
    for z in 1..6 {
        designate(VoxelPos::new(1, 10, z), MAT_CHROME_STEEL);
    }
    for x in 2..6 {
        designate(VoxelPos::new(x, 10, 1), MAT_CHROME_STEEL);
    }
    designate(VoxelPos::new(2, 10, 2), MAT_NEON_CYAN);
}

/// Returns the camera framing for `preset` (tactical overview vs interior close-up).
pub fn camera_for_preset(preset: CameraPreset) -> Camera {
    match preset {
        CameraPreset::Tactical => Camera {
            position: Vec3f::new(23.5, 16.4, 24.0),
            target: Vec3f::new(4.9, 3.2, 4.9),
            up: Vec3f::Y,
            fov_y_degrees: 36.0,
            near: 0.25,
            far: 140.0,
        },
        CameraPreset::Closeup => Camera {
            position: Vec3f::new(12.2, 8.6, 12.8),
            target: Vec3f::new(4.3, 1.9, 3.3),
            up: Vec3f::Y,
            fov_y_degrees: 37.0,
            near: 0.2,
            far: 100.0,
        },
    }
}

/// Populates the 2-level cyberpunk rooftop building (4 slices by default, 5 slices when
/// `acid_rain` is `true`) and steps fixed-timestep simulation ticks via the Event Bus.
pub fn build_rooftop_demo_scene(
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

    // Budget 128 placements/tick so the 2-level structure finishes construction across ticks 0..=4.
    sim.mount_slice(Box::new(VoxelBuildSlice::new(128)))
        .expect("mount slice-voxel-build");
    sim.mount_slice(Box::new(MovementSlice::new(0.38)))
        .expect("mount slice-movement");
    sim.mount_slice(Box::new(NeedsSlice::default()))
        .expect("mount slice-needs");
    sim.mount_slice(Box::new(FaultyVendingSlice::new(0x2077, 100)))
        .expect("mount slice-faulty-vending");

    // Dispatch all rooftop build designations cleanly via Tier 4 DesignateBuild contract commands.
    dispatch_two_level_cyberpunk_rooftop(&mut sim);

    if acid_rain {
        let rain_slice = AcidRainSlice::new(AcidRainConfig {
            seed: 0xAC1D_2077,
            clear_ticks: 3,
            drizzle_ticks: 2,
            downpour_ticks: 20,
            phase_jitter_ticks: 0,
            exposed_mood_penalty: 5.0,
            spark_interval_ticks: 1,
        });
        sim.mount_slice(Box::new(rain_slice))
            .expect("mount slice-acid-rain");
    }

    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "slice_faulty_vending:synth_noodle_vender".into(),
        transform: Transform::from_xyz(5.6, 1.0, 1.8),
        mesh: None,
    }));
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "slice_movement:runner_pawn".into(),
        transform: Transform::from_xyz(6.2, 1.0, 3.7),
        mesh: None,
    }));
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "slice_movement:runner_pawn".into(),
        transform: Transform::from_xyz(2.8, 6.0, 3.4),
        mesh: None,
    }));
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "slice_needs:neon_bed".into(),
        transform: Transform::from_xyz(1.9, 1.0, 2.5),
        mesh: None,
    }));

    if acid_rain {
        sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
            element_id: "slice_faulty_vending:synth_noodle_vender".into(),
            transform: Transform::from_xyz(2.3, 6.0, 3.6),
            mesh: None,
        }));
        sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
            element_id: ELEMENT_RAIN_COLLECTOR.into(),
            transform: Transform::from_xyz(5.4, 6.0, 1.8),
            mesh: None,
        }));
        sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
            element_id: ELEMENT_ACID_PUDDLE.into(),
            transform: Transform::from_xyz(4.0, 6.0, 4.7),
            mesh: None,
        }));
        sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
            element_id: ELEMENT_ACID_PUDDLE.into(),
            transform: Transform::from_xyz(8.2, 1.0, 7.6),
            mesh: None,
        }));
    }

    // Tick 0: spawn entities and begin placing voxels.
    let d0 = sim.sim_tick();
    consumer.consume(d0);

    let ids = sim.entity_ids();
    let vender = ids[0];
    let runner_vending = ids[1];
    let runner_rooftop = ids[2];
    let neon_bed = ids[3];
    let rooftop_kiosk = if acid_rain { Some(ids[4]) } else { None };

    // Direct both runners via Tier 4 SetMoveTarget contract commands handled by MovementSlice.
    sim.dispatch_contract_command(&SetMoveTarget {
        entity: runner_vending,
        target: Vec3::new(5.6, 1.0, 3.7),
    });
    sim.dispatch_contract_command(&SetMoveTarget {
        entity: runner_rooftop,
        target: Vec3::new(4.7, 6.0, 3.8),
    });

    // Ticks 1..=5: complete 2-level voxel build and walk both runners smoothly via MovementSlice.
    for _ in 1..=5 {
        let delta = sim.sim_tick();
        consumer.consume(delta);
    }

    // Tick 6: dispense synth-noodles (settling DispenseItem -> FaultyVending -> Needs -> Expression in 1 tick!).
    if !acid_rain {
        sim.enqueue_command(CoreCommand::DispenseItem(DispenseItemCmd {
            dispenser: vender,
            recipient: runner_vending,
            item_element_id: "slice_faulty_vending:synth_noodles".into(),
        }));
    }
    let d6 = sim.sim_tick();
    consumer.consume(d6);

    let dirty_chunks_remeshed = consumer.drain_remesh_queue();
    let camera = camera_for_preset(camera_preset);
    let weather = sim
        .store()
        .get(WEATHER_STATE_KEY)
        .ok()
        .flatten()
        .map(WeatherVisualState::from);

    let mut accent_lights = vec![
        PointLight {
            position: Vec3f::new(9.8, 1.6, 5.5),
            color: if acid_rain {
                Vec3f::new(0.14, 0.96, 0.44)
            } else {
                Vec3f::new(0.04, 0.88, 1.0)
            },
            intensity: 1.25,
            radius: 8.0,
        },
        PointLight {
            position: Vec3f::new(4.2, 2.6, 4.2),
            color: Vec3f::new(1.0, 0.14, 0.68),
            intensity: 1.35,
            radius: 7.5,
        },
    ];
    for &delta_light in consumer.active_lights() {
        let mut light = PointLight::from(delta_light);
        light.position = light.position.add(Vec3f::new(0.0, 1.35, 0.85));
        light.radius = light.radius.max(6.0);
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
        rooftop_kiosk,
        weather,
        camera,
        camera_preset,
        interpolation_alpha: 0.5,
        accent_lights,
    }
}

fn dispatch_two_level_cyberpunk_rooftop(sim: &mut Simulation) {
    let mut designate = |pos: VoxelPos, material| {
        sim.dispatch_contract_command(&DesignateBuild { pos, material });
    };

    // 1. Ground-floor wet concrete slab (y = 0, 10x10) with glowing cyan perimeter & magenta interior strip.
    for x in 0..10 {
        for z in 0..10 {
            let mat = if (x == 9 && (2..8).contains(&z)) || (z == 9 && (2..8).contains(&x)) {
                MAT_NEON_CYAN
            } else if (x == 7 && (2..6).contains(&z)) || (z == 6 && (2..7).contains(&x)) {
                MAT_NEON_MAGENTA
            } else if (x == 5 || x == 6) && (7..9).contains(&z) {
                MAT_CATWALK_GRATE
            } else if (x == 9 && z == 9) || (x == 0 && z == 9) || (x == 9 && z == 0) {
                MAT_CHROME_STEEL
            } else {
                MAT_NEON_CONCRETE
            };
            designate(VoxelPos::new(x, 0, z), mat);
        }
    }

    // Protruding cantilevered metal catwalk grates around the open front edges (y = 0).
    for z in 1..9 {
        designate(VoxelPos::new(10, 0, z), MAT_CATWALK_GRATE);
    }
    for x in 1..9 {
        designate(VoxelPos::new(x, 0, 10), MAT_CATWALK_GRATE);
    }
    designate(VoxelPos::new(10, 0, 0), MAT_CHROME_STEEL);
    designate(VoxelPos::new(10, 0, 9), MAT_CHROME_STEEL);
    designate(VoxelPos::new(0, 0, 10), MAT_CHROME_STEEL);
    designate(VoxelPos::new(9, 0, 10), MAT_CHROME_STEEL);

    // 2. Corner steel spine (y = 0..9) + glowing rooftop amber beacon at (0, 9, 0).
    for y in 0..9 {
        designate(VoxelPos::new(0, y, 0), MAT_CHROME_STEEL);
    }
    designate(VoxelPos::new(0, 9, 0), MAT_NEON_AMBER);

    // 3. Ground-floor back walls (y = 1..5).
    for z in 1..10 {
        let max_y = if z <= 6 {
            5
        } else if z <= 8 {
            4
        } else {
            3
        };
        for y in 1..max_y {
            let mat = if z == 9 || z == 6 {
                MAT_CHROME_STEEL
            } else if y == 3 && (2..6).contains(&z) {
                MAT_NEON_CYAN
            } else {
                MAT_NEON_CONCRETE
            };
            designate(VoxelPos::new(0, y, z), mat);
        }
    }

    for x in 1..10 {
        let max_y = if x <= 7 {
            5
        } else if x <= 8 {
            4
        } else {
            3
        };
        for y in 1..max_y {
            let mat = if x == 9 || x == 7 {
                MAT_CHROME_STEEL
            } else if y == 3 && (2..6).contains(&x) {
                MAT_NEON_MAGENTA
            } else {
                MAT_NEON_CONCRETE
            };
            designate(VoxelPos::new(x, y, 0), mat);
        }
    }

    // Ground-floor interior low divider counter.
    designate(VoxelPos::new(3, 1, 1), MAT_NEON_CONCRETE);
    designate(VoxelPos::new(3, 1, 2), MAT_CHROME_STEEL);

    // Ground-floor structural support columns.
    for y in 1..5 {
        designate(VoxelPos::new(1, y, 6), MAT_CHROME_STEEL);
        designate(VoxelPos::new(7, y, 1), MAT_CHROME_STEEL);
    }

    // Foreground power-relay / cargo voxel stack.
    designate(VoxelPos::new(8, 1, 4), MAT_CHROME_STEEL);
    designate(VoxelPos::new(8, 1, 5), MAT_NEON_CONCRETE);
    designate(VoxelPos::new(8, 2, 4), MAT_NEON_AMBER);

    // 4. Second-floor / roof slab (y = 5).
    for x in 0..7 {
        for z in 0..6 {
            let mat = if (x == 6 && (1..5).contains(&z)) || (z == 5 && (1..6).contains(&x)) {
                MAT_NEON_CYAN
            } else if x == 6 && z == 5 {
                MAT_CHROME_STEEL
            } else {
                MAT_NEON_CONCRETE
            };
            designate(VoxelPos::new(x, 5, z), mat);
        }
    }
    for z in 1..6 {
        designate(VoxelPos::new(7, 5, z), MAT_CATWALK_GRATE);
    }
    for x in 1..7 {
        designate(VoxelPos::new(x, 5, 6), MAT_CATWALK_GRATE);
    }
    designate(VoxelPos::new(7, 5, 0), MAT_CHROME_STEEL);
    designate(VoxelPos::new(0, 5, 6), MAT_CHROME_STEEL);
    designate(VoxelPos::new(7, 5, 6), MAT_CHROME_STEEL);
    designate(VoxelPos::new(7, 6, 6), MAT_NEON_AMBER);

    // 5. Upper-level rooftop parapet & glowing neon rooftop sign walls (y = 6..9).
    for z in 1..6 {
        for y in 6..9 {
            let mat = if y == 7 && (2..5).contains(&z) {
                MAT_NEON_MAGENTA
            } else if z == 5 && y == 8 {
                MAT_CHROME_STEEL
            } else {
                MAT_NEON_CONCRETE
            };
            designate(VoxelPos::new(0, y, z), mat);
        }
    }
    for x in 1..6 {
        for y in 6..9 {
            let mat = if y == 7 && (2..5).contains(&x) {
                MAT_NEON_CYAN
            } else if x == 5 && y == 8 {
                MAT_CHROME_STEEL
            } else {
                MAT_NEON_CONCRETE
            };
            designate(VoxelPos::new(x, y, 0), mat);
        }
    }

    // Upper rooftop canopy cornice (y = 8).
    for z in 0..4 {
        designate(VoxelPos::new(1, 8, z), MAT_CHROME_STEEL);
    }
    for x in 2..4 {
        designate(VoxelPos::new(x, 8, 1), MAT_CHROME_STEEL);
    }
    designate(VoxelPos::new(2, 8, 2), MAT_NEON_CYAN);
}

#[cfg(test)]
mod tests {
    use chromaturm_core::{ExpressionId, TypedStore};
    use chromaturm_shell::renderer::entities::build_dynamic_voxel_mesh;
    use chromaturm_shell::renderer::software::SoftwareRenderer;
    use chromaturm_shell::renderer::{CameraPreset, RenderFrameInput, RendererBackend};
    use lib_render_desc::WeatherVisualPhase;
    use slice_needs::entity_needs_key;

    use super::build_rooftop_demo_scene;

    #[test]
    fn four_slice_scene_and_cutaway_render_valid_pngs() {
        let full_scene = build_rooftop_demo_scene(16, CameraPreset::Tactical, false);
        assert!(full_scene.consumer.solid_voxel_count() > 200);
        assert!(!full_scene.dirty_chunks_remeshed.is_empty());
        assert_eq!(full_scene.consumer.renderable_count(), 4);
        assert_eq!(full_scene.consumer.recent_sparks().len(), 1);
        assert_eq!(full_scene.consumer.active_lights().len(), 1);
        assert_eq!(
            full_scene
                .consumer
                .renderable(full_scene.runner_vending)
                .unwrap()
                .expression,
            ExpressionId::Annoyed
        );

        let mut renderer = SoftwareRenderer::with_palette(320, 180, full_scene.palette.clone());
        renderer.set_cutaway_y(16);
        renderer.sync_dirty_chunks(
            full_scene.consumer.chunks(),
            &full_scene.dirty_chunks_remeshed,
        );
        let full_dynamic = build_dynamic_voxel_mesh(
            &full_scene.consumer,
            &full_scene.prefabs,
            &full_scene.palette,
            full_scene.interpolation_alpha,
            full_scene.consumer.cutaway_y(),
            full_scene.weather,
        );
        let full_stats = renderer.render_frame(&RenderFrameInput {
            camera: &full_scene.camera,
            lights: &full_scene.accent_lights,
            cutaway_y: 16,
            dynamic_mesh: Some(&full_dynamic),
            weather: full_scene.weather,
        });
        assert_eq!(
            full_stats.solid_voxels,
            full_scene.consumer.solid_voxel_count()
        );
        assert_eq!(full_stats.dynamic_entities, 4);
        assert_eq!(full_stats.spark_bursts, 1);
        assert!(full_stats.culled_faces > 0);
        assert!(full_stats.triangles_rasterized > 200);

        let full_png = renderer.framebuffer().unwrap().encode_png();
        assert_eq!(&full_png[0..8], &[137, 80, 78, 71, 13, 10, 26, 10]);

        let cut_scene = build_rooftop_demo_scene(4, CameraPreset::Closeup, false);
        renderer.set_cutaway_y(4);
        renderer.sync_dirty_chunks(
            cut_scene.consumer.chunks(),
            &cut_scene.dirty_chunks_remeshed,
        );
        let cut_dynamic = build_dynamic_voxel_mesh(
            &cut_scene.consumer,
            &cut_scene.prefabs,
            &cut_scene.palette,
            cut_scene.interpolation_alpha,
            cut_scene.consumer.cutaway_y(),
            cut_scene.weather,
        );
        let cut_stats = renderer.render_frame(&RenderFrameInput {
            camera: &cut_scene.camera,
            lights: &cut_scene.accent_lights,
            cutaway_y: 4,
            dynamic_mesh: Some(&cut_dynamic),
            weather: cut_scene.weather,
        });
        assert!(cut_stats.solid_voxels < full_stats.solid_voxels);
        assert_eq!(cut_stats.dynamic_entities, 3);
        assert_eq!(cut_stats.spark_bursts, 1);

        let cut_png = renderer.framebuffer().unwrap().encode_png();
        assert_eq!(&cut_png[0..8], &[137, 80, 78, 71, 13, 10, 26, 10]);
        assert_ne!(full_png, cut_png);
    }

    #[test]
    fn acid_rain_event_bus_drives_exposed_vs_sheltered_reactions_and_renders() {
        let scene = build_rooftop_demo_scene(16, CameraPreset::Tactical, true);
        assert_eq!(scene.sim.active_slice_ids().len(), 5);
        assert!(scene.sim.active_slice_ids().contains(&"slice-acid-rain"));

        let weather = scene.weather.expect("weather visual state published");
        assert_eq!(weather.phase, WeatherVisualPhase::AcidDownpour);
        assert!(weather.intensity >= 0.8);

        let exposed_needs = scene
            .sim
            .store()
            .get(entity_needs_key(scene.runner_rooftop))
            .unwrap()
            .expect("slice-needs owns rooftop runner profile");
        assert!(exposed_needs.mood < 100.0);
        assert_eq!(
            scene
                .consumer
                .renderable(scene.runner_rooftop)
                .unwrap()
                .expression,
            ExpressionId::Annoyed
        );

        let sheltered_needs = scene
            .sim
            .store()
            .get(entity_needs_key(scene.runner_vending))
            .unwrap()
            .expect("slice-needs owns sheltered runner profile");
        assert_eq!(sheltered_needs.mood, 100.0);
        assert_eq!(
            scene
                .consumer
                .renderable(scene.runner_vending)
                .unwrap()
                .expression,
            ExpressionId::Happy
        );

        assert!(!scene.consumer.recent_sparks().is_empty());
        let rooftop_kiosk_id = scene.rooftop_kiosk.expect("rooftop kiosk spawned");
        let kiosk_pos = scene
            .sim
            .entities()
            .get(rooftop_kiosk_id)
            .unwrap()
            .transform
            .position;
        assert_eq!(scene.consumer.recent_sparks()[0].position, kiosk_pos);

        let mut renderer = SoftwareRenderer::with_palette(320, 180, scene.palette.clone());
        renderer.set_cutaway_y(16);
        renderer.sync_dirty_chunks(scene.consumer.chunks(), &scene.dirty_chunks_remeshed);
        let dynamic = build_dynamic_voxel_mesh(
            &scene.consumer,
            &scene.prefabs,
            &scene.palette,
            scene.interpolation_alpha,
            16,
            scene.weather,
        );
        assert!(dynamic.rain_streak_count > 30);

        let stats = renderer.render_frame(&RenderFrameInput {
            camera: &scene.camera,
            lights: &scene.accent_lights,
            cutaway_y: 16,
            dynamic_mesh: Some(&dynamic),
            weather: scene.weather,
        });
        assert_eq!(stats.spark_bursts, 1);
        assert_eq!(stats.rain_streaks, dynamic.rain_streak_count);
        assert!(stats.triangles_rasterized > 300);

        let png = renderer.framebuffer().unwrap().encode_png();
        assert_eq!(&png[0..8], &[137, 80, 78, 71, 13, 10, 26, 10]);
    }

    #[test]
    fn stress_200_enclave_spawns_over_200_pawns_and_populates_perf_snapshot() {
        let scene = super::build_stress_200_enclave_scene(16, CameraPreset::Tactical, false);
        assert_eq!(scene.sim.active_slice_ids().len(), 5);
        assert!(
            scene.consumer.renderable_count() >= 210,
            "stress-200 enclave must render 200+ pawns plus props, got {}",
            scene.consumer.renderable_count()
        );
        assert!(scene.consumer.solid_voxel_count() > 1_000);

        let perf = scene.sim.perf_snapshot();
        assert!(perf.sample_count >= 20);
        assert!(perf.active_entities() >= 210);
        assert_eq!(perf.slices.len(), 5);
        assert!(perf.hottest_slice().is_some());
    }
}
