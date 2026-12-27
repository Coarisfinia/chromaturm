//! Per-chunk voxel mesher with cross-chunk hidden-face culling and 4-corner vertex AO.
//!
//! Consumes strictly [`ChunkSnapshotCache`] (populated from `RenderDelta::dirty_chunks`)
//! and [`lib_render_desc::MaterialPalette`] — never reads `Simulation::voxels()` directly
//! and never imports any concrete `slice-*` crate.

use std::ops::{Add, Sub};

use chromaturm_core::{CHUNK_SIZE, ChunkCoord, VoxelMaterialId, VoxelPos};
use lib_render_desc::MaterialPalette;

use crate::render_consumer::ChunkSnapshotCache;

use super::PointLight;
use super::math::Vec3f;

/// Packed voxel face vertex produced by the chunk mesher.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VoxelVertex {
    pub position: Vec3f,
    pub normal: Vec3f,
    pub uv: [f32; 2],
    pub ao: f32,
    pub material: VoxelMaterialId,
}

/// Meshed geometry and derived emissive lights for a single `32x32x32` [`ChunkCoord`].
#[derive(Debug, Clone, Default)]
pub struct ChunkMesh {
    pub coord: ChunkCoord,
    pub vertices: Vec<VoxelVertex>,
    pub indices: Vec<u32>,
    pub solid_voxels: usize,
    pub visible_faces: usize,
    pub culled_faces: usize,
    pub emissive_lights: Vec<PointLight>,
}

impl ChunkMesh {
    pub fn triangle_count(&self) -> usize {
        self.indices.len() / 3
    }
}

struct FaceSpec {
    normal: [i32; 3],
    /// Corner offsets in `[0, 1]^3`, ordered CCW when viewed from outside along `normal`.
    corners: [[f32; 3]; 4],
    /// UV coordinates corresponding to `corners`.
    uvs: [[f32; 2]; 4],
    /// Tangent axes `(u_dir, v_dir)` in integer voxel space for 4-corner AO sampling.
    ao_axes: [([i32; 3], [i32; 3]); 4],
}

// Verified CCW winding for all 6 faces: (c1 - c0) x (c2 - c0) == normal.
const FACES: [FaceSpec; 6] = [
    // +X face
    FaceSpec {
        normal: [1, 0, 0],
        corners: [
            [1.0, 0.0, 1.0],
            [1.0, 0.0, 0.0],
            [1.0, 1.0, 0.0],
            [1.0, 1.0, 1.0],
        ],
        uvs: [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
        ao_axes: [
            ([0, -1, 0], [0, 0, 1]),
            ([0, -1, 0], [0, 0, -1]),
            ([0, 1, 0], [0, 0, -1]),
            ([0, 1, 0], [0, 0, 1]),
        ],
    },
    // -X face
    FaceSpec {
        normal: [-1, 0, 0],
        corners: [
            [0.0, 0.0, 0.0],
            [0.0, 0.0, 1.0],
            [0.0, 1.0, 1.0],
            [0.0, 1.0, 0.0],
        ],
        uvs: [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
        ao_axes: [
            ([0, -1, 0], [0, 0, -1]),
            ([0, -1, 0], [0, 0, 1]),
            ([0, 1, 0], [0, 0, 1]),
            ([0, 1, 0], [0, 0, -1]),
        ],
    },
    // +Y face (top)
    FaceSpec {
        normal: [0, 1, 0],
        corners: [
            [0.0, 1.0, 1.0],
            [1.0, 1.0, 1.0],
            [1.0, 1.0, 0.0],
            [0.0, 1.0, 0.0],
        ],
        uvs: [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
        ao_axes: [
            ([-1, 0, 0], [0, 0, 1]),
            ([1, 0, 0], [0, 0, 1]),
            ([1, 0, 0], [0, 0, -1]),
            ([-1, 0, 0], [0, 0, -1]),
        ],
    },
    // -Y face (bottom)
    FaceSpec {
        normal: [0, -1, 0],
        corners: [
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [1.0, 0.0, 1.0],
            [0.0, 0.0, 1.0],
        ],
        uvs: [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
        ao_axes: [
            ([-1, 0, 0], [0, 0, -1]),
            ([1, 0, 0], [0, 0, -1]),
            ([1, 0, 0], [0, 0, 1]),
            ([-1, 0, 0], [0, 0, 1]),
        ],
    },
    // +Z face
    FaceSpec {
        normal: [0, 0, 1],
        corners: [
            [0.0, 0.0, 1.0],
            [1.0, 0.0, 1.0],
            [1.0, 1.0, 1.0],
            [0.0, 1.0, 1.0],
        ],
        uvs: [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
        ao_axes: [
            ([-1, 0, 0], [0, -1, 0]),
            ([1, 0, 0], [0, -1, 0]),
            ([1, 0, 0], [0, 1, 0]),
            ([-1, 0, 0], [0, 1, 0]),
        ],
    },
    // -Z face
    FaceSpec {
        normal: [0, 0, -1],
        corners: [
            [1.0, 0.0, 0.0],
            [0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [1.0, 1.0, 0.0],
        ],
        uvs: [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
        ao_axes: [
            ([1, 0, 0], [0, -1, 0]),
            ([-1, 0, 0], [0, -1, 0]),
            ([-1, 0, 0], [0, 1, 0]),
            ([1, 0, 0], [0, 1, 0]),
        ],
    },
];

/// Meshes a single chunk from `chunks`, culling hidden internal faces across chunk boundaries
/// and deriving smooth neon point lights from emissive materials in `palette`.
pub fn mesh_chunk(
    chunks: &ChunkSnapshotCache,
    coord: ChunkCoord,
    palette: &MaterialPalette,
) -> ChunkMesh {
    mesh_chunk_cutaway(chunks, coord, i32::MAX, palette)
}

/// Meshes a single chunk from `chunks` while slicing off any voxel above `cutaway_y`.
///
/// Treating `y > cutaway_y` as empty guarantees sliced walls receive clean, watertight
/// top cross-section caps instead of hollow interiors.
pub fn mesh_chunk_cutaway(
    chunks: &ChunkSnapshotCache,
    coord: ChunkCoord,
    cutaway_y: i32,
    palette: &MaterialPalette,
) -> ChunkMesh {
    mesh_chunk_with_cutaways(chunks, coord, cutaway_y, None, palette)
}

/// Meshes a single chunk from `chunks` while slicing off voxels above `cutaway_y` and/or
/// in front of `front_cutaway_z` (`z > front_z` when `Some(front_z)`).
///
/// Treating culled voxels as empty guarantees clean, watertight `+Y` and `+Z` cross-section
/// caps on sliced side walls and floor slabs without ever locking or capping back-depth
/// toward `-Z`.
pub fn mesh_chunk_with_cutaways(
    chunks: &ChunkSnapshotCache,
    coord: ChunkCoord,
    cutaway_y: i32,
    front_cutaway_z: Option<i32>,
    palette: &MaterialPalette,
) -> ChunkMesh {
    let mut mesh = ChunkMesh {
        coord,
        ..ChunkMesh::default()
    };

    let Some(chunk) = chunks.chunk(coord) else {
        return mesh;
    };

    let sample = |pos: VoxelPos| -> VoxelMaterialId {
        if pos.y > cutaway_y || front_cutaway_z.is_some_and(|max_z| pos.z > max_z) {
            0
        } else {
            chunks.get(pos)
        }
    };

    let base_x = coord.x * CHUNK_SIZE as i32;
    let base_y = coord.y * CHUNK_SIZE as i32;
    let base_z = coord.z * CHUNK_SIZE as i32;

    let mut raw_emissive_voxels: Vec<(Vec3f, Vec3f, f32)> = Vec::new();

    for lz in 0..CHUNK_SIZE {
        let wz = base_z + lz as i32;
        if front_cutaway_z.is_some_and(|max_z| wz > max_z) {
            continue;
        }
        for ly in 0..CHUNK_SIZE {
            let wy = base_y + ly as i32;
            if wy > cutaway_y {
                continue;
            }
            for lx in 0..CHUNK_SIZE {
                let material = chunk.get(lx, ly, lz);
                if material == 0 {
                    continue;
                }
                mesh.solid_voxels += 1;

                let wx = base_x + lx as i32;

                let def = palette.get(material);
                let mut exposed_normal_sum = Vec3f::ZERO;
                let mut exposed_count = 0u32;

                for face in &FACES {
                    let nx = face.normal[0];
                    let ny = face.normal[1];
                    let nz = face.normal[2];
                    let neighbor = VoxelPos::new(wx + nx, wy + ny, wz + nz);

                    if sample(neighbor) != 0 {
                        mesh.culled_faces += 1;
                        continue;
                    }

                    mesh.visible_faces += 1;
                    let normal_f = Vec3f::new(nx as f32, ny as f32, nz as f32);
                    exposed_normal_sum = exposed_normal_sum.add(normal_f);
                    exposed_count += 1;

                    let base_vertex = mesh.vertices.len() as u32;
                    let mut corner_ao = [1.0_f32; 4];

                    for i in 0..4 {
                        let (t1, t2) = face.ao_axes[i];
                        let s1 = sample(VoxelPos::new(
                            wx + nx + t1[0],
                            wy + ny + t1[1],
                            wz + nz + t1[2],
                        )) != 0;
                        let s2 = sample(VoxelPos::new(
                            wx + nx + t2[0],
                            wy + ny + t2[1],
                            wz + nz + t2[2],
                        )) != 0;
                        let corner = sample(VoxelPos::new(
                            wx + nx + t1[0] + t2[0],
                            wy + ny + t1[1] + t2[1],
                            wz + nz + t1[2] + t2[2],
                        )) != 0;
                        let ao = compute_vertex_ao(s1, s2, corner);
                        corner_ao[i] = ao;

                        let c = face.corners[i];
                        mesh.vertices.push(VoxelVertex {
                            position: Vec3f::new(
                                wx as f32 + c[0],
                                wy as f32 + c[1],
                                wz as f32 + c[2],
                            ),
                            normal: normal_f,
                            uv: face.uvs[i],
                            ao,
                            material,
                        });
                    }

                    // Flip quad diagonal when needed to eliminate AO interpolation artifacts.
                    if corner_ao[0] + corner_ao[2] >= corner_ao[1] + corner_ao[3] {
                        mesh.indices.extend_from_slice(&[
                            base_vertex,
                            base_vertex + 1,
                            base_vertex + 2,
                            base_vertex,
                            base_vertex + 2,
                            base_vertex + 3,
                        ]);
                    } else {
                        mesh.indices.extend_from_slice(&[
                            base_vertex + 1,
                            base_vertex + 2,
                            base_vertex + 3,
                            base_vertex + 1,
                            base_vertex + 3,
                            base_vertex,
                        ]);
                    }
                }

                if def.is_emissive() && exposed_count > 0 {
                    let outward = exposed_normal_sum.normalize().scale(0.65);
                    let pos =
                        Vec3f::new(wx as f32 + 0.5, wy as f32 + 0.5, wz as f32 + 0.5).add(outward);
                    raw_emissive_voxels.push((
                        pos,
                        Vec3f::from(def.emissive_rgb),
                        def.emissive_strength,
                    ));
                }
            }
        }
    }

    mesh.emissive_lights = cluster_emissive_lights(&raw_emissive_voxels);
    mesh
}

#[inline]
fn compute_vertex_ao(side1: bool, side2: bool, corner: bool) -> f32 {
    if side1 && side2 {
        0.34
    } else {
        let occluded = u8::from(side1) + u8::from(side2) + u8::from(corner);
        match occluded {
            0 => 1.0,
            1 => 0.78,
            2 => 0.56,
            _ => 0.36,
        }
    }
}

/// Groups nearby emissive voxels of similar color into smooth neon area-light representatives
/// so neon strips illuminate surrounding wet concrete without per-voxel O(N) shading overhead.
fn cluster_emissive_lights(emitters: &[(Vec3f, Vec3f, f32)]) -> Vec<PointLight> {
    struct Cluster {
        pos_sum: Vec3f,
        color: Vec3f,
        strength_sum: f32,
        count: usize,
    }

    const MERGE_RADIUS_SQ: f32 = 3.2 * 3.2;
    let mut clusters: Vec<Cluster> = Vec::new();

    for &(pos, color, strength) in emitters {
        let mut merged = false;
        for c in &mut clusters {
            let centroid = c.pos_sum.scale(1.0 / c.count as f32);
            let same_color = c.color.sub(color).length_sq() < 0.05;
            if same_color && centroid.sub(pos).length_sq() <= MERGE_RADIUS_SQ {
                c.pos_sum = c.pos_sum.add(pos);
                c.strength_sum += strength;
                c.count += 1;
                merged = true;
                break;
            }
        }
        if !merged {
            clusters.push(Cluster {
                pos_sum: pos,
                color,
                strength_sum: strength,
                count: 1,
            });
        }
    }

    clusters
        .into_iter()
        .map(|c| {
            let centroid = c.pos_sum.scale(1.0 / c.count as f32);
            let avg_strength = c.strength_sum / c.count as f32;
            let strip_boost = 1.0 + (c.count as f32).ln().max(0.0) * 0.55;
            PointLight {
                position: centroid,
                color: c.color,
                intensity: avg_strength * 0.85 * strip_boost,
                radius: 6.5 + (c.count as f32).sqrt() * 1.4,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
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
}
