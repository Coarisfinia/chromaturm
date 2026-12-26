//! Milestone 2 & 3 Cyberpunk Rooftop Scene driven through `chromaturm-core`'s
//! fixed-timestep `Simulation` + `RenderDeltaConsumer`.
//!
//! All uniform vertical slices actively contribute via the Central Event Bus:
//! - `slice-voxel-build`: constructs the 2-level cyberpunk rooftop apartment & catwalk
//! - `slice-movement`: walks runners smoothly along floors (`TransformDelta` interpolation)
//! - `slice-needs`: tracks colonist needs/expressions and provides `slice_needs:neon_bed`
//! - `slice-faulty-vending`: triggers vending malfunction sparks + `Annoyed` in clear mode
//! - `slice-acid-rain` (when `--acid-rain` is enabled): cycles `Clear -> NeonDrizzle ->
//!   AcidDownpour` via the Event Bus, publishing `WEATHER_STATE_KEY` to `TypedStore`,
//!   making exposed rooftop pawns `Annoyed` and sparking exposed rooftop electronics while
//!   sheltered ground-floor entities beneath the `y = 5` roof slab remain dry & `Happy`.

use std::ops::Add;

use chromaturm_core::{
    ChunkCoord, CoreCommand, DispenseItemCmd, EntityId, MoveEntityCmd, Simulation,
    SimulationConfig, SpawnEntityCmd, Transform, TypedStore, Vec3, VoxelPos,
};
use slice_acid_rain::{
    AcidRainConfig, AcidRainSlice, ELEMENT_ACID_PUDDLE, ELEMENT_RAIN_COLLECTOR, WEATHER_STATE_KEY,
    WeatherState,
};
use slice_faulty_vending::FaultyVendingSlice;
use slice_movement::MovementSlice;
use slice_needs::NeedsSlice;
use slice_voxel_build::{
    MAT_CATWALK_GRATE, MAT_CHROME_STEEL, MAT_NEON_AMBER, MAT_NEON_CONCRETE, MAT_NEON_CYAN,
    MAT_NEON_MAGENTA, VoxelBuildSlice,
};

use crate::render_consumer::RenderDeltaConsumer;
use crate::renderer::math::Vec3f;
use crate::renderer::{Camera, CameraPreset, PointLight};

/// Built simulation world + shell delta consumer + live `TypedStore` weather state.
#[derive(Debug)]
pub struct RooftopDemoScene {
    pub sim: Simulation,
    pub consumer: RenderDeltaConsumer,
    pub dirty_chunks_remeshed: Vec<ChunkCoord>,
    pub vender: EntityId,
    pub runner_vending: EntityId,
    pub runner_rooftop: EntityId,
    pub neon_bed: EntityId,
    pub rooftop_kiosk: Option<EntityId>,
    pub weather: Option<WeatherState>,
    pub camera: Camera,
    pub camera_preset: CameraPreset,
    pub interpolation_alpha: f32,
    pub accent_lights: Vec<PointLight>,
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

    // Budget 128 placements/tick so the 2-level structure finishes construction across ticks 0..=4.
    let mut voxel_slice = VoxelBuildSlice::new(128);
    enqueue_two_level_cyberpunk_rooftop(&mut voxel_slice);

    sim.mount_slice(Box::new(voxel_slice))
        .expect("mount slice-voxel-build");
    sim.mount_slice(Box::new(MovementSlice::new(0.45)))
        .expect("mount slice-movement");
    sim.mount_slice(Box::new(NeedsSlice::default()))
        .expect("mount slice-needs");
    // 100% malfunction probability in clear-mode vending demo so spark + Annoyed always fires.
    sim.mount_slice(Box::new(FaultyVendingSlice::new(0x2077, 100)))
        .expect("mount slice-faulty-vending");

    if acid_rain {
        // Transitions Clear (ticks 0..2) -> NeonDrizzle (ticks 3..4) -> AcidDownpour (ticks 5..6+)
        // strictly via Central Event Bus ticks after the 2-level voxel roof is built.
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

    // Seed entities from all slices via typed CoreCommands:
    // EntityId(0,1): ground-floor synth-noodle vending machine sheltered under the y = 5 roof slab.
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "slice_faulty_vending:synth_noodle_vender".into(),
        transform: Transform::from_xyz(5.6, 1.0, 1.8),
        mesh: None,
    }));
    // EntityId(1,1): ground-floor runner under the cantilevered y = 5 roof slab (stays dry in rain).
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "slice_movement:runner_pawn".into(),
        transform: Transform::from_xyz(6.2, 1.0, 3.7),
        mesh: None,
    }));
    // EntityId(2,1): upper-terrace runner on the exposed y = 6.0 rooftop deck (no roof above).
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "slice_movement:runner_pawn".into(),
        transform: Transform::from_xyz(2.8, 6.0, 3.4),
        mesh: None,
    }));
    // EntityId(3,1): neon apartment bed sheltered inside the ground-floor sleeping alcove.
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "slice_needs:neon_bed".into(),
        transform: Transform::from_xyz(1.9, 1.0, 2.5),
        mesh: None,
    }));

    if acid_rain {
        // EntityId(4,1): exposed outdoor electronic kiosk on the upper rooftop terrace (x=2, z=3, y=6)
        // — no solid roof above, so AcidRainSlice emits live short-circuit sparks via the Event Bus!
        sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
            element_id: "slice_faulty_vending:synth_noodle_vender".into(),
            transform: Transform::from_xyz(2.3, 6.0, 3.6),
            mesh: None,
        }));
        // EntityId(5,1): rooftop rainwater collector tank (`slice_acid_rain:rain_collector`).
        sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
            element_id: ELEMENT_RAIN_COLLECTOR.into(),
            transform: Transform::from_xyz(5.4, 6.0, 1.8),
            mesh: None,
        }));
        // EntityId(6,1) & (7,1): glowing acid puddles (`slice_acid_rain:acid_puddle`) on exposed decks.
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

    // Ticks 1..=4: complete 2-level voxel build and walk both runners smoothly across their floors.
    for step in 1..=4 {
        let t = step as f32 / 4.0;
        let vending_pos = Vec3::new(6.2, 1.0, 3.7).lerp(Vec3::new(5.6, 1.0, 3.7), t);
        let rooftop_pos = Vec3::new(2.8, 6.0, 3.4).lerp(Vec3::new(4.1, 6.0, 3.7), t);
        sim.enqueue_command(CoreCommand::MoveEntity(MoveEntityCmd {
            entity: runner_vending,
            transform: Transform {
                position: vending_pos,
                ..Transform::IDENTITY
            },
        }));
        sim.enqueue_command(CoreCommand::MoveEntity(MoveEntityCmd {
            entity: runner_rooftop,
            transform: Transform {
                position: rooftop_pos,
                ..Transform::IDENTITY
            },
        }));
        let delta = sim.sim_tick();
        consumer.consume(delta);
    }

    if !acid_rain {
        // In clear mode, dispense synth noodles on Tick 5 so FaultyVendingSlice sparks on Tick 6.
        sim.enqueue_command(CoreCommand::DispenseItem(DispenseItemCmd {
            dispenser: vender,
            recipient: runner_vending,
            item_element_id: "slice_faulty_vending:synth_noodles".into(),
        }));
    }
    sim.enqueue_command(CoreCommand::MoveEntity(MoveEntityCmd {
        entity: runner_rooftop,
        transform: Transform::from_xyz(4.4, 6.0, 3.8),
    }));

    // Tick 5: In clear mode, ItemDispensed queues for Tick 6; in acid-rain mode, AcidDownpour begins!
    let d5 = sim.sim_tick();
    consumer.consume(d5);

    // Tick 6 (final tick):
    // - Clear mode: FaultyVendingSlice emits spark + light_delta + Annoyed on ground runner.
    // - Acid-rain mode: AcidRainSlice (in AcidDownpour) emits Mood penalty + Annoyed on the
    //   exposed rooftop runner + short-circuit sparks on the exposed rooftop kiosk, while the
    //   sheltered ground-floor runner stays dry & Happy under the y = 5 roof slab!
    sim.enqueue_command(CoreCommand::MoveEntity(MoveEntityCmd {
        entity: runner_rooftop,
        transform: Transform::from_xyz(4.7, 6.0, 3.8),
    }));
    let d6 = sim.sim_tick();
    consumer.consume(d6);

    let dirty_chunks_remeshed = consumer.drain_remesh_queue();
    let camera = camera_for_preset(camera_preset);
    let weather = sim.store().get(WEATHER_STATE_KEY).ok().flatten();

    // Combine subtle scene accent lights with live RenderDelta::light_deltas.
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

/// Enqueues a 2-level cyberpunk rooftop building (ground-floor interior lounge + vending bay,
/// cantilevered upper-floor roof slab & rooftop terrace, neon signage, and catwalk grates).
fn enqueue_two_level_cyberpunk_rooftop(slice: &mut VoxelBuildSlice) {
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
            slice.enqueue_build(VoxelPos::new(x, 0, z), mat);
        }
    }

    // Protruding cantilevered metal catwalk grates around the open front edges (y = 0).
    for z in 1..9 {
        slice.enqueue_build(VoxelPos::new(10, 0, z), MAT_CATWALK_GRATE);
    }
    for x in 1..9 {
        slice.enqueue_build(VoxelPos::new(x, 0, 10), MAT_CATWALK_GRATE);
    }
    slice.enqueue_build(VoxelPos::new(10, 0, 0), MAT_CHROME_STEEL);
    slice.enqueue_build(VoxelPos::new(10, 0, 9), MAT_CHROME_STEEL);
    slice.enqueue_build(VoxelPos::new(0, 0, 10), MAT_CHROME_STEEL);
    slice.enqueue_build(VoxelPos::new(9, 0, 10), MAT_CHROME_STEEL);

    // 2. Corner steel spine (y = 0..9) + glowing rooftop amber beacon at (0, 9, 0).
    for y in 0..9 {
        slice.enqueue_build(VoxelPos::new(0, y, 0), MAT_CHROME_STEEL);
    }
    slice.enqueue_build(VoxelPos::new(0, 9, 0), MAT_NEON_AMBER);

    // 3. Ground-floor back walls (y = 1..5) with glowing interior neon strips so cutaway interior glows.
    // Left wall (x = 0, z = 1..10): tall through level 2 for z <= 6, stepping down at front-left.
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
            slice.enqueue_build(VoxelPos::new(0, y, z), mat);
        }
    }

    // Right wall (z = 0, x = 1..10): tall through level 2 for x <= 7, stepping down at front-right.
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
            slice.enqueue_build(VoxelPos::new(x, y, 0), mat);
        }
    }

    // Ground-floor interior low divider counter between sleeping alcove and vending bay (y = 1).
    slice.enqueue_build(VoxelPos::new(3, 1, 1), MAT_NEON_CONCRETE);
    slice.enqueue_build(VoxelPos::new(3, 1, 2), MAT_CHROME_STEEL);

    // Ground-floor structural support columns framing the upper-floor overhang without blocking sightlines.
    for y in 1..5 {
        slice.enqueue_build(VoxelPos::new(1, y, 6), MAT_CHROME_STEEL);
        slice.enqueue_build(VoxelPos::new(7, y, 1), MAT_CHROME_STEEL);
    }

    // Foreground power-relay / cargo voxel stack tucked along the right plaza edge (unobstructed interior sightlines).
    slice.enqueue_build(VoxelPos::new(8, 1, 4), MAT_CHROME_STEEL);
    slice.enqueue_build(VoxelPos::new(8, 1, 5), MAT_NEON_CONCRETE);
    slice.enqueue_build(VoxelPos::new(8, 2, 4), MAT_NEON_AMBER);

    // 4. Second-floor / roof slab (y = 5) — sliced cleanly away when --cutaway-y 4!
    for x in 0..7 {
        for z in 0..6 {
            let mat = if (x == 6 && (1..5).contains(&z)) || (z == 5 && (1..6).contains(&x)) {
                MAT_NEON_CYAN
            } else if x == 6 && z == 5 {
                MAT_CHROME_STEEL
            } else {
                MAT_NEON_CONCRETE
            };
            slice.enqueue_build(VoxelPos::new(x, 5, z), mat);
        }
    }
    // Cantilevered upper-level catwalk balcony overhang around the roof slab (y = 5).
    for z in 1..6 {
        slice.enqueue_build(VoxelPos::new(7, 5, z), MAT_CATWALK_GRATE);
    }
    for x in 1..7 {
        slice.enqueue_build(VoxelPos::new(x, 5, 6), MAT_CATWALK_GRATE);
    }
    slice.enqueue_build(VoxelPos::new(7, 5, 0), MAT_CHROME_STEEL);
    slice.enqueue_build(VoxelPos::new(0, 5, 6), MAT_CHROME_STEEL);
    slice.enqueue_build(VoxelPos::new(7, 5, 6), MAT_CHROME_STEEL);
    slice.enqueue_build(VoxelPos::new(7, 6, 6), MAT_NEON_AMBER);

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
            slice.enqueue_build(VoxelPos::new(0, y, z), mat);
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
            slice.enqueue_build(VoxelPos::new(x, y, 0), mat);
        }
    }

    // Upper rooftop canopy cornice (y = 8) overhanging the corner.
    for z in 0..4 {
        slice.enqueue_build(VoxelPos::new(1, 8, z), MAT_CHROME_STEEL);
    }
    for x in 2..4 {
        slice.enqueue_build(VoxelPos::new(x, 8, 1), MAT_CHROME_STEEL);
    }
    slice.enqueue_build(VoxelPos::new(2, 8, 2), MAT_NEON_CYAN);
}

#[cfg(test)]
mod tests {
    use chromaturm_core::{ExpressionId, NeedKind};
    use slice_acid_rain::WeatherPhase;

    use crate::renderer::entities::{
        build_dynamic_voxel_mesh, build_dynamic_voxel_mesh_with_weather,
    };
    use crate::renderer::software::SoftwareRenderer;
    use crate::renderer::{CameraPreset, RenderFrameInput, RendererBackend};

    use super::build_rooftop_demo_scene;

    #[test]
    fn four_slice_scene_and_cutaway_render_valid_pngs() {
        // 1. Full 2-level tactical scene with all 4 slices live.
        let full_scene = build_rooftop_demo_scene(16, CameraPreset::Tactical, false);
        assert!(full_scene.sim.voxels().solid_voxel_count() > 200);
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

        let mut renderer = SoftwareRenderer::new(320, 180);
        renderer.set_cutaway_y(16);
        renderer.sync_dirty_chunks(full_scene.sim.voxels(), &full_scene.dirty_chunks_remeshed);
        let full_dynamic = build_dynamic_voxel_mesh(
            &full_scene.consumer,
            full_scene.interpolation_alpha,
            full_scene.consumer.cutaway_y(),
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
            full_scene.sim.voxels().solid_voxel_count()
        );
        assert_eq!(full_stats.dynamic_entities, 4);
        assert_eq!(full_stats.spark_bursts, 1);
        assert!(full_stats.culled_faces > 0);
        assert!(full_stats.triangles_rasterized > 200);

        let full_png = renderer.framebuffer().unwrap().encode_png();
        assert_eq!(&full_png[0..8], &[137, 80, 78, 71, 13, 10, 26, 10]);

        // 2. Cutaway close-up slices off upper roof/walls & upper-floor runner cleanly.
        let cut_scene = build_rooftop_demo_scene(4, CameraPreset::Closeup, false);
        renderer.set_cutaway_y(4);
        renderer.sync_dirty_chunks(cut_scene.sim.voxels(), &cut_scene.dirty_chunks_remeshed);
        let cut_dynamic = build_dynamic_voxel_mesh(
            &cut_scene.consumer,
            cut_scene.interpolation_alpha,
            cut_scene.consumer.cutaway_y(),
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

        // WeatherState published to TypedStore via Event Bus must be in AcidDownpour.
        let weather = scene.weather.expect("WEATHER_STATE_KEY published");
        assert_eq!(weather.phase, WeatherPhase::AcidDownpour);
        assert!(weather.intensity >= 0.8);

        // Exposed upper-terrace runner gets caught in AcidDownpour -> Mood penalized + Annoyed!
        let exposed_record = scene.sim.entities().get(scene.runner_rooftop).unwrap();
        assert!(exposed_record.needs.get(&NeedKind::Mood).unwrap() < &100.0);
        assert_eq!(
            scene
                .consumer
                .renderable(scene.runner_rooftop)
                .unwrap()
                .expression,
            ExpressionId::Annoyed
        );

        // Sheltered ground-floor runner under the y = 5 roof slab stays dry & Happy (zero Mood penalty)!
        let sheltered_record = scene.sim.entities().get(scene.runner_vending).unwrap();
        assert_eq!(sheltered_record.needs.get(&NeedKind::Mood), None);
        assert_eq!(
            scene
                .consumer
                .renderable(scene.runner_vending)
                .unwrap()
                .expression,
            ExpressionId::Happy
        );

        // Exposed rooftop kiosk sparks live during AcidDownpour via Event Bus!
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

        let mut renderer = SoftwareRenderer::new(320, 180);
        renderer.set_cutaway_y(16);
        renderer.sync_dirty_chunks(scene.sim.voxels(), &scene.dirty_chunks_remeshed);
        let dynamic = build_dynamic_voxel_mesh_with_weather(
            &scene.consumer,
            scene.interpolation_alpha,
            16,
            Some(scene.sim.voxels()),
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
}
