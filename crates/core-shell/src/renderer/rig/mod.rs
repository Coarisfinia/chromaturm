//! Unified stat-driven procedural pawn rig & OLED holo-faceplate mesh builder.
//!
//! Renders every pawn from the exact same instanced primitive rig across all zoom levels
//! (`SideMacro` through `SideRoom`), with optional 1-line sub-pixel leaf-socket culling
//! for fingers/toes at extreme macro zoom. Works identically on both `WgpuBackend` and
//! `SoftwareRenderer` via [`DynamicVoxelMesh`].

mod primitives;

pub use primitives::{push_primitive_desc, push_voxel_box};

use std::ops::Add;

use chromaturm_core::VoxelMaterialId;
use lib_render_desc::{
    EffectMaterials, ExpressionVisual, FaceplateMood, HoloFaceplateState, PawnRigSnapshot,
    PrimitiveShape, SocketId, VoxelPrefab, default_socket_layout,
};

use super::PointLight;
use super::entities::DynamicVoxelMesh;
use super::math::Vec3f;

use self::primitives::push_oriented_primitive;

/// Camera distance threshold beyond which tiny sub-pixel leaf digits (fingers/toes) are culled.
pub const MACRO_LEAF_DIGIT_CULL_DISTANCE: f32 = 24.0;

/// Telemetry returned by [`append_procedural_pawn_rig`] for deterministic verification & tests.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RigEmitStats {
    pub sockets_emitted: Vec<SocketId>,
    pub attachments_emitted: usize,
    pub primitive_count: usize,
    pub faceplate_emitted: bool,
    pub leaf_digits_culled: usize,
}

/// Slice-agnostic material ID bindings resolved from the active prefab & palette effects.
#[derive(Debug, Clone, Copy)]
struct RigMaterialBindings {
    body_primary: VoxelMaterialId,
    limb_secondary: VoxelMaterialId,
    visor_neutral: VoxelMaterialId,
    visor_caffeinated: VoxelMaterialId,
    visor_damaged: VoxelMaterialId,
    visor_alert: VoxelMaterialId,
    led_bright: VoxelMaterialId,
    dermal_sheen: VoxelMaterialId,
}

impl RigMaterialBindings {
    fn from_prefab(prefab: &VoxelPrefab, effects: EffectMaterials) -> Self {
        let visor = prefab.visor_table.unwrap_or_default();
        let limb_secondary = prefab
            .boxes
            .first()
            .and_then(|b| match b.material {
                lib_render_desc::BoxMaterial::Fixed(id) => Some(id),
                _ => None,
            })
            .unwrap_or(1);
        let body_primary = prefab
            .boxes
            .get(2)
            .and_then(|b| match b.material {
                lib_render_desc::BoxMaterial::Fixed(id) => Some(id),
                _ => None,
            })
            .unwrap_or(2);
        Self {
            body_primary,
            limb_secondary,
            visor_neutral: visor.neutral.material.max(1),
            visor_caffeinated: visor.caffeinated.material.max(1),
            visor_damaged: visor.exhausted.material.max(1),
            visor_alert: visor.annoyed.material.max(1),
            led_bright: effects.spark_core,
            dermal_sheen: visor.neutral.material.max(1),
        }
    }
}

/// Emits a complete procedural pawn rig + OLED holo-faceplate + 3-tier dynamic socket
/// attachments into `mesh` at world position `base`.
pub fn append_procedural_pawn_rig(
    mesh: &mut DynamicVoxelMesh,
    base: Vec3f,
    rig: &PawnRigSnapshot,
    expression: ExpressionVisual,
    prefab: &VoxelPrefab,
    effects: EffectMaterials,
    cull_leaf_digits: bool,
) -> RigEmitStats {
    let mats = RigMaterialBindings::from_prefab(prefab, effects);
    let mut stats = RigEmitStats::default();
    let has_nanomesh = rig.global_dermal_offset > 1e-4;

    for socket in SocketId::ALL {
        if !rig.is_socket_present(socket) {
            continue;
        }
        // Optional 1-line sub-pixel leaf-socket culling for fingers/toes at extreme macro zoom.
        if cull_leaf_digits && socket.is_leaf_digit() {
            stats.leaf_digits_culled += 1;
            continue;
        }
        if rig.socket_base_replaced(socket) {
            continue;
        }

        if socket == SocketId::HoloFaceplate {
            append_holo_faceplate(mesh, base, rig, expression, mats, &mut stats);
            stats.sockets_emitted.push(socket);
            stats.faceplate_emitted = true;
            continue;
        }
        // Option 2B: OLED faceplate covers front facial features; skip organic nose/mouth boxes
        // while the faceplate is intact so the glowing visor stays clean and readable.
        if matches!(socket, SocketId::Nose | SocketId::Mouth) && rig.faceplate.intact {
            continue;
        }

        let layout = default_socket_layout(socket);
        let origin = base.add(Vec3f::from(layout.origin));
        let mut half = Vec3f::from(layout.half_extents);
        if socket.wears_outerwear() {
            let pad = rig.global_outerwear_offset.clamp(0.0, 0.05) * 0.65;
            half = Vec3f::new(half.x + pad, half.y, half.z + pad);
        }

        let hp_ratio = rig.socket_hp_ratio(socket);
        let mat = match socket {
            SocketId::Torso
            | SocketId::Head
            | SocketId::LeftEar
            | SocketId::RightEar
            | SocketId::LeftFoot
            | SocketId::RightFoot => mats.body_primary,
            _ => mats.limb_secondary,
        };

        push_voxel_box(
            mesh,
            Vec3f::new(origin.x - half.x, origin.y - half.y, origin.z - half.z),
            Vec3f::new(origin.x + half.x, origin.y + half.y, origin.z + half.z),
            mat,
        );
        stats.sockets_emitted.push(socket);
        stats.primitive_count += 1;

        if socket == SocketId::Torso {
            let collar_mat = resolve_faceplate_visor_material(&rig.faceplate, expression, mats);
            push_voxel_box(
                mesh,
                Vec3f::new(
                    origin.x - half.x * 0.92,
                    origin.y + half.y - 0.08,
                    origin.z - half.z - 0.015,
                ),
                Vec3f::new(
                    origin.x + half.x * 0.92,
                    origin.y + half.y,
                    origin.z + half.z + 0.015,
                ),
                collar_mat,
            );
            stats.primitive_count += 1;
        }
        if has_nanomesh && matches!(socket, SocketId::LeftArm | SocketId::RightArm) {
            let band_y = origin.y - half.y * 0.25;
            push_voxel_box(
                mesh,
                Vec3f::new(
                    origin.x - half.x - 0.01,
                    band_y - 0.025,
                    origin.z - half.z - 0.01,
                ),
                Vec3f::new(
                    origin.x + half.x + 0.01,
                    band_y + 0.025,
                    origin.z + half.z + 0.01,
                ),
                mats.dermal_sheen,
            );
            stats.primitive_count += 1;
        }

        if hp_ratio < 0.99 && !socket.is_leaf_digit() {
            let dmg_mat = if hp_ratio < 0.4 {
                mats.visor_alert
            } else {
                mats.visor_damaged
            };
            push_voxel_box(
                mesh,
                Vec3f::new(
                    origin.x - half.x - 0.012,
                    origin.y - 0.022,
                    origin.z - half.z - 0.012,
                ),
                Vec3f::new(
                    origin.x + half.x + 0.012,
                    origin.y + 0.022,
                    origin.z + half.z + 0.012,
                ),
                dmg_mat,
            );
            stats.primitive_count += 1;
        }
    }

    for att in &rig.attachments {
        if !rig.is_socket_present(att.socket) {
            continue;
        }
        let anchor_origin = base.add(Vec3f::from(rig.attachment_pawn_origin(att)));
        for prim in &att.primitives {
            push_primitive_desc(mesh, anchor_origin, prim);
            stats.primitive_count += 1;
        }
        stats.attachments_emitted += 1;
    }

    let show_alert = matches!(
        expression,
        ExpressionVisual::Annoyed | ExpressionVisual::CyberpsychosisTwitch
    ) || matches!(
        rig.faceplate.mood,
        FaceplateMood::Annoyed | FaceplateMood::Glitch
    );
    if show_alert && rig.is_socket_present(SocketId::Head) {
        push_voxel_box(
            mesh,
            base.add(Vec3f::new(-0.06, 1.92, -0.06)),
            base.add(Vec3f::new(0.06, 2.04, 0.06)),
            mats.visor_alert,
        );
        push_voxel_box(
            mesh,
            base.add(Vec3f::new(-0.06, 2.10, -0.06)),
            base.add(Vec3f::new(0.06, 2.38, 0.06)),
            mats.visor_alert,
        );
        stats.primitive_count += 2;
    }

    stats
}

fn resolve_faceplate_visor_material(
    fp: &HoloFaceplateState,
    expression: ExpressionVisual,
    mats: RigMaterialBindings,
) -> VoxelMaterialId {
    if !fp.intact {
        return mats.body_primary;
    }
    if fp.is_damaged() {
        return mats.visor_damaged;
    }
    match expression {
        ExpressionVisual::Annoyed | ExpressionVisual::CyberpsychosisTwitch => mats.visor_alert,
        ExpressionVisual::Caffeinated => mats.visor_caffeinated,
        ExpressionVisual::Exhausted => mats.visor_damaged,
        ExpressionVisual::Happy | ExpressionVisual::Neutral => match fp.mood {
            FaceplateMood::Caffeinated => mats.visor_caffeinated,
            FaceplateMood::Annoyed | FaceplateMood::Glitch => mats.visor_alert,
            FaceplateMood::Exhausted => mats.visor_damaged,
            FaceplateMood::Happy | FaceplateMood::Neutral => mats.visor_neutral,
        },
    }
}

/// Renders the glowing OLED / Holo-Faceplate (Option 2B ONLY — zero organic eyes) with
/// expressive geometric LED eye-bars, mood-driven mouth curve, damage crack, and glitch scanline.
fn append_holo_faceplate(
    mesh: &mut DynamicVoxelMesh,
    base: Vec3f,
    rig: &PawnRigSnapshot,
    expression: ExpressionVisual,
    mats: RigMaterialBindings,
    stats: &mut RigEmitStats,
) {
    let fp = &rig.faceplate;
    let layout = default_socket_layout(SocketId::HoloFaceplate);
    let center = base.add(Vec3f::from(layout.origin));
    let visor_mat = resolve_faceplate_visor_material(fp, expression, mats);

    push_voxel_box(
        mesh,
        Vec3f::new(center.x - 0.21, center.y - 0.125, center.z - 0.045),
        Vec3f::new(center.x + 0.21, center.y + 0.125, center.z + 0.015),
        mats.body_primary,
    );
    push_voxel_box(
        mesh,
        Vec3f::new(center.x - 0.185, center.y - 0.10, center.z + 0.005),
        Vec3f::new(center.x + 0.185, center.y + 0.10, center.z + 0.035),
        visor_mat,
    );
    stats.primitive_count += 2;

    if fp.intact {
        let led_z0 = center.z + 0.034;
        let led_z1 = center.z + 0.050;
        let glitch_shift = if fp.is_glitching() { 0.028 } else { 0.0 };
        let eye_h = if fp.is_caffeinated() || expression == ExpressionVisual::Caffeinated {
            0.034
        } else if matches!(expression, ExpressionVisual::Exhausted)
            || fp.mood == FaceplateMood::Exhausted
        {
            0.012
        } else {
            0.022
        };

        let is_annoyed = matches!(
            expression,
            ExpressionVisual::Annoyed | ExpressionVisual::CyberpsychosisTwitch
        ) || matches!(fp.mood, FaceplateMood::Annoyed | FaceplateMood::Glitch);
        let eye_y = center.y + 0.030;
        if is_annoyed {
            push_oriented_primitive(
                mesh,
                Vec3f::new(center.x - 0.075 + glitch_shift, eye_y, led_z0 + 0.008),
                [0.075, eye_h * 1.2, 0.018],
                [0.0, 0.0, -0.28],
                PrimitiveShape::Wedge,
                mats.led_bright,
            );
            push_oriented_primitive(
                mesh,
                Vec3f::new(center.x + 0.075 - glitch_shift, eye_y, led_z0 + 0.008),
                [0.075, eye_h * 1.2, 0.018],
                [0.0, 0.0, 0.28],
                PrimitiveShape::Wedge,
                mats.led_bright,
            );
        } else {
            push_voxel_box(
                mesh,
                Vec3f::new(center.x - 0.115 + glitch_shift, eye_y - eye_h, led_z0),
                Vec3f::new(center.x - 0.035 + glitch_shift, eye_y + eye_h, led_z1),
                mats.led_bright,
            );
            push_voxel_box(
                mesh,
                Vec3f::new(center.x + 0.035, eye_y - eye_h, led_z0),
                Vec3f::new(center.x + 0.115, eye_y + eye_h, led_z1),
                mats.led_bright,
            );
        }
        stats.primitive_count += 2;

        let curve = if is_annoyed { -0.8 } else { fp.mouth_curve() };
        let mouth_y = center.y - 0.048;
        let corner_dy = curve * 0.022;
        push_voxel_box(
            mesh,
            Vec3f::new(center.x - 0.055, mouth_y - 0.010, led_z0),
            Vec3f::new(center.x + 0.055, mouth_y + 0.010, led_z1),
            mats.led_bright,
        );
        if corner_dy.abs() > 0.005 {
            push_voxel_box(
                mesh,
                Vec3f::new(center.x - 0.095, mouth_y + corner_dy - 0.010, led_z0),
                Vec3f::new(center.x - 0.055, mouth_y + corner_dy + 0.010, led_z1),
                mats.led_bright,
            );
            push_voxel_box(
                mesh,
                Vec3f::new(center.x + 0.055, mouth_y + corner_dy - 0.010, led_z0),
                Vec3f::new(center.x + 0.095, mouth_y + corner_dy + 0.010, led_z1),
                mats.led_bright,
            );
            stats.primitive_count += 2;
        }
        stats.primitive_count += 1;

        if fp.is_damaged() {
            push_oriented_primitive(
                mesh,
                Vec3f::new(center.x + 0.03, center.y + 0.005, led_z1 + 0.004),
                [0.024, 0.21, 0.016],
                [0.0, 0.0, 0.55],
                PrimitiveShape::Box,
                mats.body_primary,
            );
            stats.primitive_count += 1;
        }

        if fp.is_glitching() {
            push_voxel_box(
                mesh,
                Vec3f::new(center.x - 0.17, center.y - 0.012, led_z1 + 0.002),
                Vec3f::new(center.x + 0.19, center.y + 0.006, led_z1 + 0.014),
                mats.visor_alert,
            );
            stats.primitive_count += 1;
        }

        if mesh.lights.len() < 48 {
            mesh.lights.push(PointLight {
                position: Vec3f::new(center.x, center.y + 0.06, center.z + 0.36),
                color: Vec3f::from(fp.visor_rgb()),
                intensity: if fp.is_caffeinated() { 1.35 } else { 1.05 },
                radius: 4.0,
            });
        }
    }
}

#[cfg(test)]
mod tests;
