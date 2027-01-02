//! Silhouette-first headgear, outerwear, and visible gear / `#31` jury-rig geometry
//! emitted onto the unified procedural pawn rig for tower-zoom readability.

use lib_render_desc::{
    HeadgearStyle, OuterwearStyle, PawnRigSnapshot, PrimitiveShape,
    SILHOUETTE_GEAR_BACKPACK_POUCHES, SILHOUETTE_GEAR_JURY_RIG_PROSTHETIC,
    SILHOUETTE_GEAR_NETRUNNER_DECK, SILHOUETTE_GEAR_SLUNG_RIFLE, SILHOUETTE_GEAR_TEAM_LEAD_CREST,
    SocketId, default_socket_layout,
};

use super::super::entities::DynamicVoxelMesh;
use super::super::math::Vec3f;
use super::super::mesher::pack_vertex_tint;
use super::primitives::{push_oriented_primitive_tinted, push_voxel_box_tinted};
use super::{RigEmitStats, RigMaterialBindings};

#[allow(clippy::too_many_arguments)]
pub(super) fn append_silhouette_geometry(
    mesh: &mut DynamicVoxelMesh,
    base: Vec3f,
    rig: &PawnRigSnapshot,
    mats: RigMaterialBindings,
    height_scale: f32,
    shoulder_scale: f32,
    head_shift: Vec3f,
    stats: &mut RigEmitStats,
) {
    let sil = rig.silhouette.clamped();
    let primary_tint = rig
        .palette
        .map_or(0, |p| pack_vertex_tint(p.primary, false));
    let secondary_tint = rig
        .palette
        .map_or(0, |p| pack_vertex_tint(p.secondary, false));
    let accent_emissive = rig.palette.map_or(0, |p| pack_vertex_tint(p.accent, true));

    // 1. Headgear & hair silhouettes.
    if rig.is_socket_present(SocketId::Head) {
        let head = default_socket_layout(SocketId::Head);
        let hc = Vec3f::new(
            base.x + head.origin[0] + head_shift.x,
            base.y + head.origin[1] * height_scale + head_shift.y,
            base.z + head.origin[2] + head_shift.z,
        );
        emit_headgear(
            mesh,
            hc,
            sil.headgear,
            mats,
            primary_tint,
            secondary_tint,
            accent_emissive,
            stats,
        );
    }

    // 2. Outerwear silhouette cuts (trenchcoat, cropped bomber, bulky hazmat, sleek corp jumpsuit).
    if rig.is_socket_present(SocketId::Torso) {
        let torso = default_socket_layout(SocketId::Torso);
        let tc = Vec3f::new(
            base.x + torso.origin[0],
            base.y + torso.origin[1] * height_scale,
            base.z + torso.origin[2],
        );
        emit_outerwear(
            mesh,
            tc,
            sil.outerwear,
            shoulder_scale,
            height_scale,
            mats,
            primary_tint,
            secondary_tint,
            accent_emissive,
            stats,
        );
        emit_visible_gear(
            mesh,
            tc,
            sil.gear_flags,
            shoulder_scale,
            mats,
            secondary_tint,
            accent_emissive,
            stats,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn emit_headgear(
    mesh: &mut DynamicVoxelMesh,
    hc: Vec3f,
    style: HeadgearStyle,
    mats: RigMaterialBindings,
    primary_tint: u32,
    secondary_tint: u32,
    accent_emissive: u32,
    stats: &mut RigEmitStats,
) {
    match style {
        HeadgearStyle::None => {}
        HeadgearStyle::Hood => {
            // Swept cyber-hood framing top, sides, and back of head.
            push_voxel_box_tinted(
                mesh,
                Vec3f::new(hc.x - 0.28, hc.y + 0.14, hc.z - 0.26),
                Vec3f::new(hc.x + 0.28, hc.y + 0.27, hc.z + 0.18),
                mats.body_primary,
                primary_tint,
            );
            push_voxel_box_tinted(
                mesh,
                Vec3f::new(hc.x - 0.28, hc.y - 0.18, hc.z - 0.26),
                Vec3f::new(hc.x + 0.28, hc.y + 0.16, hc.z - 0.12),
                mats.body_primary,
                primary_tint,
            );
            stats.primitive_count += 2;
        }
        HeadgearStyle::Mohawk => {
            // Tall punk crest along crown center.
            push_voxel_box_tinted(
                mesh,
                Vec3f::new(hc.x - 0.055, hc.y + 0.18, hc.z - 0.20),
                Vec3f::new(hc.x + 0.055, hc.y + 0.42, hc.z + 0.14),
                mats.led_bright,
                accent_emissive,
            );
            stats.primitive_count += 1;
        }
        HeadgearStyle::Ponytail => {
            push_oriented_primitive_tinted(
                mesh,
                Vec3f::new(hc.x, hc.y + 0.04, hc.z - 0.28),
                [0.14, 0.34, 0.12],
                [0.45, 0.0, 0.0],
                PrimitiveShape::TaperedPrism,
                mats.limb_secondary,
                secondary_tint,
            );
            stats.primitive_count += 1;
        }
        HeadgearStyle::Beanie => {
            push_voxel_box_tinted(
                mesh,
                Vec3f::new(hc.x - 0.25, hc.y + 0.13, hc.z - 0.24),
                Vec3f::new(hc.x + 0.25, hc.y + 0.30, hc.z + 0.20),
                mats.limb_secondary,
                secondary_tint,
            );
            stats.primitive_count += 1;
        }
        HeadgearStyle::CommsAntenna => {
            push_voxel_box_tinted(
                mesh,
                Vec3f::new(hc.x - 0.27, hc.y + 0.02, hc.z - 0.04),
                Vec3f::new(hc.x - 0.22, hc.y + 0.48, hc.z + 0.04),
                mats.limb_secondary,
                secondary_tint,
            );
            push_voxel_box_tinted(
                mesh,
                Vec3f::new(hc.x - 0.28, hc.y + 0.46, hc.z - 0.05),
                Vec3f::new(hc.x - 0.21, hc.y + 0.53, hc.z + 0.05),
                mats.led_bright,
                accent_emissive,
            );
            stats.primitive_count += 2;
        }
        HeadgearStyle::Hardhat => {
            let yellow = pack_vertex_tint([232, 186, 36], false);
            push_voxel_box_tinted(
                mesh,
                Vec3f::new(hc.x - 0.27, hc.y + 0.13, hc.z - 0.25),
                Vec3f::new(hc.x + 0.27, hc.y + 0.29, hc.z + 0.24),
                mats.limb_secondary,
                yellow,
            );
            push_voxel_box_tinted(
                mesh,
                Vec3f::new(hc.x - 0.30, hc.y + 0.12, hc.z - 0.27),
                Vec3f::new(hc.x + 0.30, hc.y + 0.16, hc.z + 0.29),
                mats.limb_secondary,
                yellow,
            );
            stats.primitive_count += 2;
        }
        HeadgearStyle::CorpHelmet => {
            let corp_shell = pack_vertex_tint([30, 38, 52], false);
            push_voxel_box_tinted(
                mesh,
                Vec3f::new(hc.x - 0.27, hc.y + 0.11, hc.z - 0.27),
                Vec3f::new(hc.x + 0.27, hc.y + 0.30, hc.z + 0.21),
                mats.body_primary,
                corp_shell,
            );
            stats.primitive_count += 1;
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn emit_outerwear(
    mesh: &mut DynamicVoxelMesh,
    tc: Vec3f,
    style: OuterwearStyle,
    shoulder_scale: f32,
    height_scale: f32,
    mats: RigMaterialBindings,
    primary_tint: u32,
    secondary_tint: u32,
    accent_emissive: u32,
    stats: &mut RigEmitStats,
) {
    let w = 0.29 * shoulder_scale;
    match style {
        OuterwearStyle::Standard => {}
        OuterwearStyle::Trenchcoat => {
            // Long coat tails dropping past knees + flared popped collar.
            push_voxel_box_tinted(
                mesh,
                Vec3f::new(tc.x - w * 1.12, tc.y - 0.72 * height_scale, tc.z - 0.20),
                Vec3f::new(tc.x + w * 1.12, tc.y - 0.16 * height_scale, tc.z + 0.16),
                mats.body_primary,
                primary_tint,
            );
            push_voxel_box_tinted(
                mesh,
                Vec3f::new(tc.x - w * 1.05, tc.y + 0.24 * height_scale, tc.z - 0.20),
                Vec3f::new(tc.x + w * 1.05, tc.y + 0.38 * height_scale, tc.z - 0.04),
                mats.limb_secondary,
                secondary_tint,
            );
            stats.primitive_count += 2;
        }
        OuterwearStyle::CroppedBomber => {
            // Wide boxy bomber jacket upper shell + glowing trim hem.
            push_voxel_box_tinted(
                mesh,
                Vec3f::new(tc.x - w * 1.24, tc.y - 0.12 * height_scale, tc.z - 0.21),
                Vec3f::new(tc.x + w * 1.24, tc.y + 0.26 * height_scale, tc.z + 0.21),
                mats.body_primary,
                primary_tint,
            );
            push_voxel_box_tinted(
                mesh,
                Vec3f::new(tc.x - w * 1.26, tc.y - 0.15 * height_scale, tc.z - 0.22),
                Vec3f::new(tc.x + w * 1.26, tc.y - 0.10 * height_scale, tc.z + 0.22),
                mats.limb_secondary,
                secondary_tint,
            );
            stats.primitive_count += 2;
        }
        OuterwearStyle::BulkyHazmat => {
            // Heavy armored shoulder pauldrons + ribbed chest rig.
            for side in [-1.0_f32, 1.0] {
                let xa = tc.x + side * (w * 0.78);
                let xb = tc.x + side * (w * 1.48);
                let (x0, x1) = (xa.min(xb), xa.max(xb));
                push_voxel_box_tinted(
                    mesh,
                    Vec3f::new(x0, tc.y + 0.08 * height_scale, tc.z - 0.23),
                    Vec3f::new(x1, tc.y + 0.34 * height_scale, tc.z + 0.23),
                    mats.body_primary,
                    primary_tint,
                );
            }
            push_voxel_box_tinted(
                mesh,
                Vec3f::new(tc.x - w * 1.10, tc.y - 0.24 * height_scale, tc.z - 0.22),
                Vec3f::new(tc.x + w * 1.10, tc.y + 0.24 * height_scale, tc.z + 0.24),
                mats.limb_secondary,
                secondary_tint,
            );
            stats.primitive_count += 3;
        }
        OuterwearStyle::SleekCorpJumpsuit => {
            // Clean vertical corporate chest stripe.
            push_voxel_box_tinted(
                mesh,
                Vec3f::new(tc.x - 0.05, tc.y - 0.24 * height_scale, tc.z + 0.17),
                Vec3f::new(tc.x + 0.05, tc.y + 0.24 * height_scale, tc.z + 0.21),
                mats.led_bright,
                accent_emissive,
            );
            stats.primitive_count += 1;
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn emit_visible_gear(
    mesh: &mut DynamicVoxelMesh,
    tc: Vec3f,
    gear_flags: u8,
    shoulder_scale: f32,
    mats: RigMaterialBindings,
    secondary_tint: u32,
    accent_emissive: u32,
    stats: &mut RigEmitStats,
) {
    let w = 0.28 * shoulder_scale;
    if (gear_flags & SILHOUETTE_GEAR_SLUNG_RIFLE) != 0 {
        // Diagonal rifle silhouette slung across the back/shoulder.
        push_oriented_primitive_tinted(
            mesh,
            Vec3f::new(tc.x + 0.06, tc.y + 0.12, tc.z - 0.24),
            [0.08, 0.92, 0.09],
            [0.0, 0.0, -0.58],
            PrimitiveShape::Box,
            mats.limb_secondary,
            pack_vertex_tint([62, 68, 78], false),
        );
        push_oriented_primitive_tinted(
            mesh,
            Vec3f::new(tc.x + 0.26, tc.y + 0.42, tc.z - 0.24),
            [0.05, 0.18, 0.06],
            [0.0, 0.0, -0.58],
            PrimitiveShape::Box,
            mats.led_bright,
            accent_emissive,
        );
        stats.primitive_count += 2;
    }
    if (gear_flags & SILHOUETTE_GEAR_NETRUNNER_DECK) != 0 {
        // Glowing netrunner cyberdeck strapped to hip + glowing uplink cable.
        push_voxel_box_tinted(
            mesh,
            Vec3f::new(tc.x - w - 0.14, tc.y - 0.22, tc.z - 0.10),
            Vec3f::new(tc.x - w + 0.02, tc.y + 0.04, tc.z + 0.14),
            mats.body_primary,
            pack_vertex_tint([36, 40, 52], false),
        );
        push_voxel_box_tinted(
            mesh,
            Vec3f::new(tc.x - w - 0.15, tc.y - 0.16, tc.z + 0.02),
            Vec3f::new(tc.x - w - 0.12, tc.y - 0.02, tc.z + 0.12),
            mats.led_bright,
            accent_emissive,
        );
        stats.primitive_count += 2;
    }
    if (gear_flags & SILHOUETTE_GEAR_BACKPACK_POUCHES) != 0 {
        // `#29` visible carry backpack + side utility pouch.
        push_voxel_box_tinted(
            mesh,
            Vec3f::new(tc.x - 0.22, tc.y - 0.18, tc.z - 0.34),
            Vec3f::new(tc.x + 0.22, tc.y + 0.24, tc.z - 0.16),
            mats.limb_secondary,
            secondary_tint,
        );
        stats.primitive_count += 1;
    }
    if (gear_flags & SILHOUETTE_GEAR_JURY_RIG_PROSTHETIC) != 0 {
        // `#31` mismatched industrial copper/steel prosthetic strut on right arm.
        let industrial = pack_vertex_tint([196, 118, 52], false);
        push_voxel_box_tinted(
            mesh,
            Vec3f::new(tc.x + w + 0.04, tc.y - 0.24, tc.z - 0.08),
            Vec3f::new(tc.x + w + 0.17, tc.y + 0.12, tc.z + 0.08),
            mats.limb_secondary,
            industrial,
        );
        stats.primitive_count += 1;
    }
    if (gear_flags & SILHOUETTE_GEAR_TEAM_LEAD_CREST) != 0 {
        // High-visibility specialist / team-lead shoulder beacon.
        push_voxel_box_tinted(
            mesh,
            Vec3f::new(tc.x + w * 0.85, tc.y + 0.24, tc.z - 0.06),
            Vec3f::new(tc.x + w * 1.15, tc.y + 0.44, tc.z + 0.06),
            mats.led_bright,
            accent_emissive,
        );
        stats.primitive_count += 1;
    }
}
