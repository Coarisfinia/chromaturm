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
fn milestone1_rooftop_scene_renders_valid_png_via_renderer_backend() {
    use chromaturm_shell::renderer::software::SoftwareRenderer;
    use chromaturm_shell::renderer::{RenderFrameInput, RendererBackend};
    use chromaturm_shell::scene::build_rooftop_demo_scene;

    let scene = build_rooftop_demo_scene(16);
    assert!(scene.sim.voxels().solid_voxel_count() > 100);
    assert!(!scene.dirty_chunks_remeshed.is_empty());

    let mut renderer = SoftwareRenderer::new(320, 180);
    renderer.sync_dirty_chunks(scene.sim.voxels(), &scene.dirty_chunks_remeshed);

    let stats = renderer.render_frame(&RenderFrameInput {
        camera: &scene.camera,
        lights: &scene.accent_lights,
        cutaway_y: scene.consumer.cutaway_y(),
    });
    assert_eq!(stats.solid_voxels, scene.sim.voxels().solid_voxel_count());
    assert!(stats.culled_faces > 0);
    assert!(stats.visible_faces > 0);
    assert!(stats.triangles_rasterized > 100);
    assert!(stats.pixels_shaded > 5_000);

    let png = renderer.framebuffer().unwrap().encode_png();
    assert_eq!(&png[0..8], &[137, 80, 78, 71, 13, 10, 26, 10]);
    assert!(png.len() > 320 * 180 * 4);
}
