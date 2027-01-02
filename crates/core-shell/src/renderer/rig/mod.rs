//! Unified stat-driven procedural pawn rig & OLED holo-faceplate mesh builder.
//!
//! Renders every pawn from the exact same instanced primitive rig across all zoom levels
//! (`SideMacro` through `SideRoom`), with optional 1-line sub-pixel leaf-socket culling
//! for fingers/toes at extreme macro zoom. Works identically on both `WgpuBackend` and
//! `SoftwareRenderer` via [`DynamicVoxelMesh`].

mod faceplate;
mod glyphs;
mod primitives;
mod silhouette;

pub use primitives::{push_primitive_desc, push_voxel_box, push_voxel_box_tinted};

use std::ops::Add;

use chromaturm_core::VoxelMaterialId;
use lib_render_desc::{
    EffectMaterials, ExpressionVisual, FaceplateMood, PawnRigSnapshot, PostureStyle, SocketId,
    VoxelPrefab, default_socket_layout,
};

use super::entities::DynamicVoxelMesh;
use super::math::Vec3f;
use super::mesher::pack_vertex_tint;

use self::faceplate::{append_holo_faceplate, resolve_faceplate_visor_material};
use self::silhouette::append_silhouette_geometry;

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
pub(super) struct RigMaterialBindings {
    pub(super) body_primary: VoxelMaterialId,
    pub(super) limb_secondary: VoxelMaterialId,
    pub(super) visor_neutral: VoxelMaterialId,
    pub(super) visor_caffeinated: VoxelMaterialId,
    pub(super) visor_damaged: VoxelMaterialId,
    pub(super) visor_alert: VoxelMaterialId,
    pub(super) led_bright: VoxelMaterialId,
    pub(super) dermal_sheen: VoxelMaterialId,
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
/// attachments + silhouette & 3-color palette into `mesh` at world position `base`.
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
    let sil = rig.silhouette.clamped();
    let (posture_h, posture_w, head_shift) = match sil.posture {
        PostureStyle::Standard => (1.0_f32, 1.0_f32, Vec3f::ZERO),
        PostureStyle::SlouchedNetrunner => (0.96, 0.96, Vec3f::new(0.0, -0.05, 0.06)),
        PostureStyle::BroadBruiser => (1.04, 1.14, Vec3f::new(0.0, 0.02, 0.0)),
        PostureStyle::WiryRunner => (1.02, 0.88, Vec3f::ZERO),
    };
    let height_scale = (sil.height_scale * posture_h).clamp(0.88, 1.14);
    let shoulder_scale = (sil.shoulder_scale * posture_w).clamp(0.82, 1.24);
    let primary_tint = rig
        .palette
        .map_or(0, |p| pack_vertex_tint(p.primary, false));
    let secondary_tint = rig
        .palette
        .map_or(0, |p| pack_vertex_tint(p.secondary, false));
    let accent_emissive = rig.palette.map_or(0, |p| pack_vertex_tint(p.accent, true));

    for socket in SocketId::ALL {
        if !rig.is_socket_present(socket) {
            continue;
        }
        if cull_leaf_digits && socket.is_leaf_digit() {
            stats.leaf_digits_culled += 1;
            continue;
        }
        if rig.socket_base_replaced(socket) {
            continue;
        }

        if socket == SocketId::HoloFaceplate {
            append_holo_faceplate(
                mesh,
                base,
                rig,
                expression,
                mats,
                height_scale,
                head_shift,
                &mut stats,
            );
            stats.sockets_emitted.push(socket);
            stats.faceplate_emitted = true;
            continue;
        }
        if matches!(socket, SocketId::Nose | SocketId::Mouth) && rig.faceplate.intact {
            continue;
        }

        let layout = default_socket_layout(socket);
        let is_head_group = matches!(
            socket,
            SocketId::Head
                | SocketId::LeftEar
                | SocketId::RightEar
                | SocketId::Nose
                | SocketId::Mouth
        );
        let mut origin = Vec3f::new(
            base.x
                + layout.origin[0]
                    * if socket == SocketId::LeftArm || socket == SocketId::RightArm {
                        shoulder_scale
                    } else {
                        1.0
                    },
            base.y + layout.origin[1] * height_scale,
            base.z + layout.origin[2],
        );
        if is_head_group {
            origin = origin.add(head_shift);
        }
        let mut half = Vec3f::new(
            layout.half_extents[0]
                * if socket == SocketId::Torso {
                    shoulder_scale
                } else {
                    1.0
                },
            layout.half_extents[1] * height_scale,
            layout.half_extents[2],
        );
        if socket.wears_outerwear() {
            let pad = rig.global_outerwear_offset.clamp(0.0, 0.05) * 0.65;
            half = Vec3f::new(half.x + pad, half.y, half.z + pad);
        }

        let hp_ratio = rig.socket_hp_ratio(socket);
        let (mat, tint) = match socket {
            SocketId::Torso
            | SocketId::Head
            | SocketId::LeftEar
            | SocketId::RightEar
            | SocketId::LeftFoot
            | SocketId::RightFoot => (mats.body_primary, primary_tint),
            _ => (mats.limb_secondary, secondary_tint),
        };

        push_voxel_box_tinted(
            mesh,
            Vec3f::new(origin.x - half.x, origin.y - half.y, origin.z - half.z),
            Vec3f::new(origin.x + half.x, origin.y + half.y, origin.z + half.z),
            mat,
            tint,
        );
        stats.sockets_emitted.push(socket);
        stats.primitive_count += 1;

        if socket == SocketId::Torso {
            let collar_mat = resolve_faceplate_visor_material(&rig.faceplate, expression, mats);
            push_voxel_box_tinted(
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
                accent_emissive,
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

    append_silhouette_geometry(
        mesh,
        base,
        rig,
        mats,
        height_scale,
        shoulder_scale,
        head_shift,
        &mut stats,
    );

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
        let top_y = 1.92 * height_scale;
        push_voxel_box(
            mesh,
            base.add(Vec3f::new(-0.06, top_y, -0.06)),
            base.add(Vec3f::new(0.06, top_y + 0.12, 0.06)),
            mats.visor_alert,
        );
        push_voxel_box(
            mesh,
            base.add(Vec3f::new(-0.06, top_y + 0.18, -0.06)),
            base.add(Vec3f::new(0.06, top_y + 0.46, 0.06)),
            mats.visor_alert,
        );
        stats.primitive_count += 2;
    }

    stats
}

#[cfg(test)]
mod tests;
