use std::ops::Add;

use chromaturm_core::{
    CoreCommand, DispenseItemCmd, Simulation, SimulationConfig, SpawnEntityCmd, Transform,
    TypedStore, Vec3, VoxelPos,
};
use chromaturm_shell::render_consumer::RenderDeltaConsumer;
use chromaturm_shell::renderer::math::Vec3f;
use chromaturm_shell::renderer::{Camera, CameraPreset, PointLight};
use lib_render_desc::WeatherVisualState;
use lib_stat_contract::anatomy::tags as anatomy_tags;
use lib_stat_contract::tags::{HEALTH, TEMPO};
use lib_stat_contract::{ApplyStatModifierCmd, SetRigAttachmentCmd, SetStatCmd};
use lib_ui_contract::{SelectPawnCmd, ToggleExpandCmd, UI_TREE_KEY};
use lib_worldgen_contract::{GenerateRegionCmd, RevealFogCmd, WorldSeed};
use slice_acid_rain::{
    AcidRainConfig, AcidRainSlice, ELEMENT_ACID_PUDDLE, ELEMENT_RAIN_COLLECTOR, WEATHER_STATE_KEY,
};
use slice_anatomy::AnatomySlice;
use slice_biomes_cyberpunk::build_cyberpunk_biomes_slice;
use slice_coffee::{ELEMENT_CANNED_COFFEE, build_coffee_slice};
use slice_disassembly::{ASSEMBLY_XP, DisassemblySlice, WRIST_TORCH_HP};
use slice_faulty_vending::FaultyVendingSlice;
use slice_inventory::InventorySlice;
use slice_jobs::JobsSlice;
use slice_movement::{MovementSlice, SetMoveTarget};
use slice_nanomesh::{NANOMESH_ACTIVE, build_nanomesh_slice, nanomesh_forearm_blade_attachment};
use slice_needs::NeedsSlice;
use slice_pawn_stats::PawnStatsSlice;
use slice_stat_baseline::build_baseline_stats_slice;
use slice_stat_mood::StatMoodSlice;
use slice_stat_thirst::StatThirstSlice;
use slice_transport::{
    ELEMENT_FREIGHT_LIFT_CAGE, ELEMENT_MAG_RAIL_SPINE, ELEMENT_PNEUMATIC_TUBE,
    RegisterTransportShaftCmd, TransportShaftKind, TransportSlice,
};
use slice_ui_base::UiBaseSlice;
use slice_voxel_build::VoxelBuildSlice;
use slice_worldgen::WorldgenSlice;

use super::RooftopDemoScene;
use super::tower_25d_voxels::{
    dispatch_tower_25d_voxels, enqueue_tower_showcase_jobs, equip_tower_showcase_gear,
};
use crate::catalog::{build_material_palette, build_prefab_registry};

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
    sim.mount_slice(Box::new(AnatomySlice::new()))
        .expect("mount slice-anatomy");
    sim.mount_slice(Box::new(InventorySlice::new()))
        .expect("mount slice-inventory");
    sim.mount_slice(Box::new(TransportSlice::new()))
        .expect("mount slice-transport");
    sim.mount_slice(Box::new(UiBaseSlice::new()))
        .expect("mount slice-ui-base");
    sim.mount_slice(Box::new(WorldgenSlice::new(WorldSeed(0x2077_7000))))
        .expect("mount slice-worldgen");
    sim.mount_slice(Box::new(build_cyberpunk_biomes_slice()))
        .expect("mount slice-biomes-cyberpunk");
    sim.mount_slice(Box::new(JobsSlice::new()))
        .expect("mount slice-jobs");
    sim.mount_slice(Box::new(DisassemblySlice::new()))
        .expect("mount slice-disassembly");

    dispatch_tower_25d_voxels(&mut sim);

    // Register the three visible background `-Z` Transport Layer shafts spanning Floors 0..=3.
    for (shaft_id, kind, x) in [
        (1, TransportShaftKind::MagRail, 6),
        (2, TransportShaftKind::PneumaticTube, 10),
        (3, TransportShaftKind::FreightLift, 16),
    ] {
        sim.dispatch_contract_command(&RegisterTransportShaftCmd {
            shaft_id,
            kind,
            x,
            z: -1,
            min_y: 1,
            max_y: 15,
            powered: true,
        });
    }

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
    // 11..=13: Visible background `-Z` Transport Layer shafts permanently visible through the
    // transparent back-wall windows & shaft doors (Mag-Rail, Pneumatic Tube, Freight Lift).
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: ELEMENT_MAG_RAIL_SPINE.into(),
        transform: Transform::from_xyz(6.5, 1.0, -0.65),
        mesh: None,
    }));
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: ELEMENT_PNEUMATIC_TUBE.into(),
        transform: Transform::from_xyz(10.5, 1.0, -0.65),
        mesh: None,
    }));
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: ELEMENT_FREIGHT_LIFT_CAGE.into(),
        transform: Transform::from_xyz(16.5, 1.0, -0.65),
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

    // Tick 0: spawn all entities, place the 4-story tower voxels, and let
    // `slice-biomes-cyberpunk` register all 9 biomes & 5 modular prefabs with `slice-worldgen`.
    let d0 = sim.sim_tick();
    consumer.consume(d0);

    // Request a deterministic procedural Undercity sub-stratum cross-section directly beneath
    // Floor 0 (`y = -5..=-1`, `z = 0..=5`) and reveal its 2.5D fog-of-war pocket.
    sim.dispatch_contract_command(&GenerateRegionCmd::new(
        VoxelPos::new(0, -5, 0),
        VoxelPos::new(21, -1, 5),
    ));
    sim.dispatch_contract_command(&RevealFogCmd::new(VoxelPos::new(10, -3, 2), 10));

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
    enqueue_tower_showcase_jobs(&mut sim, vender);

    // Ticks 1..=4: complete tower build, enter AcidDownpour (tick 4+), and settle movement.
    for _ in 1..=4 {
        let delta = sim.sim_tick();
        consumer.consume(delta);
    }

    // Tick 5: keep Dermal Nanomesh at full 30/30 HP (+5 Stability / -3 Bandwidth + health regen),
    // dispense Canned Synth-Coffee (+4 Tempo / -3 Stability / +12 Mood / +60 Caffeinated),
    // apply a 30+ Synaptic Overclock ceiling-raiser, and showcase hierarchical anatomy on
    // `runner_ramen` (missing Left Hand collapsing all 5 left fingers + damaged Holo Faceplate
    // at 14/25 HP), then focus that runner and unfold the Tempo `[30+]` accordion row.
    sim.dispatch_contract_command(&SetStatCmd::new(runner_ramen, NANOMESH_ACTIVE, 30.0));
    sim.dispatch_contract_command(&SetStatCmd::new(runner_ramen, HEALTH, 82.0));
    sim.dispatch_contract_command(&SetStatCmd::new(runner_ramen, anatomy_tags::LEFT_HAND, 0.0));
    sim.dispatch_contract_command(&SetStatCmd::new(
        runner_ramen,
        anatomy_tags::HOLO_FACEPLATE,
        14.0,
    ));
    sim.dispatch_contract_command(&SetRigAttachmentCmd::new(
        runner_ramen,
        nanomesh_forearm_blade_attachment(),
    ));
    sim.dispatch_contract_command(&SetStatCmd::new(runner_ramen, WRIST_TORCH_HP, 30.0));
    sim.dispatch_contract_command(&SetStatCmd::new(runner_ramen, ASSEMBLY_XP, 18.0));
    equip_tower_showcase_gear(&mut sim, runner_ramen);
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
    sim.dispatch_contract_command(&ToggleExpandCmd::new(format!(
        "stat:{}",
        TEMPO.canonical_name()
    )));
    sim.dispatch_contract_command(&ToggleExpandCmd::new(format!(
        "anatomy:{}",
        anatomy_tags::LEFT_HAND.canonical_name()
    )));
    let d5 = sim.sim_tick();
    consumer.consume(d5);

    // Tick 6: `slice-nanomesh` applies +5 Stability / -3 Bandwidth + Health regen while HP > 0;
    // `slice-pawn-stats` projects the updated Approach B UI panel + inline accordion details.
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
