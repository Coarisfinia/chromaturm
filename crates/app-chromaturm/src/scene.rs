//! Cyberpunk Rooftop Demo Scene composed inside `app-chromaturm`.
//!
//! Wires `core-sim`, `core-shell`, `lib-render-desc`, and the workspace vertical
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
use lib_stat_contract::tags::{HEALTH, TEMPO};
use lib_stat_contract::{ApplyStatModifierCmd, SetStatCmd};
use lib_ui_contract::{OpenDocsPopoverCmd, SelectPawnCmd, UI_TREE_KEY, UiTree};
use slice_acid_rain::{
    AcidRainConfig, AcidRainSlice, ELEMENT_ACID_PUDDLE, ELEMENT_RAIN_COLLECTOR, WEATHER_STATE_KEY,
};
use slice_coffee::{ELEMENT_CANNED_COFFEE, build_coffee_slice};
use slice_faulty_vending::FaultyVendingSlice;
use slice_movement::{MovementSlice, SetMoveTarget};
use slice_nanomesh::{NANOMESH_ACTIVE, build_nanomesh_slice};
use slice_needs::NeedsSlice;
use slice_pawn_stats::PawnStatsSlice;
use slice_stat_baseline::build_baseline_stats_slice;
use slice_stat_mood::StatMoodSlice;
use slice_stat_thirst::StatThirstSlice;
use slice_ui_base::UiBaseSlice;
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
    pub ui_tree: Option<UiTree>,
}

/// Camera framing tailored for the 4-story 2.5D side-view cyberpunk tower diorama (`--tower-25d`).
///
/// Looks straight into the sliced front cross-section from `+Z` toward `-Z` with a gentle
/// ~10 deg downward tilt (`1B`) and continuous macro-to-micro zoom (`SideMacro` -> `SideRoom`).
pub fn camera_for_tower_25d_preset(preset: CameraPreset) -> Camera {
    match preset {
        CameraPreset::SideMacro | CameraPreset::Tactical => Camera {
            // 10.05 deg downward tilt: atan2(15.0 - 8.8, 37.0 - 2.0) = 10.05 deg
            position: Vec3f::new(11.0, 15.0, 37.0),
            target: Vec3f::new(11.0, 8.8, 2.0),
            up: Vec3f::Y,
            fov_y_degrees: 36.0,
            near: 0.3,
            far: 180.0,
        },
        CameraPreset::SideRoom | CameraPreset::Closeup => Camera {
            // Smooth continuous zoom along the same +Z -> -Z axis at ~10.0 deg downward tilt
            // right into the Floor 1 street-level ramen/vending lounge for micro Sims domesticity.
            // atan2(8.35 - 6.3, 14.1 - 2.5) = 10.02 deg
            position: Vec3f::new(10.5, 8.35, 14.1),
            target: Vec3f::new(10.5, 6.3, 2.5),
            up: Vec3f::Y,
            fov_y_degrees: 36.0,
            near: 0.2,
            far: 140.0,
        },
    }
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

/// Returns the camera framing for `preset` (tactical overview, interior close-up, or 2.5D side view).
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
        CameraPreset::SideMacro => Camera {
            position: Vec3f::new(5.0, 8.2, 26.0),
            target: Vec3f::new(5.0, 4.2, 4.0),
            up: Vec3f::Y,
            fov_y_degrees: 36.0,
            near: 0.25,
            far: 140.0,
        },
        CameraPreset::SideRoom => Camera {
            position: Vec3f::new(5.0, 4.4, 14.5),
            target: Vec3f::new(5.0, 2.4, 3.5),
            up: Vec3f::Y,
            fov_y_degrees: 36.0,
            near: 0.2,
            far: 100.0,
        },
    }
}

/// Builds the 4-story, 22-tile-wide 2.5D side-view cyberpunk tower diorama (`--tower-25d`),
/// driven by all 5 uniform vertical slices via the Central Event Bus:
/// - **Floor 0 (Basement Server Vault, y=0..=3):** Deep **8-tile** (`z=-2..=5`) server vault
///   crossing chunk `(0, 0, -1)` to prove non-locked back-depth, with glowing cyan racks & coolant strips.
/// - **Floor 1 (Street-Level Ramen & Vending Lounge, y=4..=8):** 6 tiles deep (`z=0..=5`) with
///   warm amber & magenta storefront framing, sparking synth-noodle vending machine (`slice-faulty-vending`),
///   and an annoyed runner (`!`) alongside a calm sheltered ramen-bar patron.
/// - **Floor 2 (Mid-Tower Capsule Flats, y=9..=13):** 6 tiles deep (`z=0..=5`), split into 2 cozy
///   glowing neon apartments with neon beds, rear window openings onto the rainy megacity skyline,
///   and calm/happy cyan-visor runners.
/// - **Floor 3 (Rooftop Terrace, y=14..=17):** Exposed to live Acid Rain (`slice-acid-rain`), with
///   glowing acid-green rain collector, outdoor sparking electronic unit, acid puddles, and an
///   exposed annoyed rooftop runner (`!`) contrasting with dry sheltered tenants on Floors 0–2.
/// - **Front Facade Auto-Culling:** A real front facade is built at `z=6` and automatically hidden
///   via `front_cutaway_z = Some(5)`, exposing clean watertight `+Z` cross-section caps.
pub fn build_tower_25d_scene(
    initial_cutaway_y: i32,
    camera_preset: CameraPreset,
    acid_rain: bool,
) -> RooftopDemoScene {
    let mut sim = Simulation::new(SimulationConfig {
        tick_hz: 20,
        max_ticks_per_frame: 5,
    });
    let mut consumer = RenderDeltaConsumer::new(initial_cutaway_y);
    // Auto-cull the camera-facing front facade built at z = 6 (keep z <= 5).
    consumer.set_front_cutaway_z(Some(5));
    let palette = build_material_palette();
    let prefabs = build_prefab_registry();

    // Mount all 8 uniform vertical slices.
    sim.mount_slice(Box::new(VoxelBuildSlice::new(2048)))
        .expect("mount slice-voxel-build");
    sim.mount_slice(Box::new(MovementSlice::new(0.32)))
        .expect("mount slice-movement");
    sim.mount_slice(Box::new(NeedsSlice::default()))
        .expect("mount slice-needs");
    sim.mount_slice(Box::new(FaultyVendingSlice::new(0x2077_25D0, 100)))
        .expect("mount slice-faulty-vending");

    let rain_cfg = if acid_rain {
        AcidRainConfig {
            seed: 0xAC1D_25D0,
            clear_ticks: 2,
            drizzle_ticks: 2,
            downpour_ticks: 40,
            phase_jitter_ticks: 0,
            exposed_mood_penalty: 4.0,
            spark_interval_ticks: 1,
        }
    } else {
        AcidRainConfig {
            seed: 0xAC1D_25D0,
            clear_ticks: 120,
            drizzle_ticks: 10,
            downpour_ticks: 10,
            phase_jitter_ticks: 0,
            exposed_mood_penalty: 4.0,
            spark_interval_ticks: 2,
        }
    };
    sim.mount_slice(Box::new(AcidRainSlice::new(rain_cfg)))
        .expect("mount slice-acid-rain");
    sim.mount_slice(Box::new(PawnStatsSlice::new()))
        .expect("mount slice-pawn-stats");
    sim.mount_slice(Box::new(build_baseline_stats_slice()))
        .expect("mount slice-stat-baseline");
    sim.mount_slice(Box::new(StatMoodSlice::new()))
        .expect("mount slice-stat-mood");
    sim.mount_slice(Box::new(StatThirstSlice::default()))
        .expect("mount slice-stat-thirst");
    sim.mount_slice(Box::new(build_nanomesh_slice()))
        .expect("mount slice-nanomesh");
    sim.mount_slice(Box::new(build_coffee_slice()))
        .expect("mount slice-coffee");
    sim.mount_slice(Box::new(UiBaseSlice::new()))
        .expect("mount slice-ui-base");

    dispatch_tower_25d_voxels(&mut sim);

    // 0: Floor 1 Street-Level sparking synth-noodle vending machine (sheltered, triggered via DispenseItem).
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "slice_faulty_vending:synth_noodle_vender".into(),
        transform: Transform::from_xyz(13.5, 5.0, 2.2),
        mesh: None,
    }));
    // 1: Floor 1 annoyed runner standing right beside the faulty vending machine.
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "slice_movement:runner_pawn".into(),
        transform: Transform::from_xyz(10.6, 5.0, 3.2),
        mesh: None,
    }));
    // 2: Floor 3 exposed rooftop runner (becomes Annoyed during AcidDownpour — framed against dark skyline).
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "slice_movement:runner_pawn".into(),
        transform: Transform::from_xyz(8.2, 15.0, 3.0),
        mesh: None,
    }));
    // 3: Floor 2 Left Apartment neon bed.
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "slice_needs:neon_bed".into(),
        transform: Transform::from_xyz(4.0, 10.0, 2.2),
        mesh: None,
    }));
    // 4: Floor 3 Rooftop outdoor electronic unit (sparks during AcidDownpour via slice-acid-rain).
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "slice_faulty_vending:synth_noodle_vender".into(),
        transform: Transform::from_xyz(16.8, 15.0, 2.2),
        mesh: None,
    }));
    // 5: Floor 2 Right Apartment neon bed.
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "slice_needs:neon_bed".into(),
        transform: Transform::from_xyz(17.5, 10.0, 2.2),
        mesh: None,
    }));
    // 6: Floor 0 Basement sheltered server-vault runner (calm cyan visor).
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "slice_movement:runner_pawn".into(),
        transform: Transform::from_xyz(9.2, 1.0, 2.6),
        mesh: None,
    }));
    // 7: Floor 1 Street-Level sheltered ramen-bar patron (calm cyan visor).
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "slice_movement:runner_pawn".into(),
        transform: Transform::from_xyz(5.8, 5.0, 3.5),
        mesh: None,
    }));
    // 8: Floor 2 Left Apartment sheltered tenant (calm cyan visor).
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "slice_movement:runner_pawn".into(),
        transform: Transform::from_xyz(7.2, 10.0, 3.1),
        mesh: None,
    }));
    // 9: Floor 2 Right Apartment sheltered tenant (calm cyan visor).
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "slice_movement:runner_pawn".into(),
        transform: Transform::from_xyz(14.6, 10.0, 3.1),
        mesh: None,
    }));
    // 10: Floor 3 Rooftop glowing acid-green rain collector.
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: ELEMENT_RAIN_COLLECTOR.into(),
        transform: Transform::from_xyz(5.5, 15.0, 2.2),
        mesh: None,
    }));

    if acid_rain {
        // Acid puddles on the exposed rooftop terrace.
        sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
            element_id: ELEMENT_ACID_PUDDLE.into(),
            transform: Transform::from_xyz(8.5, 15.0, 3.4),
            mesh: None,
        }));
        sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
            element_id: ELEMENT_ACID_PUDDLE.into(),
            transform: Transform::from_xyz(14.0, 15.0, 3.6),
            mesh: None,
        }));
    }

    // Tick 0: spawn all entities & place the 4-story tower voxels.
    let d0 = sim.sim_tick();
    consumer.consume(d0);

    let ids = sim.entity_ids();
    let vender = ids[0];
    let runner_vending = ids[1];
    let runner_rooftop = ids[2];
    let neon_bed = ids[3];
    let rooftop_kiosk = Some(ids[4]);
    let runner_basement = ids[6];
    let runner_ramen = ids[7];
    let runner_flat_left = ids[8];
    let runner_flat_right = ids[9];

    // Walk runners gently along their respective floors via MovementSlice.
    sim.dispatch_contract_command(&SetMoveTarget {
        entity: runner_vending,
        target: Vec3::new(11.6, 5.0, 3.2),
    });
    sim.dispatch_contract_command(&SetMoveTarget {
        entity: runner_rooftop,
        target: Vec3::new(8.6, 15.0, 3.0),
    });
    sim.dispatch_contract_command(&SetMoveTarget {
        entity: runner_basement,
        target: Vec3::new(11.0, 1.0, 2.6),
    });
    sim.dispatch_contract_command(&SetMoveTarget {
        entity: runner_ramen,
        target: Vec3::new(6.8, 5.0, 3.5),
    });
    sim.dispatch_contract_command(&SetMoveTarget {
        entity: runner_flat_left,
        target: Vec3::new(8.0, 10.0, 3.1),
    });
    sim.dispatch_contract_command(&SetMoveTarget {
        entity: runner_flat_right,
        target: Vec3::new(14.0, 10.0, 3.1),
    });

    // Ticks 1..=4: complete tower build, enter AcidDownpour (tick 4+), and settle movement.
    for _ in 1..=4 {
        let delta = sim.sim_tick();
        consumer.consume(delta);
    }

    // Tick 5: activate Dermal Nanomesh (+5 Stability / -3 Bandwidth + health regen),
    // Canned Synth-Coffee (+4 Tempo / -3 Stability / +12 Mood / +60 Caffeinated), and a 30+
    // Synaptic Overclock ceiling-raiser on `runner_ramen`, then focus that runner and open
    // the live Tempo `(?)` docs popover.
    sim.dispatch_contract_command(&SetStatCmd::new(runner_ramen, NANOMESH_ACTIVE, 1.0));
    sim.dispatch_contract_command(&SetStatCmd::new(runner_ramen, HEALTH, 82.0));
    sim.dispatch_contract_command(
        &ApplyStatModifierCmd::new(
            runner_ramen,
            TEMPO,
            "synaptic_overclock",
            13.0,
            None,
            "slice-stat-baseline",
        )
        .with_max_delta(6.0),
    );
    sim.enqueue_command(CoreCommand::DispenseItem(DispenseItemCmd {
        dispenser: vender,
        recipient: runner_ramen,
        item_element_id: ELEMENT_CANNED_COFFEE.into(),
    }));
    sim.dispatch_contract_command(&SelectPawnCmd {
        pawn: Some(runner_ramen),
    });
    sim.dispatch_contract_command(&OpenDocsPopoverCmd::new(format!(
        "stat:{}",
        TEMPO.canonical_name()
    )));
    let d5 = sim.sim_tick();
    consumer.consume(d5);

    // Tick 6: `slice-nanomesh` observes `NANOMESH_ACTIVE == 1.0` and applies +5 Stability /
    // -3 Bandwidth + Health regen; `slice-pawn-stats` projects updated UI panel + popovers.
    let d6 = sim.sim_tick();
    consumer.consume(d6);

    // Tick 7 (final tick): trigger Floor 1 synth-noodle vending malfunction via Event Bus
    // (DispenseItem -> FaultyVending -> Needs -> Annoyed expression + SparkEffectEvent)
    // alongside live AcidDownpour sparks on Floor 3 and live `UiTree` in `UI_TREE_KEY`!
    sim.enqueue_command(CoreCommand::DispenseItem(DispenseItemCmd {
        dispenser: vender,
        recipient: runner_vending,
        item_element_id: "slice_faulty_vending:synth_noodles".into(),
    }));
    let d7 = sim.sim_tick();
    consumer.consume(d7);

    let ui_tree = sim.store().get(UI_TREE_KEY).ok().flatten();

    let dirty_chunks_remeshed = consumer.drain_remesh_queue();
    let camera = camera_for_tower_25d_preset(camera_preset);
    let weather = if acid_rain {
        sim.store()
            .get(WEATHER_STATE_KEY)
            .ok()
            .flatten()
            .map(WeatherVisualState::from)
    } else {
        None
    };

    // Curated per-floor cyberpunk lighting so each story reads with distinct mood & depth.
    let mut accent_lights = vec![
        // Floor 0 Basement: deep cool cyan server-vault glow.
        PointLight {
            position: Vec3f::new(6.0, 2.6, 1.5),
            color: Vec3f::new(0.05, 0.90, 1.0),
            intensity: 1.55,
            radius: 10.0,
        },
        PointLight {
            position: Vec3f::new(16.0, 2.6, 1.5),
            color: Vec3f::new(0.05, 0.90, 1.0),
            intensity: 1.55,
            radius: 10.0,
        },
        // Floor 1 Street Level: warm amber ramen bar + vibrant magenta vending lounge.
        PointLight {
            position: Vec3f::new(6.0, 7.2, 3.2),
            color: Vec3f::new(1.0, 0.56, 0.12),
            intensity: 1.75,
            radius: 10.5,
        },
        PointLight {
            position: Vec3f::new(14.5, 7.2, 3.2),
            color: Vec3f::new(1.0, 0.16, 0.66),
            intensity: 1.65,
            radius: 10.5,
        },
        // Floor 2 Capsule Flats: cozy magenta/cyan apartment glow.
        PointLight {
            position: Vec3f::new(6.0, 12.2, 3.0),
            color: Vec3f::new(1.0, 0.18, 0.70),
            intensity: 1.45,
            radius: 9.5,
        },
        PointLight {
            position: Vec3f::new(16.0, 12.2, 3.0),
            color: Vec3f::new(0.08, 0.88, 1.0),
            intensity: 1.45,
            radius: 9.5,
        },
        // Floor 3 Rooftop: neon skyline sign + acid storm glow.
        PointLight {
            position: Vec3f::new(11.0, 16.8, 3.0),
            color: if acid_rain {
                Vec3f::new(0.16, 0.98, 0.44)
            } else {
                Vec3f::new(0.08, 0.90, 1.0)
            },
            intensity: 1.55,
            radius: 12.0,
        },
    ];
    for &delta_light in consumer.active_lights() {
        let mut light = PointLight::from(delta_light);
        light.position = light.position.add(Vec3f::new(0.0, 1.25, 0.85));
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
        rooftop_kiosk,
        weather,
        camera,
        camera_preset,
        interpolation_alpha: 0.5,
        accent_lights,
        ui_tree,
    }
}

/// Dispatches `DesignateBuild` contracts for the 22-wide, 4-story cyberpunk tower (`x = 0..=21`).
///
/// - Floor 0 (Basement Server Vault): `y = 0..=3`, **8 tiles deep** (`z = -2..=5`).
/// - Floor 1 (Street-Level Ramen & Vending Lounge): `y = 4..=8`, 6 tiles deep (`z = 0..=5`).
/// - Floor 2 (Mid-Tower Capsule Flats): `y = 9..=13`, 6 tiles deep (`z = 0..=5`) with rear windows.
/// - Floor 3 (Rooftop Terrace): `y = 14..=17`, 6 tiles deep (`z = 0..=5`), open to Acid Rain.
/// - Front facade wall built at `z = 6` (`y = 0..=14`), auto-culled by `front_cutaway_z = Some(5)`.
fn dispatch_tower_25d_voxels(sim: &mut Simulation) {
    let mut designate = |pos: VoxelPos, material| {
        sim.dispatch_contract_command(&DesignateBuild { pos, material });
    };

    // -------------------------------------------------------------------------
    // Floor 0: Basement / Sub-Level Server Vault (y = 0..=3, 8 tiles deep z = -2..=5)
    // -------------------------------------------------------------------------
    for x in 0..=21 {
        for z in -2..=5 {
            let mat = if (z == 4 || z == -1) && (2..=19).contains(&x) {
                MAT_NEON_CYAN
            } else if z == 5 || x == 0 || x == 21 {
                MAT_CHROME_STEEL
            } else if (z == 1 || z == 2) && (3..=18).contains(&x) {
                MAT_CATWALK_GRATE
            } else {
                MAT_NEON_CONCRETE
            };
            designate(VoxelPos::new(x, 0, z), mat);
        }
    }
    // Deep basement back wall (z = -2) & side walls (x = 0, x = 21) for y = 1..=3.
    for y in 1..=3 {
        for x in 0..=21 {
            let mat = if x == 0 || x == 21 || x == 7 || x == 14 {
                MAT_CHROME_STEEL
            } else if y == 3 && (2..=5).contains(&x) || y == 3 && (16..=19).contains(&x) {
                MAT_NEON_CYAN
            } else {
                MAT_NEON_CONCRETE
            };
            designate(VoxelPos::new(x, y, -2), mat);
        }
        for z in -1..=5 {
            let mat = if z == 5 {
                MAT_CHROME_STEEL
            } else {
                MAT_NEON_CONCRETE
            };
            designate(VoxelPos::new(0, y, z), mat);
            designate(VoxelPos::new(21, y, z), mat);
        }
    }
    // Glowing cyan server racks recessed into the deep back half (z = -1..=0).
    for rack_x in [3, 6, 9, 12, 15, 18] {
        for y in 1..=3 {
            designate(VoxelPos::new(rack_x, y, -1), MAT_CHROME_STEEL);
            let core_mat = if y == 2 {
                MAT_NEON_CYAN
            } else {
                MAT_CHROME_STEEL
            };
            designate(VoxelPos::new(rack_x, y, 0), core_mat);
        }
    }
    // Basement ceiling slab over the deeper rear vault extension (z = -2..=-1, y = 4).
    for x in 0..=21 {
        for z in -2..=-1 {
            designate(VoxelPos::new(x, 4, z), MAT_NEON_CONCRETE);
        }
    }

    // -------------------------------------------------------------------------
    // Floor 1: Street-Level Ramen & Vending Lounge (y = 4..=8, 6 tiles deep z = 0..=5)
    // -------------------------------------------------------------------------
    for x in 0..=21 {
        for z in 0..=5 {
            let mat = if z == 5 {
                MAT_CHROME_STEEL
            } else if z == 4 && (2..=9).contains(&x) {
                MAT_NEON_AMBER
            } else if z == 4 && (11..=19).contains(&x) {
                MAT_NEON_MAGENTA
            } else if (x == 10 || x == 11) && (1..=3).contains(&z) {
                MAT_CATWALK_GRATE
            } else {
                MAT_NEON_CONCRETE
            };
            designate(VoxelPos::new(x, 4, z), mat);
        }
    }
    // Exterior cantilevered street-side catwalk balconies (x = -2..=-1 and x = 22..=23) at y = 4.
    for z in 1..=4 {
        designate(VoxelPos::new(-1, 4, z), MAT_CATWALK_GRATE);
        designate(VoxelPos::new(-2, 4, z), MAT_CHROME_STEEL);
        designate(VoxelPos::new(22, 4, z), MAT_CATWALK_GRATE);
        designate(VoxelPos::new(23, 4, z), MAT_CHROME_STEEL);
    }
    // Floor 1 back wall (z = 0) & side walls (x = 0, x = 21) for y = 5..=8.
    for y in 5..=8 {
        for x in 0..=21 {
            let mat = if x == 0 || x == 21 || x == 10 {
                MAT_CHROME_STEEL
            } else if y == 7 && (2..=9).contains(&x) {
                MAT_NEON_AMBER
            } else if y == 7 && (12..=19).contains(&x) {
                MAT_NEON_MAGENTA
            } else if y == 8 && (2..=19).contains(&x) && x % 4 == 0 {
                MAT_CHROME_STEEL
            } else {
                MAT_NEON_CONCRETE
            };
            designate(VoxelPos::new(x, y, 0), mat);
        }
        for z in 1..=5 {
            let mat = if z == 5 {
                MAT_CHROME_STEEL
            } else if y == 7 && (z == 2 || z == 3) {
                MAT_NEON_AMBER
            } else {
                MAT_NEON_CONCRETE
            };
            designate(VoxelPos::new(0, y, z), mat);
            let right_mat = if z == 5 {
                MAT_CHROME_STEEL
            } else if y == 7 && (z == 2 || z == 3) {
                MAT_NEON_MAGENTA
            } else {
                MAT_NEON_CONCRETE
            };
            designate(VoxelPos::new(21, y, z), right_mat);
        }
    }
    // Simple blocky ramen bar counter (left side of Floor 1) + warm amber bar accent.
    for x in 3..=8 {
        designate(VoxelPos::new(x, 5, 2), MAT_CHROME_STEEL);
        designate(VoxelPos::new(x, 5, 1), MAT_NEON_AMBER);
    }
    // Sleek steel menu canopy above ramen bar with single warm amber accent.
    for x in 3..=8 {
        let mat = if x == 3 || x == 8 {
            MAT_NEON_AMBER
        } else {
            MAT_CHROME_STEEL
        };
        designate(VoxelPos::new(x, 8, 2), mat);
    }
    // Right-side lounge crate/table near vending machine.
    designate(VoxelPos::new(17, 5, 2), MAT_CHROME_STEEL);
    designate(VoxelPos::new(18, 5, 2), MAT_NEON_CONCRETE);
    designate(VoxelPos::new(18, 6, 2), MAT_NEON_MAGENTA);

    // -------------------------------------------------------------------------
    // Floor 2: Mid-Tower Capsule Flats (y = 9..=13, 6 tiles deep z = 0..=5)
    // -------------------------------------------------------------------------
    for x in 0..=21 {
        for z in 0..=5 {
            let mat = if z == 5 {
                MAT_CHROME_STEEL
            } else if z == 4 && (2..=9).contains(&x) {
                MAT_NEON_MAGENTA
            } else if z == 4 && (12..=19).contains(&x) {
                MAT_NEON_CYAN
            } else {
                MAT_NEON_CONCRETE
            };
            designate(VoxelPos::new(x, 9, z), mat);
        }
    }
    // Exterior side balcony on Floor 2 right side (catches acid rain outside the flat).
    for z in 1..=4 {
        designate(VoxelPos::new(22, 9, z), MAT_CATWALK_GRATE);
        designate(VoxelPos::new(23, 9, z), MAT_CHROME_STEEL);
    }
    designate(VoxelPos::new(23, 10, 1), MAT_CHROME_STEEL);
    designate(VoxelPos::new(23, 10, 4), MAT_CHROME_STEEL);

    // Floor 2 back wall (z = 0) with TWO rear window openings looking onto the rainy skyline!
    for y in 10..=13 {
        for x in 0..=21 {
            let in_left_window = (3..=8).contains(&x) && (11..=12).contains(&y);
            let in_right_window = (13..=18).contains(&x) && (11..=12).contains(&y);
            if in_left_window || in_right_window {
                continue;
            }
            let mat = if x == 0 || x == 21 || x == 11 {
                MAT_CHROME_STEEL
            } else if y == 10 && (3..=8).contains(&x) {
                MAT_NEON_MAGENTA
            } else if y == 10 && (13..=18).contains(&x) {
                MAT_NEON_CYAN
            } else if y == 13 && ((3..=8).contains(&x) || (13..=18).contains(&x)) {
                MAT_CHROME_STEEL
            } else {
                MAT_NEON_CONCRETE
            };
            designate(VoxelPos::new(x, y, 0), mat);
        }
        // Side walls (x = 0, x = 21) and central apartment divider wall (x = 11).
        for z in 1..=5 {
            let cap = if z == 5 {
                MAT_CHROME_STEEL
            } else {
                MAT_NEON_CONCRETE
            };
            designate(VoxelPos::new(0, y, z), cap);
            designate(VoxelPos::new(11, y, z), cap);
            designate(VoxelPos::new(21, y, z), cap);
        }
    }
    // Simple blocky apartment desk/shelf units in Left & Right flats.
    designate(VoxelPos::new(9, 10, 1), MAT_CHROME_STEEL);
    designate(VoxelPos::new(9, 11, 1), MAT_NEON_CYAN);
    designate(VoxelPos::new(13, 10, 1), MAT_CHROME_STEEL);
    designate(VoxelPos::new(13, 11, 1), MAT_NEON_AMBER);

    // -------------------------------------------------------------------------
    // Floor 3: Rooftop Terrace (y = 14..=17, 6 tiles deep z = 0..=5, EXPOSED)
    // -------------------------------------------------------------------------
    for x in 0..=21 {
        for z in 0..=5 {
            let mat = if z == 5 || x == 0 || x == 21 {
                MAT_CHROME_STEEL
            } else if z == 4 && (2..=19).contains(&x) {
                MAT_NEON_CYAN
            } else if (8..=13).contains(&x) && (1..=3).contains(&z) {
                MAT_CATWALK_GRATE
            } else {
                MAT_NEON_CONCRETE
            };
            designate(VoxelPos::new(x, 14, z), mat);
        }
    }
    // Low rooftop parapet along back and sides (y = 15) + corner amber beacons.
    for x in 0..=21 {
        let mat = if x == 0 || x == 21 {
            MAT_CHROME_STEEL
        } else {
            MAT_NEON_CONCRETE
        };
        designate(VoxelPos::new(x, 15, 0), mat);
    }
    for z in 1..=5 {
        designate(VoxelPos::new(0, 15, z), MAT_CHROME_STEEL);
        designate(VoxelPos::new(21, 15, z), MAT_CHROME_STEEL);
    }
    designate(VoxelPos::new(0, 16, 0), MAT_NEON_AMBER);
    designate(VoxelPos::new(21, 16, 0), MAT_NEON_AMBER);

    // Glowing cyberpunk rooftop billboard frame at z = 0 (x = 11..=15, y = 16..=17),
    // leaving open dark rainy skyline behind the exposed rooftop runner at x = 8.6.
    designate(VoxelPos::new(11, 16, 0), MAT_CHROME_STEEL);
    designate(VoxelPos::new(15, 16, 0), MAT_CHROME_STEEL);
    for x in 12..=14 {
        designate(VoxelPos::new(x, 16, 0), MAT_NEON_MAGENTA);
        designate(VoxelPos::new(x, 17, 0), MAT_NEON_CYAN);
    }
    designate(VoxelPos::new(11, 17, 0), MAT_CHROME_STEEL);
    designate(VoxelPos::new(15, 17, 0), MAT_CHROME_STEEL);

    // -------------------------------------------------------------------------
    // Real Front Facade Wall (z = 6, y = 0..=14) — auto-culled by front_cutaway_z = Some(5)!
    // -------------------------------------------------------------------------
    for y in 0..=14 {
        for x in 0..=21 {
            let mat = if y == 0 || y == 4 || y == 9 || y == 14 || x == 0 || x == 21 {
                MAT_CHROME_STEEL
            } else {
                MAT_NEON_CONCRETE
            };
            designate(VoxelPos::new(x, y, 6), mat);
        }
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
        ui_tree: None,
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
            front_cutaway_z: None,
            dynamic_mesh: Some(&full_dynamic),
            weather: full_scene.weather,
            ui_tree: None,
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
            front_cutaway_z: None,
            dynamic_mesh: Some(&cut_dynamic),
            weather: cut_scene.weather,
            ui_tree: None,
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
            front_cutaway_z: None,
            dynamic_mesh: Some(&dynamic),
            weather: scene.weather,
            ui_tree: None,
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

    #[test]
    fn tower_25d_four_story_diorama_culls_front_facade_and_runs_all_twelve_slices() {
        let scene = super::build_tower_25d_scene(24, CameraPreset::SideMacro, true);
        assert_eq!(scene.sim.active_slice_ids().len(), 12);
        assert_eq!(scene.consumer.front_cutaway_z(), Some(5));

        let ui_tree = scene
            .ui_tree
            .as_ref()
            .expect("slice-ui-base must publish UiTree");
        assert_eq!(ui_tree.panels.len(), 1);
        assert_eq!(ui_tree.panels[0].panel_id, "pawn-stats");
        assert_eq!(ui_tree.panels[0].owner_slice, "slice-pawn-stats");
        let popover = ui_tree
            .active_popover
            .as_ref()
            .expect("Tempo (?) live docs popover must be open");
        assert_eq!(popover.title, "Tempo");
        assert!(popover.ceiling_line.contains("30+"));

        // Verify the 8-tile-deep basement extends into negative Z (-2) while front facade exists at z=6.
        let (min_b, max_b) = scene
            .consumer
            .chunks()
            .voxel_bounds()
            .expect("voxel bounds");
        assert_eq!(
            min_b.z, -2,
            "basement vault must extend to z=-2 (8 tiles deep)"
        );
        assert_eq!(max_b.z, 6, "front facade must exist in world at z=6");
        assert!(max_b.x >= 21, "tower must span >= 22 tiles wide");
        assert!(max_b.y >= 17, "tower must span 4 stories plus rooftop sign");

        // Verify gentle ~10 deg downward tilt on both SideMacro and SideRoom cameras.
        for preset in [CameraPreset::SideMacro, CameraPreset::SideRoom] {
            let cam = super::camera_for_tower_25d_preset(preset);
            let dy = cam.position.y - cam.target.y;
            let dz = cam.position.z - cam.target.z;
            let tilt_deg = (dy / dz).atan().to_degrees();
            assert!(
                (8.0..=12.0).contains(&tilt_deg),
                "{preset:?} camera downward tilt must be within 8..=12 deg, got {tilt_deg:.2} deg"
            );
        }

        // Verify exposed rooftop runner & faulty-vending runner are Annoyed while sheltered tenants stay Happy.
        assert_eq!(
            scene
                .consumer
                .renderable(scene.runner_rooftop)
                .unwrap()
                .expression,
            ExpressionId::Annoyed
        );
        assert_eq!(
            scene
                .consumer
                .renderable(scene.runner_vending)
                .unwrap()
                .expression,
            ExpressionId::Annoyed
        );
        assert!(
            scene.consumer.recent_sparks().len() >= 2,
            "both Floor 1 vending machine and Floor 3 outdoor electronic unit should spark"
        );

        let mut renderer = SoftwareRenderer::with_palette(320, 180, scene.palette.clone());
        renderer.set_cutaway_y(scene.consumer.cutaway_y());
        renderer.set_front_cutaway_z(scene.consumer.front_cutaway_z());
        renderer.sync_dirty_chunks(scene.consumer.chunks(), &scene.dirty_chunks_remeshed);
        let dynamic = build_dynamic_voxel_mesh(
            &scene.consumer,
            &scene.prefabs,
            &scene.palette,
            scene.interpolation_alpha,
            scene.consumer.cutaway_y(),
            scene.weather,
        );
        assert!(dynamic.rain_streak_count > 20);

        let stats = renderer.render_frame(&RenderFrameInput {
            camera: &scene.camera,
            lights: &scene.accent_lights,
            cutaway_y: scene.consumer.cutaway_y(),
            front_cutaway_z: scene.consumer.front_cutaway_z(),
            dynamic_mesh: Some(&dynamic),
            weather: scene.weather,
            ui_tree: scene.ui_tree.as_ref(),
        });
        assert!(
            stats.solid_voxels < scene.consumer.solid_voxel_count(),
            "front_cutaway_z=Some(5) must cull the z=6 front facade voxels"
        );
        assert!(stats.triangles_rasterized > 400);

        let png = renderer.framebuffer().unwrap().encode_png();
        assert_eq!(&png[0..8], &[137, 80, 78, 71, 13, 10, 26, 10]);
    }
}
