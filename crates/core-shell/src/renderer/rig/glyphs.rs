//! Personal OLED faceplate glyph & mood mouth telemetry emitters.

use lib_render_desc::{
    ConsumerChassisStyle, ExpressionVisual, FaceplateLineage, FaceplateMood, HoloFaceplateState,
    OledGlyph, PrimitiveShape,
};

use super::super::entities::DynamicVoxelMesh;
use super::super::math::Vec3f;
use super::primitives::{push_oriented_primitive_tinted, push_voxel_box_tinted};
use super::{RigEmitStats, RigMaterialBindings};

// allow-reason: internal glyph helper passes explicit immutable transform/style inputs without wrapper allocation
#[allow(clippy::too_many_arguments)]
pub(super) fn emit_oled_glyph(
    mesh: &mut DynamicVoxelMesh,
    center: Vec3f,
    fp: &HoloFaceplateState,
    expression: ExpressionVisual,
    mats: RigMaterialBindings,
    led_z0: f32,
    led_z1: f32,
    glyph_tint: u32,
    stats: &mut RigEmitStats,
) {
    let glitch_shift = if fp.is_glitching() { 0.024 } else { 0.0 };
    let eye_y = center.y + 0.028;

    match fp.glyph {
        OledGlyph::HorizontalVisorBar => {
            let h = if fp.is_caffeinated() { 0.030 } else { 0.020 };
            push_voxel_box_tinted(
                mesh,
                Vec3f::new(center.x - 0.145 + glitch_shift, eye_y - h, led_z0),
                Vec3f::new(center.x + 0.145 + glitch_shift, eye_y + h, led_z1),
                mats.led_bright,
                glyph_tint,
            );
            stats.primitive_count += 1;
        }
        OledGlyph::TwinDots => {
            for side in [-0.075_f32, 0.075] {
                push_voxel_box_tinted(
                    mesh,
                    Vec3f::new(
                        center.x + side - 0.032 + glitch_shift,
                        eye_y - 0.028,
                        led_z0,
                    ),
                    Vec3f::new(
                        center.x + side + 0.032 + glitch_shift,
                        eye_y + 0.028,
                        led_z1,
                    ),
                    mats.led_bright,
                    glyph_tint,
                );
                stats.primitive_count += 1;
            }
        }
        OledGlyph::GlitchWave => {
            for (idx, dy) in [-0.020_f32, 0.024, -0.016, 0.020].into_iter().enumerate() {
                let x0 = center.x - 0.14 + (idx as f32) * 0.072;
                push_voxel_box_tinted(
                    mesh,
                    Vec3f::new(x0, eye_y + dy - 0.014, led_z0),
                    Vec3f::new(x0 + 0.054, eye_y + dy + 0.014, led_z1),
                    mats.led_bright,
                    glyph_tint,
                );
                stats.primitive_count += 1;
            }
        }
        OledGlyph::Chevron => {
            push_oriented_primitive_tinted(
                mesh,
                Vec3f::new(center.x - 0.06, eye_y, led_z0 + 0.008),
                [0.11, 0.028, 0.018],
                [0.0, 0.0, -0.38],
                PrimitiveShape::Box,
                mats.led_bright,
                glyph_tint,
            );
            push_oriented_primitive_tinted(
                mesh,
                Vec3f::new(center.x + 0.06, eye_y, led_z0 + 0.008),
                [0.11, 0.028, 0.018],
                [0.0, 0.0, 0.38],
                PrimitiveShape::Box,
                mats.led_bright,
                glyph_tint,
            );
            stats.primitive_count += 2;
        }
        OledGlyph::ScrollingTicker => {
            for i in 0..4 {
                let x0 = center.x - 0.145 + (i as f32) * 0.076;
                let w = if i % 2 == 0 { 0.052 } else { 0.028 };
                push_voxel_box_tinted(
                    mesh,
                    Vec3f::new(x0, eye_y - 0.015, led_z0),
                    Vec3f::new(x0 + w, eye_y + 0.015, led_z1),
                    mats.led_bright,
                    glyph_tint,
                );
                stats.primitive_count += 1;
            }
        }
        OledGlyph::CorpBarcode => {
            for (i, w) in [0.016_f32, 0.032, 0.014, 0.028, 0.018]
                .into_iter()
                .enumerate()
            {
                let x0 = center.x - 0.13 + (i as f32) * 0.058;
                push_voxel_box_tinted(
                    mesh,
                    Vec3f::new(x0, center.y - 0.055, led_z0),
                    Vec3f::new(x0 + w, center.y + 0.065, led_z1),
                    mats.led_bright,
                    glyph_tint,
                );
                stats.primitive_count += 1;
            }
        }
        OledGlyph::ColonyCrest => {
            push_oriented_primitive_tinted(
                mesh,
                Vec3f::new(center.x, eye_y, led_z0 + 0.008),
                [0.08, 0.08, 0.018],
                [0.0, 0.0, std::f32::consts::FRAC_PI_4],
                PrimitiveShape::Box,
                mats.led_bright,
                glyph_tint,
            );
            for side in [-0.115_f32, 0.115] {
                push_voxel_box_tinted(
                    mesh,
                    Vec3f::new(center.x + side - 0.02, eye_y - 0.014, led_z0),
                    Vec3f::new(center.x + side + 0.02, eye_y + 0.014, led_z1),
                    mats.led_bright,
                    glyph_tint,
                );
            }
            stats.primitive_count += 3;
        }
    }

    if fp.glyph != OledGlyph::CorpBarcode
        && !(fp.lineage == FaceplateLineage::ConsumerStreet
            && fp.consumer_chassis == ConsumerChassisStyle::HalfFaceplate)
    {
        let is_annoyed = matches!(
            expression,
            ExpressionVisual::Annoyed | ExpressionVisual::CyberpsychosisTwitch
        ) || matches!(fp.mood, FaceplateMood::Annoyed | FaceplateMood::Glitch);
        let curve = if is_annoyed { -0.8 } else { fp.mouth_curve() };
        let mouth_y = center.y - 0.048;
        push_voxel_box_tinted(
            mesh,
            Vec3f::new(center.x - 0.055, mouth_y - 0.010, led_z0),
            Vec3f::new(center.x + 0.055, mouth_y + 0.010, led_z1),
            mats.led_bright,
            glyph_tint,
        );
        stats.primitive_count += 1;
        let corner_dy = curve * 0.020;
        if corner_dy.abs() > 0.006 {
            for side in [-0.075_f32, 0.075] {
                push_voxel_box_tinted(
                    mesh,
                    Vec3f::new(center.x + side - 0.02, mouth_y + corner_dy - 0.010, led_z0),
                    Vec3f::new(center.x + side + 0.02, mouth_y + corner_dy + 0.010, led_z1),
                    mats.led_bright,
                    glyph_tint,
                );
                stats.primitive_count += 1;
            }
        }
    }
}
