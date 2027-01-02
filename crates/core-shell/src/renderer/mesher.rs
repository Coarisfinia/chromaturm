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
    /// Optional packed sRGB tint (`r | g<<8 | b<<16 | mode<<24`: `0`=none, `1`=albedo, `2`=emissive).
    pub tint_packed: u32,
}

/// Packs an sRGB `[u8; 3]` color override into [`VoxelVertex::tint_packed`].
pub const fn pack_vertex_tint(rgb: [u8; 3], emissive: bool) -> u32 {
    let mode: u32 = if emissive { 2 } else { 1 };
    (rgb[0] as u32) | ((rgb[1] as u32) << 8) | ((rgb[2] as u32) << 16) | (mode << 24)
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

    let base_x = coord.x * CHUNK_SIZE as i32;
    let base_y = coord.y * CHUNK_SIZE as i32;
    let base_z = coord.z * CHUNK_SIZE as i32;

    // Most face and AO probes stay inside this chunk. Only boundary samples
    // need a world-coordinate lookup in the shared chunk map.
    let sample = |pos: VoxelPos| -> VoxelMaterialId {
        if pos.y > cutaway_y || front_cutaway_z.is_some_and(|max_z| pos.z > max_z) {
            return 0;
        }
        let x = pos.x.wrapping_sub(base_x) as usize;
        let y = pos.y.wrapping_sub(base_y) as usize;
        let z = pos.z.wrapping_sub(base_z) as usize;
        if x < CHUNK_SIZE && y < CHUNK_SIZE && z < CHUNK_SIZE {
            chunk.get(x, y, z)
        } else {
            chunks.get(pos)
        }
    };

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
                let is_transparent = def.is_transparent();
                let mut exposed_normal_sum = Vec3f::ZERO;
                let mut exposed_count = 0u32;

                for face in &FACES {
                    let nx = face.normal[0];
                    let ny = face.normal[1];
                    let nz = face.normal[2];
                    let neighbor = VoxelPos::new(wx + nx, wy + ny, wz + nz);

                    let neighbor_mat = sample(neighbor);
                    let neighbor_occludes = neighbor_mat != 0
                        && (!palette.get(neighbor_mat).is_transparent()
                            || (is_transparent && neighbor_mat == material));
                    if neighbor_occludes {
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
                            tint_packed: 0,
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
#[path = "mesher_tests.rs"]
mod tests;
