//! Pure geometric primitive mesh emitters (`Box`, `Wedge`, `Cylinder`, `Capsule`, `TaperedPrism`)
//! for procedural pawn rigs and blocky voxel assemblies.

use std::f32::consts::TAU;
use std::ops::Add;

use chromaturm_core::VoxelMaterialId;
use lib_render_desc::{PrimitiveDesc, PrimitiveShape};

use super::super::PointLight;
use super::super::entities::DynamicVoxelMesh;
use super::super::math::Vec3f;
use super::super::mesher::VoxelVertex;

/// Emits one axis-aligned blocky voxel box `[min, max]` with CCW outward-facing quads.
pub fn push_voxel_box(
    mesh: &mut DynamicVoxelMesh,
    min: Vec3f,
    max: Vec3f,
    material: VoxelMaterialId,
) {
    push_voxel_box_tinted(mesh, min, max, material, 0);
}

/// Emits one axis-aligned blocky voxel box with an optional packed sRGB vertex tint.
pub fn push_voxel_box_tinted(
    mesh: &mut DynamicVoxelMesh,
    min: Vec3f,
    max: Vec3f,
    material: VoxelMaterialId,
    tint_packed: u32,
) {
    let lo = Vec3f::new(min.x.min(max.x), min.y.min(max.y), min.z.min(max.z));
    let hi = Vec3f::new(min.x.max(max.x), min.y.max(max.y), min.z.max(max.z));
    let (min, max) = (lo, hi);
    struct BoxFace {
        normal: [f32; 3],
        corners: [[f32; 3]; 4],
        aos: [f32; 4],
    }

    let faces = [
        BoxFace {
            normal: [1.0, 0.0, 0.0],
            corners: [
                [max.x, min.y, max.z],
                [max.x, min.y, min.z],
                [max.x, max.y, min.z],
                [max.x, max.y, max.z],
            ],
            aos: [0.78, 0.78, 1.0, 1.0],
        },
        BoxFace {
            normal: [-1.0, 0.0, 0.0],
            corners: [
                [min.x, min.y, min.z],
                [min.x, min.y, max.z],
                [min.x, max.y, max.z],
                [min.x, max.y, min.z],
            ],
            aos: [0.78, 0.78, 1.0, 1.0],
        },
        BoxFace {
            normal: [0.0, 1.0, 0.0],
            corners: [
                [min.x, max.y, max.z],
                [max.x, max.y, max.z],
                [max.x, max.y, min.z],
                [min.x, max.y, min.z],
            ],
            aos: [1.0, 1.0, 1.0, 1.0],
        },
        BoxFace {
            normal: [0.0, -1.0, 0.0],
            corners: [
                [min.x, min.y, min.z],
                [max.x, min.y, min.z],
                [max.x, min.y, max.z],
                [min.x, min.y, max.z],
            ],
            aos: [0.65, 0.65, 0.65, 0.65],
        },
        BoxFace {
            normal: [0.0, 0.0, 1.0],
            corners: [
                [min.x, min.y, max.z],
                [max.x, min.y, max.z],
                [max.x, max.y, max.z],
                [min.x, max.y, max.z],
            ],
            aos: [0.78, 0.78, 1.0, 1.0],
        },
        BoxFace {
            normal: [0.0, 0.0, -1.0],
            corners: [
                [max.x, min.y, min.z],
                [min.x, min.y, min.z],
                [min.x, max.y, min.z],
                [max.x, max.y, min.z],
            ],
            aos: [0.78, 0.78, 1.0, 1.0],
        },
    ];

    const UVS: [[f32; 2]; 4] = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];

    for face in faces {
        let base_idx = mesh.vertices.len() as u32;
        let normal_v = Vec3f::from(face.normal);
        for i in 0..4 {
            mesh.vertices.push(VoxelVertex {
                position: Vec3f::from(face.corners[i]),
                normal: normal_v,
                uv: UVS[i],
                ao: face.aos[i],
                material,
                tint_packed,
            });
        }
        mesh.indices.extend_from_slice(&[
            base_idx,
            base_idx + 1,
            base_idx + 2,
            base_idx,
            base_idx + 2,
            base_idx + 3,
        ]);
    }
}

/// Emits one [`PrimitiveDesc`] anchored at `anchor_origin`.
pub fn push_primitive_desc(
    mesh: &mut DynamicVoxelMesh,
    anchor_origin: Vec3f,
    prim: &PrimitiveDesc,
) {
    let center = anchor_origin.add(Vec3f::from(prim.local_offset));
    push_oriented_primitive(
        mesh,
        center,
        prim.scale,
        prim.rotation_euler,
        prim.shape,
        prim.material,
    );
    if let Some(rgb) = prim.emissive_tint
        && mesh.lights.len() < 48
    {
        mesh.lights.push(PointLight {
            position: center.add(Vec3f::new(0.0, 0.0, 0.18)),
            color: Vec3f::from(rgb),
            intensity: 0.65,
            radius: 2.2,
        });
    }
}

pub(super) fn push_oriented_primitive(
    mesh: &mut DynamicVoxelMesh,
    center: Vec3f,
    scale: [f32; 3],
    euler: [f32; 3],
    shape: PrimitiveShape,
    material: VoxelMaterialId,
) {
    push_oriented_primitive_tinted(mesh, center, scale, euler, shape, material, 0);
}

pub(super) fn push_oriented_primitive_tinted(
    mesh: &mut DynamicVoxelMesh,
    center: Vec3f,
    scale: [f32; 3],
    euler: [f32; 3],
    shape: PrimitiveShape,
    material: VoxelMaterialId,
    tint_packed: u32,
) {
    let hx = (scale[0] * 0.5).max(0.002);
    let hy = (scale[1] * 0.5).max(0.002);
    let hz = (scale[2] * 0.5).max(0.002);
    let xform = |x: f32, y: f32, z: f32| center.add(rotate_euler(Vec3f::new(x, y, z), euler));

    match shape {
        PrimitiveShape::Box => {
            if euler[0].abs() < 1e-4 && euler[1].abs() < 1e-4 && euler[2].abs() < 1e-4 {
                push_voxel_box_tinted(
                    mesh,
                    Vec3f::new(center.x - hx, center.y - hy, center.z - hz),
                    Vec3f::new(center.x + hx, center.y + hy, center.z + hz),
                    material,
                    tint_packed,
                );
                return;
            }
            push_frustum(mesh, &xform, hx, hy, hz, 1.0, material, tint_packed);
        }
        PrimitiveShape::TaperedPrism => {
            push_frustum(mesh, &xform, hx, hy, hz, 0.55, material, tint_packed);
        }
        PrimitiveShape::Wedge => {
            let b0 = xform(-hx, -hy, 0.0);
            let b1 = xform(hx, -hy, 0.0);
            let t0 = xform(-hx, hy, -hz);
            let t1 = xform(hx, hy, -hz);
            let t2 = xform(hx, hy, hz);
            let t3 = xform(-hx, hy, hz);
            push_quad(mesh, t3, t2, t1, t0, material, tint_packed);
            push_quad(mesh, b0, b1, t2, t3, material, tint_packed);
            push_quad(mesh, b1, b0, t0, t1, material, tint_packed);
            push_tri(mesh, b0, t3, t0, material, tint_packed);
            push_tri(mesh, b1, t1, t2, material, tint_packed);
        }
        PrimitiveShape::Cylinder | PrimitiveShape::Capsule => {
            let sides = 6usize;
            let body_hy = if shape == PrimitiveShape::Capsule {
                hy * 0.65
            } else {
                hy
            };
            let top_apex = xform(0.0, hy, 0.0);
            let bot_apex = xform(0.0, -hy, 0.0);
            for i in 0..sides {
                let a0 = (i as f32 / sides as f32) * TAU;
                let a1 = ((i + 1) as f32 / sides as f32) * TAU;
                let (s0, c0) = a0.sin_cos();
                let (s1, c1) = a1.sin_cos();
                let bl = xform(c0 * hx, -body_hy, s0 * hz);
                let br = xform(c1 * hx, -body_hy, s1 * hz);
                let tr = xform(c1 * hx, body_hy, s1 * hz);
                let tl = xform(c0 * hx, body_hy, s0 * hz);
                push_quad(mesh, br, bl, tl, tr, material, tint_packed);
                push_tri(mesh, tr, tl, top_apex, material, tint_packed);
                push_tri(mesh, bl, br, bot_apex, material, tint_packed);
            }
        }
    }
}

fn rotate_euler(v: Vec3f, euler: [f32; 3]) -> Vec3f {
    let (rx, ry, rz) = (euler[0], euler[1], euler[2]);
    let (sx, cx) = rx.sin_cos();
    let (sy, cy) = ry.sin_cos();
    let (sz, cz) = rz.sin_cos();

    let p1 = Vec3f::new(v.x, v.y * cx - v.z * sx, v.y * sx + v.z * cx);
    let p2 = Vec3f::new(p1.x * cy + p1.z * sy, p1.y, -p1.x * sy + p1.z * cy);
    Vec3f::new(p2.x * cz - p2.y * sz, p2.x * sz + p2.y * cz, p2.z)
}

fn push_tri(
    mesh: &mut DynamicVoxelMesh,
    a: Vec3f,
    b: Vec3f,
    c: Vec3f,
    material: VoxelMaterialId,
    tint_packed: u32,
) {
    let ab = Vec3f::new(b.x - a.x, b.y - a.y, b.z - a.z);
    let ac = Vec3f::new(c.x - a.x, c.y - a.y, c.z - a.z);
    let normal = ab.cross(ac).normalize();
    let base = mesh.vertices.len() as u32;
    let uvs = [[0.0, 0.0], [1.0, 0.0], [0.5, 1.0]];
    for (i, pos) in [a, b, c].into_iter().enumerate() {
        mesh.vertices.push(VoxelVertex {
            position: pos,
            normal,
            uv: uvs[i],
            ao: 0.92,
            material,
            tint_packed,
        });
    }
    mesh.indices.extend_from_slice(&[base, base + 1, base + 2]);
}

fn push_quad(
    mesh: &mut DynamicVoxelMesh,
    a: Vec3f,
    b: Vec3f,
    c: Vec3f,
    d: Vec3f,
    material: VoxelMaterialId,
    tint_packed: u32,
) {
    push_tri(mesh, a, b, c, material, tint_packed);
    push_tri(mesh, a, c, d, material, tint_packed);
}

#[allow(clippy::too_many_arguments)]
fn push_frustum(
    mesh: &mut DynamicVoxelMesh,
    xform: &dyn Fn(f32, f32, f32) -> Vec3f,
    hx: f32,
    hy: f32,
    hz: f32,
    top_scale: f32,
    material: VoxelMaterialId,
    tint_packed: u32,
) {
    let thx = hx * top_scale;
    let thz = hz * top_scale;
    let b0 = xform(-hx, -hy, -hz);
    let b1 = xform(hx, -hy, -hz);
    let b2 = xform(hx, -hy, hz);
    let b3 = xform(-hx, -hy, hz);
    let t0 = xform(-thx, hy, -thz);
    let t1 = xform(thx, hy, -thz);
    let t2 = xform(thx, hy, thz);
    let t3 = xform(-thx, hy, thz);
    push_quad(mesh, b3, b2, t2, t3, material, tint_packed);
    push_quad(mesh, b1, b0, t0, t1, material, tint_packed);
    push_quad(mesh, b2, b1, t1, t2, material, tint_packed);
    push_quad(mesh, b0, b3, t3, t0, material, tint_packed);
    push_quad(mesh, t3, t2, t1, t0, material, tint_packed);
    push_quad(mesh, b0, b1, b2, b3, material, tint_packed);
}
