//! Lineage-aware OLED holo-faceplate renderer (Megacorp Vat, Consumer/Street, DIY Workshop)
//! with personal OLED glyphs, modular bolt-ons, weathering, and battle-damage cracks.

use std::ops::Add;

use chromaturm_core::VoxelMaterialId;
use lib_render_desc::{
    ConsumerChassisStyle, ExpressionVisual, FACEPLATE_MOD_ANTENNA_STUB, FACEPLATE_MOD_BANDANA_TRIM,
    FACEPLATE_MOD_FARADAY_MESH, FACEPLATE_MOD_SCRATCHED_LOGO, FACEPLATE_MOD_STATUS_LED_STRIP,
    FACEPLATE_MOD_TAPE_GRAFFITI, FaceplateLineage, FaceplateMood, HoloFaceplateState, PawnPalette,
    PawnRigSnapshot, PrimitiveShape, SocketId, default_socket_layout,
};

use super::super::PointLight;
use super::super::entities::DynamicVoxelMesh;
use super::super::math::Vec3f;
use super::super::mesher::pack_vertex_tint;
use super::glyphs::emit_oled_glyph;
use super::primitives::{push_oriented_primitive_tinted, push_voxel_box_tinted};
use super::{RigEmitStats, RigMaterialBindings};

pub(super) fn resolve_faceplate_visor_material(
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

// allow-reason: internal rig helper passes explicit immutable transform/style inputs without wrapper allocation
#[allow(clippy::too_many_arguments)]
pub(super) fn append_holo_faceplate(
    mesh: &mut DynamicVoxelMesh,
    base: Vec3f,
    rig: &PawnRigSnapshot,
    expression: ExpressionVisual,
    mats: RigMaterialBindings,
    height_scale: f32,
    head_shift: Vec3f,
    stats: &mut RigEmitStats,
) {
    let fp = &rig.faceplate;
    let layout = default_socket_layout(SocketId::HoloFaceplate);
    let center = Vec3f::new(
        base.x + layout.origin[0] + head_shift.x,
        base.y + layout.origin[1] * height_scale + head_shift.y,
        base.z + layout.origin[2] + head_shift.z,
    );
    let visor_mat = resolve_faceplate_visor_material(fp, expression, mats);
    let palette = rig.palette;
    let primary_tint = palette.map_or(0, |p| pack_vertex_tint(p.primary, false));
    let secondary_tint = palette.map_or(0, |p| pack_vertex_tint(p.secondary, false));
    let accent_rgb = palette.map(|p| p.accent);
    let accent_emissive = accent_rgb.map_or(0, |rgb| pack_vertex_tint(rgb, true));

    // 1. Lineage-distinct chassis shell & dark/colored glass visor housing.
    match fp.lineage {
        FaceplateLineage::MegacorpVat => {
            // Seamless curved dark glass, sterile corporate shell, zero external wiring.
            let dark_glass = pack_vertex_tint([18, 24, 34], false);
            let corp_rim = pack_vertex_tint([210, 224, 242], false);
            push_voxel_box_tinted(
                mesh,
                Vec3f::new(center.x - 0.215, center.y - 0.13, center.z - 0.04),
                Vec3f::new(center.x + 0.215, center.y + 0.13, center.z + 0.025),
                mats.body_primary,
                dark_glass,
            );
            push_voxel_box_tinted(
                mesh,
                Vec3f::new(center.x - 0.22, center.y + 0.115, center.z - 0.03),
                Vec3f::new(center.x + 0.22, center.y + 0.145, center.z + 0.03),
                mats.limb_secondary,
                corp_rim,
            );
            stats.primitive_count += 2;
        }
        FaceplateLineage::ConsumerStreet => {
            emit_consumer_chassis(
                mesh,
                center,
                fp,
                mats,
                primary_tint,
                secondary_tint,
                visor_mat,
                stats,
            );
        }
        FaceplateLineage::WorkshopDiy => {
            emit_workshop_diy_chassis(
                mesh,
                center,
                fp,
                mats,
                primary_tint,
                secondary_tint,
                accent_emissive,
                stats,
            );
        }
    }

    // Main emissive visor glass plane (tinted by accent unless damaged/alert override).
    let visor_tint = if !fp.intact {
        pack_vertex_tint([22, 24, 30], false)
    } else if fp.lineage == FaceplateLineage::MegacorpVat {
        pack_vertex_tint([116, 196, 255], true)
    } else if fp.is_damaged() {
        0
    } else {
        accent_emissive
    };
    let visor_y_min = if fp.lineage == FaceplateLineage::ConsumerStreet
        && fp.consumer_chassis == ConsumerChassisStyle::HalfFaceplate
    {
        center.y - 0.02
    } else {
        center.y - 0.10
    };
    push_voxel_box_tinted(
        mesh,
        Vec3f::new(center.x - 0.185, visor_y_min, center.z + 0.006),
        Vec3f::new(center.x + 0.185, center.y + 0.10, center.z + 0.036),
        visor_mat,
        visor_tint,
    );
    stats.primitive_count += 1;

    // 2. Personal OLED glyph & mood expression layer.
    if fp.intact {
        let led_z0 = center.z + 0.036;
        let led_z1 = center.z + 0.052;
        let glyph_tint = if fp.lineage == FaceplateLineage::MegacorpVat {
            pack_vertex_tint([220, 244, 255], true)
        } else {
            accent_emissive
        };
        emit_oled_glyph(
            mesh, center, fp, expression, mats, led_z0, led_z1, glyph_tint, stats,
        );

        // Battle damage crack (`#18` anatomy HP damage).
        if fp.is_damaged() {
            push_oriented_primitive_tinted(
                mesh,
                Vec3f::new(center.x + 0.03, center.y + 0.005, led_z1 + 0.005),
                [0.024, 0.21, 0.016],
                [0.0, 0.0, 0.55],
                PrimitiveShape::Box,
                mats.body_primary,
                pack_vertex_tint([20, 20, 24], false),
            );
            stats.primitive_count += 1;
        }
        if fp.is_glitching() {
            push_voxel_box_tinted(
                mesh,
                Vec3f::new(center.x - 0.17, center.y - 0.012, led_z1 + 0.003),
                Vec3f::new(center.x + 0.19, center.y + 0.006, led_z1 + 0.015),
                mats.visor_alert,
                0,
            );
            stats.primitive_count += 1;
        }

        // Emit soft OLED accent point light.
        if mesh.lights.len() < 48 {
            let light_rgb = if fp.lineage == FaceplateLineage::MegacorpVat {
                [0.35, 0.72, 1.0]
            } else if let Some(rgb) = accent_rgb {
                PawnPalette::srgb_to_linear(rgb)
            } else {
                fp.visor_rgb()
            };
            mesh.lights.push(PointLight {
                position: center.add(Vec3f::new(0.0, 0.02, 0.22)),
                color: Vec3f::from(light_rgb),
                intensity: if fp.is_caffeinated() { 1.15 } else { 0.75 },
                radius: 2.6,
            });
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn emit_consumer_chassis(
    mesh: &mut DynamicVoxelMesh,
    center: Vec3f,
    fp: &HoloFaceplateState,
    mats: RigMaterialBindings,
    primary_tint: u32,
    secondary_tint: u32,
    visor_mat: VoxelMaterialId,
    stats: &mut RigEmitStats,
) {
    // Bulky mass-market beveled frame.
    let (half_w, y_min, y_max, depth_pad) = match fp.consumer_chassis {
        ConsumerChassisStyle::BulkyCrt => (0.225, -0.135, 0.135, 0.025),
        ConsumerChassisStyle::WelderVisor => (0.24, -0.14, 0.15, 0.035),
        ConsumerChassisStyle::HalfFaceplate => (0.215, -0.035, 0.135, 0.020),
        ConsumerChassisStyle::DualLensOptics => (0.22, -0.11, 0.13, 0.032),
    };
    push_voxel_box_tinted(
        mesh,
        Vec3f::new(center.x - half_w, center.y + y_min, center.z - 0.045),
        Vec3f::new(center.x + half_w, center.y + y_max, center.z + depth_pad),
        mats.body_primary,
        primary_tint,
    );
    stats.primitive_count += 1;

    if fp.consumer_chassis == ConsumerChassisStyle::DualLensOptics {
        // Two protruding cylindrical lens barrels on the visor front.
        for side in [-0.085_f32, 0.085] {
            push_oriented_primitive_tinted(
                mesh,
                Vec3f::new(center.x + side, center.y + 0.025, center.z + 0.055),
                [0.095, 0.075, 0.095],
                [std::f32::consts::FRAC_PI_2, 0.0, 0.0],
                PrimitiveShape::Cylinder,
                mats.limb_secondary,
                secondary_tint,
            );
            stats.primitive_count += 1;
        }
    }
    if fp.has_mod(FACEPLATE_MOD_BANDANA_TRIM) {
        // Faction bandana wrap across lower jaw / forehead.
        push_voxel_box_tinted(
            mesh,
            Vec3f::new(center.x - 0.23, center.y - 0.16, center.z - 0.06),
            Vec3f::new(center.x + 0.23, center.y - 0.08, center.z + 0.045),
            mats.limb_secondary,
            secondary_tint,
        );
        stats.primitive_count += 1;
    }
    if fp.has_mod(FACEPLATE_MOD_TAPE_GRAFFITI) {
        push_oriented_primitive_tinted(
            mesh,
            Vec3f::new(center.x - 0.14, center.y + 0.10, center.z + 0.042),
            [0.11, 0.032, 0.014],
            [0.0, 0.0, -0.35],
            PrimitiveShape::Box,
            mats.limb_secondary,
            pack_vertex_tint([216, 198, 72], false),
        );
        stats.primitive_count += 1;
    }
    if fp.has_mod(FACEPLATE_MOD_SCRATCHED_LOGO) {
        push_oriented_primitive_tinted(
            mesh,
            Vec3f::new(center.x + 0.13, center.y + 0.11, center.z + 0.04),
            [0.08, 0.018, 0.012],
            [0.0, 0.0, 0.45],
            PrimitiveShape::Box,
            visor_mat,
            pack_vertex_tint([130, 134, 144], false),
        );
        stats.primitive_count += 1;
    }
}

#[allow(clippy::too_many_arguments)]
fn emit_workshop_diy_chassis(
    mesh: &mut DynamicVoxelMesh,
    center: Vec3f,
    fp: &HoloFaceplateState,
    mats: RigMaterialBindings,
    primary_tint: u32,
    secondary_tint: u32,
    accent_emissive: u32,
    stats: &mut RigEmitStats,
) {
    let copper_tint = pack_vertex_tint([204, 122, 58], false);
    let brass_tint = pack_vertex_tint([218, 174, 74], false);

    // Riveted scrap/acrylic faceplate chassis.
    push_voxel_box_tinted(
        mesh,
        Vec3f::new(center.x - 0.225, center.y - 0.13, center.z - 0.045),
        Vec3f::new(center.x + 0.225, center.y + 0.135, center.z + 0.022),
        mats.body_primary,
        primary_tint,
    );
    // Exposed copper/brass heat-sink fins on left & right temples.
    for side in [-1.0_f32, 1.0] {
        let xa = center.x + side * 0.215;
        let xb = center.x + side * 0.275;
        let (x0, x1) = (xa.min(xb), xa.max(xb));
        for fin in 0..2 {
            let fy = center.y - 0.04 + (fin as f32) * 0.08;
            push_voxel_box_tinted(
                mesh,
                Vec3f::new(x0, fy - 0.018, center.z - 0.03),
                Vec3f::new(x1, fy + 0.018, center.z + 0.035),
                mats.limb_secondary,
                if fin == 0 { copper_tint } else { brass_tint },
            );
            stats.primitive_count += 1;
        }
    }
    // Braided jumper cable looping along bottom-left cheek.
    push_oriented_primitive_tinted(
        mesh,
        Vec3f::new(center.x - 0.18, center.y - 0.135, center.z + 0.01),
        [0.032, 0.13, 0.032],
        [0.2, 0.0, 0.45],
        PrimitiveShape::Cylinder,
        mats.limb_secondary,
        secondary_tint,
    );
    stats.primitive_count += 2;

    // Optional modular bolt-ons.
    if fp.has_mod(FACEPLATE_MOD_ANTENNA_STUB) {
        push_voxel_box_tinted(
            mesh,
            Vec3f::new(center.x + 0.21, center.y + 0.10, center.z - 0.02),
            Vec3f::new(center.x + 0.25, center.y + 0.34, center.z + 0.02),
            mats.limb_secondary,
            brass_tint,
        );
        push_voxel_box_tinted(
            mesh,
            Vec3f::new(center.x + 0.20, center.y + 0.32, center.z - 0.03),
            Vec3f::new(center.x + 0.26, center.y + 0.38, center.z + 0.03),
            mats.led_bright,
            accent_emissive,
        );
        stats.primitive_count += 2;
    }
    if fp.has_mod(FACEPLATE_MOD_STATUS_LED_STRIP) {
        push_voxel_box_tinted(
            mesh,
            Vec3f::new(center.x - 0.17, center.y + 0.115, center.z + 0.025),
            Vec3f::new(center.x + 0.17, center.y + 0.145, center.z + 0.048),
            mats.led_bright,
            accent_emissive,
        );
        stats.primitive_count += 1;
    }
    if fp.has_mod(FACEPLATE_MOD_FARADAY_MESH) {
        push_voxel_box_tinted(
            mesh,
            Vec3f::new(center.x - 0.23, center.y + 0.13, center.z - 0.16),
            Vec3f::new(center.x + 0.23, center.y + 0.17, center.z + 0.03),
            mats.limb_secondary,
            copper_tint,
        );
        stats.primitive_count += 1;
    }
}
