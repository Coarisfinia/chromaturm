//! End-to-end headless test exercising all four uniform vertical slices,
//! their `manifest.toml` declarations, the Thin Core simulation loop, and
//! `chromaturm-shell`'s `RenderDeltaConsumer`.

use std::fs;
use std::path::PathBuf;

use chromaturm_core::{
    CoreCommand, DispenseItemCmd, ExpressionId, NeedKind, Simulation, SimulationConfig,
    SliceManifest, SpawnEntityCmd, ToggleDefault, Transform, TypedStore, Vec3, VoxelPos,
    assess_slice_change,
};
use chromaturm_shell::render_consumer::RenderDeltaConsumer;
use slice_faulty_vending::{FaultyVendingSlice, VENDING_MALFUNCTIONS_KEY};
use slice_movement::MovementSlice;
use slice_needs::{AVERAGE_MOOD_KEY, NeedsSlice};
use slice_voxel_build::{BUILT_VOXEL_COUNT_KEY, MAT_NEON_CONCRETE, VoxelBuildSlice};

#[test]
fn all_slice_manifests_parse_and_default_to_safe_on() {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let crates_dir = manifest_dir.parent().expect("crates dir");

    let slices = [
        "slice-voxel-build",
        "slice-movement",
        "slice-needs",
        "slice-faulty-vending",
        "slice-acid-rain",
    ];

    for slice_name in slices {
        let path = crates_dir.join(slice_name).join("manifest.toml");
        let raw = fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("failed to read {}: {e}", path.display()));
        let manifest = SliceManifest::parse_toml(&raw)
            .unwrap_or_else(|e| panic!("failed to parse {}: {e}", path.display()));
        assert_eq!(manifest.id, slice_name);
        assert!(
            !manifest.elements.is_empty(),
            "{slice_name} must declare at least one element with a CorePrimitive floor"
        );

        let risk = assess_slice_change(&manifest, "sha256-test", None);
        assert_eq!(risk.toggle_default, ToggleDefault::On);
    }
}

#[test]
fn vertical_slice_zero_headless_end_to_end() {
    let mut sim = Simulation::new(SimulationConfig::default());
    let mut consumer = RenderDeltaConsumer::new(16);

    let mut voxel_build = VoxelBuildSlice::new(4);
    voxel_build.enqueue_build(VoxelPos::new(0, 0, 0), MAT_NEON_CONCRETE);
    voxel_build.enqueue_build(VoxelPos::new(1, 0, 0), MAT_NEON_CONCRETE);

    sim.mount_slice(Box::new(voxel_build)).unwrap();
    sim.mount_slice(Box::new(MovementSlice::new(1.0))).unwrap();
    sim.mount_slice(Box::new(NeedsSlice::new(0.5, 0.25)))
        .unwrap();
    sim.mount_slice(Box::new(FaultyVendingSlice::new(7, 100)))
        .unwrap();

    // Seed vending machine and runner pawn.
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "slice_faulty_vending:synth_noodle_vender".into(),
        transform: Transform::from_xyz(2.0, 0.0, 2.0),
        mesh: None,
    }));
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "slice_movement:runner_pawn".into(),
        transform: Transform::from_xyz(3.0, 0.0, 2.0),
        mesh: None,
    }));

    // Tick 0: spawn entities & place 2 voxels.
    let d0 = sim.sim_tick();
    assert_eq!(d0.dirty_chunks.len(), 1);
    assert_eq!(d0.spawned_renderables.len(), 2);
    consumer.consume(d0);

    let ids = sim.entity_ids();
    let vender = ids[0];
    let runner = ids[1];

    // Tick 1: dispense synth noodles from vender -> runner.
    sim.enqueue_command(CoreCommand::DispenseItem(DispenseItemCmd {
        dispenser: vender,
        recipient: runner,
        item_element_id: "slice_faulty_vending:synth_noodles".into(),
    }));
    let d1 = sim.sim_tick();
    consumer.consume(d1);

    // Tick 2: FaultyVendingSlice reacts to ItemDispensed with Mood -20, Spark, Annoyed expression.
    let d2 = sim.sim_tick();
    assert_eq!(d2.spark_effects.len(), 1);
    assert_eq!(d2.spark_effects[0].position, Vec3::new(2.0, 0.0, 2.0));
    assert!(!d2.expression_updates.is_empty());
    assert_eq!(
        d2.expression_updates.last().unwrap().expression,
        ExpressionId::Annoyed
    );
    consumer.consume(d2);

    // Verify Core state, TypedStore telemetry, and Shell RenderDeltaConsumer mirror.
    let runner_record = sim.entities().get(runner).unwrap();
    assert_eq!(runner_record.needs.get(&NeedKind::Mood), Some(&80.0));
    assert_eq!(runner_record.expression, ExpressionId::Annoyed);

    assert_eq!(sim.store().get(BUILT_VOXEL_COUNT_KEY).unwrap(), Some(2));
    assert_eq!(sim.store().get(VENDING_MALFUNCTIONS_KEY).unwrap(), Some(1));
    assert!(sim.store().get(AVERAGE_MOOD_KEY).unwrap().is_some());

    let shell_runner = consumer.renderable(runner).unwrap();
    assert_eq!(shell_runner.expression, ExpressionId::Annoyed);
    assert_eq!(
        shell_runner.expression_atlas_index,
        ExpressionId::Annoyed.atlas_index()
    );
    assert_eq!(consumer.drain_remesh_queue().len(), 1);
}

#[test]
fn milestone2_four_slice_scene_and_cutaway_render_valid_pngs() {
    use chromaturm_shell::renderer::entities::build_dynamic_voxel_mesh;
    use chromaturm_shell::renderer::software::SoftwareRenderer;
    use chromaturm_shell::renderer::{CameraPreset, RenderFrameInput, RendererBackend};
    use chromaturm_shell::scene::build_rooftop_demo_scene;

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
    assert_eq!(cut_stats.dynamic_entities, 3); // Upper-floor runner hidden above y=4!
    assert_eq!(cut_stats.spark_bursts, 1);

    let cut_png = renderer.framebuffer().unwrap().encode_png();
    assert_eq!(&cut_png[0..8], &[137, 80, 78, 71, 13, 10, 26, 10]);
    assert_ne!(full_png, cut_png);
}

#[test]
fn milestone3_acid_rain_event_bus_drives_exposed_vs_sheltered_reactions_and_renders() {
    use chromaturm_shell::renderer::entities::build_dynamic_voxel_mesh_with_weather;
    use chromaturm_shell::renderer::software::SoftwareRenderer;
    use chromaturm_shell::renderer::{CameraPreset, RenderFrameInput, RendererBackend};
    use chromaturm_shell::scene::build_rooftop_demo_scene;
    use slice_acid_rain::WeatherPhase;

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
