use chromaturm_core::{ExpressionId, TypedStore};
use chromaturm_shell::renderer::entities::build_dynamic_voxel_mesh;
use chromaturm_shell::renderer::software::SoftwareRenderer;
use chromaturm_shell::renderer::{CameraPreset, RenderFrameInput, RendererBackend};
use lib_render_desc::WeatherVisualPhase;
use slice_needs::entity_needs_key;

use super::build_rooftop_demo_scene;

#[test]
fn four_slice_scene_and_cutaway_render_valid_pngs() {
    let full_scene = build_rooftop_demo_scene(16, CameraPreset::Tactical, false).unwrap();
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

    let cut_scene = build_rooftop_demo_scene(4, CameraPreset::Closeup, false).unwrap();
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
    let scene = build_rooftop_demo_scene(16, CameraPreset::Tactical, true).unwrap();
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
    let scene = super::build_stress_200_enclave_scene(16, CameraPreset::Tactical, false).unwrap();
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
fn tower_25d_four_story_diorama_culls_front_facade_and_runs_all_discovered_slices() {
    let mut scene = super::build_tower_25d_scene(24, CameraPreset::SideMacro, true).unwrap();
    assert_eq!(scene.sim.active_slice_ids().len(), 30);
    assert_eq!(scene.consumer.front_cutaway_z(), Some(5));
    let transit_snap = scene
        .sim
        .store()
        .get(lib_transit_contract::TRANSIT_SUMMARY_KEY)
        .unwrap()
        .expect("slice-foreground-transit must publish TransitSummarySnapshot");
    assert!(transit_snap.lanes.len() >= 5);
    assert!(transit_snap.ground_vehicle_count() >= 2);
    assert!(transit_snap.sky_vehicle_count() >= 4);
    assert!(transit_snap.all_click_through());
    let transport_net = scene
        .sim
        .store()
        .get(lib_transport_contract::TRANSPORT_NETWORK_KEY)
        .unwrap()
        .expect("slice-transport must publish background transport shafts");
    assert_eq!(transport_net.shafts.len(), 3);

    let wg_summary = scene
        .sim
        .store()
        .get(lib_worldgen_contract::WORLDGEN_STATUS_KEY)
        .unwrap()
        .expect("slice-worldgen must publish WorldgenSummarySnapshot");
    assert_eq!(wg_summary.registered_biomes, 9);
    assert_eq!(wg_summary.registered_prefabs, 5);
    assert!(wg_summary.generated_chunks >= 1);
    assert!(wg_summary.revealed_cells >= 1);

    let ui_tree = scene
        .ui_tree
        .as_ref()
        .expect("slice-ui-base must publish UiTree");
    assert_eq!(ui_tree.panels.len(), 19);
    assert_live_projection(&mut scene.sim, ui_tree);
    assert!(
        ui_tree
            .panels
            .iter()
            .any(|p| p.owner_slice == "slice-pawn-identity")
    );
    assert!(
        ui_tree
            .panels
            .iter()
            .any(|p| p.panel_id == "story" && p.owner_slice == "slice-story")
    );
    assert!(
        ui_tree
            .panels
            .iter()
            .any(|p| p.panel_id == "doors" && p.owner_slice == "slice-doors")
    );
    assert!(
        ui_tree
            .panels
            .iter()
            .any(|p| p.panel_id == "factions" && p.owner_slice == "slice-factions")
    );
    assert!(
        ui_tree
            .panels
            .iter()
            .any(|p| p.panel_id == "transit" && p.owner_slice == "slice-foreground-transit")
    );
    let doors_snap = scene
        .sim
        .store()
        .get(lib_door_contract::DOORS_SUMMARY_KEY)
        .unwrap()
        .expect("slice-doors must publish DoorsSummarySnapshot");
    let exit_door = scene.exit_door.expect("starter tower must have exit door");
    assert!(doors_snap.is_door_closed(exit_door));
    let fog_snap = scene
        .sim
        .store()
        .get(lib_worldgen_contract::WORLDGEN_FOG_VISIBILITY_KEY)
        .unwrap()
        .expect("slice-worldgen must publish FogVisibilitySnapshot");
    assert!(
        !fog_snap.is_voxel_revealed(chromaturm_core::VoxelPos::new(26, 5, 2)),
        "cluttered cyberpunk street outside closed exit door must start fogged"
    );
    assert!(
        ui_tree
            .panels
            .iter()
            .any(|p| p.panel_id == "signal-firmware" && p.owner_slice == "slice-firmware")
    );
    let fw_summary = scene
        .sim
        .store()
        .get(lib_firmware_contract::FIRMWARE_SUMMARY_KEY)
        .unwrap()
        .expect("slice-firmware must publish FirmwareSummarySnapshot");
    assert_eq!(fw_summary.active_emitters, 1);
    assert!(
        ui_tree
            .panels
            .iter()
            .any(|p| p.panel_id == "vending" && p.owner_slice == "slice-vending")
    );
    let vend_summary = scene
        .sim
        .store()
        .get(lib_vending_contract::VENDING_SUMMARY_KEY)
        .unwrap()
        .expect("slice-vending must publish VendingSummarySnapshot");
    assert_eq!(vend_summary.ancient_count, 1);
    assert_eq!(vend_summary.living_count, 1);
    assert!(vend_summary.focused_disassembly_preview.is_some());
    assert!(
        ui_tree
            .panels
            .iter()
            .any(|p| p.panel_id == "provenance" && p.owner_slice == "slice-provenance")
    );
    let prov_summary = scene
        .sim
        .store()
        .get(lib_provenance_contract::PROVENANCE_SUMMARY_KEY)
        .unwrap()
        .expect("slice-provenance must publish ProvenanceSummarySnapshot");
    assert!(
        prov_summary
            .focused_recent_lines
            .iter()
            .any(|l| l.contains("Fibblecorp Security Drone Herbert shot this arm on day 3z5")),
        "focused pawn must show showcase provenance line, got {:?}",
        prov_summary.focused_recent_lines
    );
    assert!(
        ui_tree
            .panels
            .iter()
            .any(|p| p.panel_id == "common-sense" && p.owner_slice == "slice-common-sense")
    );
    assert!(
        ui_tree
            .panels
            .iter()
            .any(|p| p.panel_id == "disassembly" && p.owner_slice == "slice-disassembly")
    );
    assert!(
        ui_tree
            .panels
            .iter()
            .any(|p| p.panel_id == "jobs" && p.owner_slice == "slice-jobs")
    );
    assert!(
        ui_tree
            .panels
            .iter()
            .any(|p| p.panel_id == "inventory" && p.owner_slice == "slice-inventory")
    );
    assert!(
        ui_tree
            .panels
            .iter()
            .any(|p| p.panel_id == "pawn-stats" && p.owner_slice == "slice-pawn-stats")
    );
    let anatomy_panel = ui_tree
        .panels
        .iter()
        .find(|p| p.panel_id == "anatomy" && p.owner_slice == "slice-anatomy")
        .expect("slice-anatomy must publish ANATOMY panel");
    let card_titles: Vec<&str> = anatomy_panel
        .nodes
        .iter()
        .filter_map(|n| match n {
            lib_ui_contract::UiNode::SourceCard { title, .. } => Some(title.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(card_titles, vec!["Left Hand (Missing)", "Holo Faceplate"]);
    assert!(
        ui_tree
            .expanded_ids
            .contains("stat:slice_stat_baseline:tempo"),
        "Tempo [30+] accordion row must be unfolded via ToggleExpandCmd"
    );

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

fn assert_live_projection(
    sim: &mut chromaturm_core::Simulation,
    initial: &lib_ui_contract::UiTree,
) {
    use lib_i18n_contract::CATALOG_KEY;
    use lib_ui_contract::{UI_TREE_KEY, UiAction, UiNode};
    let before = sim.capture_save_snapshot().encode();
    let mut tree = initial.clone();
    for (lang, button, title) in [("de", "Deutsch", "TÜREN"), ("en", "English", "DOORS")]
        .into_iter()
        .cycle()
        .take(6)
    {
        let cmd = tree
            .panels
            .iter()
            .flat_map(|p| &p.nodes)
            .find_map(|node| match node {
                UiNode::Button {
                    label,
                    action: UiAction::Project(cmd),
                } if label == button => Some(cmd),
                _ => None,
            })
            .expect("language button");
        tree = sim.project(UI_TREE_KEY, Some(cmd)).unwrap().unwrap();
        assert_eq!(
            sim.display_store()
                .get(CATALOG_KEY)
                .unwrap()
                .unwrap()
                .active,
            lang
        );
        assert!(tree.panels.iter().any(|p| p.title == title));
        assert_eq!(sim.capture_save_snapshot().encode(), before);
    }
    assert_eq!(&tree, initial);
}
