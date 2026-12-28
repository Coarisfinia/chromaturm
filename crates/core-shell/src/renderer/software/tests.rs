use std::sync::Arc;

use chromaturm_core::VoxelChunk;
use lib_render_desc::MaterialDef;

use super::super::Camera;
use super::*;
use crate::render_consumer::ChunkSnapshotCache;
use crate::renderer::{RenderFrameInput, RendererBackend};
use lib_render_desc::SurfacePattern;

#[test]
fn renders_non_empty_voxel_scene_with_depth_and_neon_glow() {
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
    palette.register(
        3,
        MaterialDef {
            albedo: [1.0, 0.10, 0.66],
            emissive_rgb: [1.0, 0.10, 0.66],
            emissive_strength: 3.0,
            roughness: 0.35,
            specular: 0.5,
            shininess: 48.0,
            pattern: SurfacePattern::NeonTube,
            neon_white_mix: 0.42,
        },
    );

    let mut chunk = VoxelChunk::new();
    chunk.set(0, 0, 0, 1);
    chunk.set(1, 0, 0, 2);
    chunk.set(0, 1, 0, 3);

    let coord = ChunkCoord::new(0, 0, 0);
    let mut cache = ChunkSnapshotCache::new();
    cache.insert(coord, Arc::new(chunk));

    let mut renderer = SoftwareRenderer::with_palette(160, 90, palette);
    renderer.sync_dirty_chunks(&cache, &[coord]);

    let camera = Camera {
        position: Vec3f::new(4.5, 3.8, 4.5),
        target: Vec3f::new(0.8, 0.6, 0.5),
        up: Vec3f::Y,
        fov_y_degrees: 45.0,
        near: 0.2,
        far: 100.0,
    };
    let stats = renderer.render_frame(&RenderFrameInput {
        camera: &camera,
        lights: &[],
        cutaway_y: 16,
        front_cutaway_z: None,
        dynamic_mesh: None,
        weather: None,
        ui_tree: None,
    });

    assert_eq!(stats.active_chunks, 1);
    assert_eq!(stats.solid_voxels, 3);
    assert_eq!(stats.culled_faces, 4);
    assert_eq!(stats.visible_faces, 14);
    assert!(stats.triangles_rasterized > 0);
    assert!(stats.pixels_shaded > 100);

    let png = renderer.framebuffer().unwrap().encode_png();
    assert!(png.len() > 1000);
    assert_eq!(&png[0..8], &[137, 80, 78, 71, 13, 10, 26, 10]);
}
