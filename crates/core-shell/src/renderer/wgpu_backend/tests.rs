use std::sync::Arc;

use chromaturm_core::VoxelChunk;

use super::super::Camera;
use super::super::math::Vec3f;
use super::*;
use lib_render_desc::{MaterialDef, SurfacePattern};

#[test]
fn gpu_vertex_and_material_packing_matches_wgsl_layouts() {
    assert_eq!(VOXEL_VERTEX_STRIDE_BYTES, 40);
    assert_eq!(GPU_MATERIAL_STRIDE_U32 * 4, 48);
    assert_eq!(GPU_LIGHT_STRIDE_U32 * 4, 32);
    assert_eq!(FRAME_UNIFORM_U32_LEN * 4, 112);
    assert_eq!(POST_UNIFORM_U32_LEN * 4, 32);

    let def = MaterialDef {
        albedo: [0.1, 0.2, 0.3],
        emissive_rgb: [0.4, 0.5, 0.6],
        emissive_strength: 2.5,
        roughness: 0.4,
        specular: 0.8,
        shininess: 64.0,
        pattern: SurfacePattern::CatwalkGrate,
        neon_white_mix: 0.25,
    };
    let packed = pack_material(def);
    assert_eq!(f32::from_bits(packed[0]), 0.1);
    assert_eq!(f32::from_bits(packed[7]), 2.5);
    assert_eq!(f32::from_bits(packed[11]), 2.0);
}

#[test]
fn headless_wgpu_renders_voxel_scene_cutaway_and_resize_when_adapter_available() {
    let mut palette = MaterialPalette::new();
    palette.register(
        1,
        MaterialDef {
            albedo: [0.052, 0.064, 0.095],
            emissive_rgb: [0.0, 0.0, 0.0],
            emissive_strength: 0.0,
            roughness: 0.52,
            specular: 0.48,
            shininess: 42.0,
            pattern: SurfacePattern::WetConcrete,
            neon_white_mix: 0.0,
        },
    );
    palette.register(
        2,
        MaterialDef {
            albedo: [0.04, 0.85, 1.0],
            emissive_rgb: [0.04, 0.92, 1.0],
            emissive_strength: 3.0,
            roughness: 0.35,
            specular: 0.5,
            shininess: 48.0,
            pattern: SurfacePattern::NeonTube,
            neon_white_mix: 0.42,
        },
    );

    let mut backend = match WgpuBackend::with_palette(160, 90, palette.clone()) {
        Ok(b) => b,
        Err(WgpuInitError::NoAdapterFound) => return,
        Err(err) => panic!("unexpected wgpu device init error: {err}"),
    };

    let mut chunk = VoxelChunk::new();
    chunk.set(0, 0, 0, 1);
    chunk.set(1, 0, 0, 2);
    chunk.set(0, 1, 0, 2);

    let coord = ChunkCoord::new(0, 0, 0);
    let mut cache = ChunkSnapshotCache::new();
    cache.insert(coord, Arc::new(chunk));

    backend.set_cutaway_y(16);
    backend.sync_dirty_chunks(&cache, &[coord]);
    assert_eq!(backend.chunk_mesh_count(), 1);
    assert!(!backend.adapter_summary().is_empty());

    let camera = Camera {
        position: Vec3f::new(4.5, 3.8, 4.5),
        target: Vec3f::new(0.8, 0.6, 0.5),
        up: Vec3f::Y,
        fov_y_degrees: 45.0,
        near: 0.2,
        far: 100.0,
    };
    let stats = backend.render_frame(&RenderFrameInput {
        camera: &camera,
        lights: &[],
        cutaway_y: 16,
        front_cutaway_z: None,
        dynamic_mesh: None,
        weather: None,
        ui_tree: None,
    });
    assert_eq!(stats.width, 160);
    assert_eq!(stats.height, 90);
    assert_eq!(stats.active_chunks, 1);
    assert_eq!(stats.solid_voxels, 3);
    assert!(stats.triangles_submitted > 0);
    assert!(stats.active_lights > 0);

    let full_png = backend.framebuffer().unwrap().encode_png();
    assert_eq!(&full_png[0..8], &[137, 80, 78, 71, 13, 10, 26, 10]);
    assert!(
        backend
            .framebuffer()
            .unwrap()
            .pixels()
            .as_chunks::<4>()
            .0
            .iter()
            .any(|px| px[0] > 20 || px[1] > 20 || px[2] > 20),
        "GPU framebuffer must contain lit non-black pixels"
    );

    // Verify cutaway and palette update + resize work cleanly.
    backend.set_cutaway_y(0);
    backend.sync_dirty_chunks(&cache, &[coord]);
    backend.set_material_palette(palette);
    let cut_stats = backend.render_frame(&RenderFrameInput {
        camera: &camera,
        lights: &[],
        cutaway_y: 0,
        front_cutaway_z: None,
        dynamic_mesh: None,
        weather: None,
        ui_tree: None,
    });
    assert_eq!(cut_stats.solid_voxels, 2);
    let cut_png = backend.framebuffer().unwrap().encode_png();
    assert_ne!(full_png, cut_png);

    backend.resize(128, 72);
    assert_eq!(backend.viewport(), (128, 72));
    let resized_stats = backend.render_frame(&RenderFrameInput {
        camera: &camera,
        lights: &[],
        cutaway_y: 0,
        front_cutaway_z: None,
        dynamic_mesh: None,
        weather: None,
        ui_tree: None,
    });
    assert_eq!(resized_stats.width, 128);
    assert_eq!(resized_stats.height, 72);
}

#[test]
fn dynamic_voxel_mesh_is_not_clipped_above_chunk_cutaway_plane() {
    use super::super::entities::{DynamicVoxelMesh, push_voxel_box};

    let mut palette = MaterialPalette::new();
    palette.register(
        9,
        MaterialDef {
            albedo: [1.0, 0.08, 0.06],
            emissive_rgb: [1.0, 0.08, 0.06],
            emissive_strength: 3.5,
            roughness: 0.2,
            specular: 0.5,
            shininess: 32.0,
            pattern: SurfacePattern::SparkCore,
            neon_white_mix: 0.0,
        },
    );

    let mut backend = match WgpuBackend::with_palette(128, 96, palette) {
        Ok(b) => b,
        Err(WgpuInitError::NoAdapterFound) => return,
        Err(err) => panic!("unexpected wgpu device init error: {err}"),
    };

    // Camera aimed straight at y = 3.5 — strictly above `cutaway_y = 1` (limit 2.0001).
    let camera = Camera {
        position: Vec3f::new(0.0, 3.5, 4.0),
        target: Vec3f::new(0.0, 3.5, 0.0),
        up: Vec3f::Y,
        fov_y_degrees: 45.0,
        near: 0.2,
        far: 50.0,
    };

    // Baseline frame without dynamic mesh (just dark cyberpunk backdrop).
    backend.render_frame(&RenderFrameInput {
        camera: &camera,
        lights: &[],
        cutaway_y: 1,
        front_cutaway_z: None,
        dynamic_mesh: None,
        weather: None,
        ui_tree: None,
    });
    let center_without = backend.framebuffer().unwrap().get_pixel(64, 48);

    // Dynamic entity box at y = 3.0..4.0 (e.g., pawn alert pip / tall kiosk top above cutaway_y=1).
    let mut dynamic = DynamicVoxelMesh {
        entity_count: 1,
        ..DynamicVoxelMesh::default()
    };
    push_voxel_box(
        &mut dynamic,
        Vec3f::new(-0.5, 3.0, -0.5),
        Vec3f::new(0.5, 4.0, 0.5),
        9,
    );

    backend.render_frame(&RenderFrameInput {
        camera: &camera,
        lights: &[],
        cutaway_y: 1,
        front_cutaway_z: None,
        dynamic_mesh: Some(&dynamic),
        weather: None,
        ui_tree: None,
    });
    let center_with = backend.framebuffer().unwrap().get_pixel(64, 48);

    assert!(
        center_with[0] > 180 && center_with[0] > center_without[0].saturating_add(100),
        "dynamic mesh above cutaway_y=1 must not be clipped by chunk cutaway discard (without={center_without:?}, with={center_with:?})"
    );
}

#[test]
fn offscreen_egui_hud_retains_font_atlas_after_surface_render() {
    use lib_ui_contract::{UiDock, UiNode, UiPanel, UiTone, UiTree};

    let mut backend = match WgpuBackend::new(640, 360) {
        Ok(b) => b,
        Err(WgpuInitError::NoAdapterFound) => return,
        Err(err) => panic!("unexpected wgpu device init error: {err}"),
    };

    let camera = Camera {
        position: Vec3f::new(0.0, 2.0, 6.0),
        target: Vec3f::new(0.0, 2.0, 0.0),
        up: Vec3f::Y,
        fov_y_degrees: 45.0,
        near: 0.2,
        far: 50.0,
    };

    let tree = UiTree {
        top_bar_title: "CHROMATURM // REGRESSION TEST".into(),
        focus_label: String::new(),
        selected_pawn: None,
        panels: vec![UiPanel {
            panel_id: "test-panel".into(),
            owner_slice: "slice-test".into(),
            title: "PAWN STATS".into(),
            dock: UiDock::Right,
            order: 1,
            nodes: vec![UiNode::StatRow {
                item_id: "stat:tempo".into(),
                stat_id: 1,
                label: "Tempo".into(),
                value: 25.0,
                net_delta: 10.0,
                min: 0.0,
                base_max: 30.0,
                effective_max: 30.0,
                accent_tag: UiTone::Amber,
                detail: None,
            }],
        }],
        expanded_ids: std::collections::BTreeSet::new(),
    };

    // 1. Render to a simulated surface texture first (matching `--windowed --screenshot`).
    let surface_format = wgpu::TextureFormat::Bgra8UnormSrgb;
    let mock_surface = backend.device().create_texture(&wgpu::TextureDescriptor {
        label: Some("mock-surface"),
        size: wgpu::Extent3d {
            width: 640,
            height: 360,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: surface_format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    let mock_view = mock_surface.create_view(&wgpu::TextureViewDescriptor::default());
    let _ = backend.surface_egui_context(surface_format);
    backend.render_to_surface(
        &RenderFrameInput {
            camera: &camera,
            lights: &[],
            cutaway_y: 16,
            front_cutaway_z: None,
            dynamic_mesh: None,
            weather: None,
            ui_tree: Some(&tree),
        },
        &mock_view,
        surface_format,
    );

    // 2. Capture offscreen frame WITHOUT UiTree vs WITH UiTree after surface render.
    backend.render_frame(&RenderFrameInput {
        camera: &camera,
        lights: &[],
        cutaway_y: 16,
        front_cutaway_z: None,
        dynamic_mesh: None,
        weather: None,
        ui_tree: None,
    });
    let without_hud = backend.framebuffer().unwrap().pixels().to_vec();

    backend.render_frame(&RenderFrameInput {
        camera: &camera,
        lights: &[],
        cutaway_y: 16,
        front_cutaway_z: None,
        dynamic_mesh: None,
        weather: None,
        ui_tree: Some(&tree),
    });
    let with_hud = backend.framebuffer().unwrap().pixels().to_vec();

    let changed_pixels = without_hud
        .as_chunks::<4>()
        .0
        .iter()
        .zip(with_hud.as_chunks::<4>().0.iter())
        .filter(|(a, b)| a != b)
        .count();
    assert!(
        changed_pixels > 5_000,
        "offscreen egui HUD must render visibly even after prior surface render (changed_pixels={changed_pixels})"
    );
}
