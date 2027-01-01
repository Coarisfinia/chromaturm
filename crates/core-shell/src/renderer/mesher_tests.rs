use std::sync::Arc;

use chromaturm_core::VoxelChunk;
use lib_render_desc::{MaterialDef, SurfacePattern};

use super::*;

const TEST_MAT_SOLID: VoxelMaterialId = 1;
const TEST_MAT_NEON: VoxelMaterialId = 2;

fn test_palette() -> MaterialPalette {
    let mut palette = MaterialPalette::new();
    palette.register(TEST_MAT_SOLID, MaterialDef::fallback());
    palette.register(
        TEST_MAT_NEON,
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
    palette
}

#[test]
fn all_six_face_specs_have_outward_ccw_winding() {
    for face in &FACES {
        let v0 = Vec3f::from(face.corners[0]);
        let v1 = Vec3f::from(face.corners[1]);
        let v2 = Vec3f::from(face.corners[2]);
        let computed = v1.sub(v0).cross(v2.sub(v0));
        let expected = Vec3f::new(
            face.normal[0] as f32,
            face.normal[1] as f32,
            face.normal[2] as f32,
        );
        assert!(
            computed.sub(expected).length() < 1e-5,
            "winding mismatch for normal {:?}: got {computed:?}",
            face.normal
        );
    }
}

#[test]
fn hidden_face_culling_removes_shared_internal_faces() {
    let mut chunk = VoxelChunk::new();
    chunk.set(0, 0, 0, TEST_MAT_SOLID);
    chunk.set(1, 0, 0, TEST_MAT_SOLID);
    let mut cache = ChunkSnapshotCache::new();
    cache.insert(ChunkCoord::new(0, 0, 0), Arc::new(chunk));

    let mesh = mesh_chunk(&cache, ChunkCoord::new(0, 0, 0), &test_palette());
    assert_eq!(mesh.solid_voxels, 2);
    // 2 cubes = 12 faces total; 2 shared internal faces culled => 10 visible faces.
    assert_eq!(mesh.visible_faces, 10);
    assert_eq!(mesh.culled_faces, 2);
    assert_eq!(mesh.triangle_count(), 20);
}

#[test]
fn emissive_voxels_generate_clustered_neon_point_lights() {
    let mut chunk = VoxelChunk::new();
    chunk.set(2, 2, 2, TEST_MAT_NEON);
    chunk.set(3, 2, 2, TEST_MAT_NEON);
    let mut cache = ChunkSnapshotCache::new();
    cache.insert(ChunkCoord::new(0, 0, 0), Arc::new(chunk));

    let mesh = mesh_chunk(&cache, ChunkCoord::new(0, 0, 0), &test_palette());
    assert_eq!(mesh.emissive_lights.len(), 1);
    assert!(mesh.emissive_lights[0].intensity > 0.0);
}

#[test]
fn cutaway_mesher_hides_upper_voxels_and_caps_sliced_walls() {
    let mut chunk = VoxelChunk::new();
    chunk.set(0, 0, 0, TEST_MAT_SOLID);
    chunk.set(0, 1, 0, TEST_MAT_SOLID);
    chunk.set(0, 2, 0, TEST_MAT_SOLID);
    let mut cache = ChunkSnapshotCache::new();
    cache.insert(ChunkCoord::new(0, 0, 0), Arc::new(chunk));

    let palette = test_palette();
    let full = mesh_chunk_cutaway(&cache, ChunkCoord::new(0, 0, 0), 10, &palette);
    assert_eq!(full.solid_voxels, 3);
    assert_eq!(full.visible_faces, 14);

    let cut = mesh_chunk_cutaway(&cache, ChunkCoord::new(0, 0, 0), 1, &palette);
    assert_eq!(cut.solid_voxels, 2);
    // 2 stacked cubes have 10 visible faces including the newly exposed +Y top cap at y=1.
    assert_eq!(cut.visible_faces, 10);
}

#[test]
fn front_cutaway_z_hides_front_facade_and_caps_sliced_walls_with_unbounded_back_depth() {
    // Side wall extending from deep negative Z (-2) across chunk boundary to front facade (z = 6).
    let mut back_chunk = VoxelChunk::new();
    // z = -2 and z = -1 map to lz = 30 and lz = 31 in chunk (0, 0, -1).
    back_chunk.set(0, 1, 30, TEST_MAT_SOLID);
    back_chunk.set(0, 1, 31, TEST_MAT_SOLID);

    let mut front_chunk = VoxelChunk::new();
    for lz in 0..=6 {
        front_chunk.set(0, 1, lz, TEST_MAT_SOLID);
    }

    let mut cache = ChunkSnapshotCache::new();
    cache.insert(ChunkCoord::new(0, 0, -1), Arc::new(back_chunk));
    cache.insert(ChunkCoord::new(0, 0, 0), Arc::new(front_chunk));

    let palette = test_palette();
    // Cut off the front facade at z = 6 (keep z <= 5).
    let front_cut = mesh_chunk_with_cutaways(
        &cache,
        ChunkCoord::new(0, 0, 0),
        i32::MAX,
        Some(5),
        &palette,
    );
    assert_eq!(front_cut.solid_voxels, 6, "z=6 front wall must be culled");
    // Verify watertight +Z cap is emitted on the sliced wall at z = 5 (z_pos = 6.0).
    let has_plus_z_cap = front_cut
        .vertices
        .iter()
        .any(|v| v.normal == Vec3f::new(0.0, 0.0, 1.0) && (v.position.z - 6.0).abs() < 1e-4);
    assert!(
        has_plus_z_cap,
        "sliced wall at z=5 must emit a watertight +Z cross-section cap"
    );
    assert!(
        front_cut.vertices.iter().all(|v| v.position.z <= 6.0001),
        "no vertex may extend past the front cutaway plane"
    );

    // Deep negative-Z chunk (-2, -1) remains completely intact and unbounded toward -Z.
    let back_mesh = mesh_chunk_with_cutaways(
        &cache,
        ChunkCoord::new(0, 0, -1),
        i32::MAX,
        Some(5),
        &palette,
    );
    assert_eq!(back_mesh.solid_voxels, 2);
    assert!(
        back_mesh.vertices.iter().any(|v| v.position.z < -1.5),
        "arbitrary negative-Z back depth must remain preserved"
    );
}

#[test]
fn negative_chunk_boundary_culls_neighbor_across_origin() {
    let mut left = VoxelChunk::new();
    left.set(CHUNK_SIZE - 1, 0, 0, TEST_MAT_SOLID);
    let mut right = VoxelChunk::new();
    right.set(0, 0, 0, TEST_MAT_SOLID);
    let mut cache = ChunkSnapshotCache::new();
    let a = ChunkCoord::new(-1, 0, 0);
    let b = ChunkCoord::new(0, 0, 0);
    cache.insert(a, Arc::new(left));
    cache.insert(b, Arc::new(right));
    for coord in [a, b] {
        assert_eq!(mesh_chunk(&cache, coord, &test_palette()).visible_faces, 5);
    }
}
