use std::ops::{Add, Sub};

use lib_render_desc::SurfacePattern;

use crate::renderer::PointLight;
use crate::renderer::math::{Vec3f, smoothstep};

use super::{ClipVertex, NEAR_CLIP_EPS, ScreenVertex};

/// Clips a triangle against the right-handed `[0, 1]` near plane (`clip.z >= 0 && clip.w >= eps`).
pub(super) fn clip_triangle_near(input: [ClipVertex; 3], out: &mut [ClipVertex; 4]) -> usize {
    let mut count = 0;
    for i in 0..3 {
        let curr = input[i];
        let next = input[(i + 1) % 3];
        let curr_in = curr.clip.z >= 0.0 && curr.clip.w >= NEAR_CLIP_EPS;
        let next_in = next.clip.z >= 0.0 && next.clip.w >= NEAR_CLIP_EPS;

        if curr_in {
            out[count] = curr;
            count += 1;
        }
        if curr_in != next_in {
            let denom = curr.clip.z - next.clip.z;
            if denom.abs() > 1e-7 {
                let t = (curr.clip.z / denom).clamp(0.0, 1.0);
                out[count] = curr.lerp(next, t);
                count += 1;
            }
        }
    }
    count
}

#[inline]
pub(super) fn to_screen(v: ClipVertex, width: f32, height: f32) -> ScreenVertex {
    let inv_w = 1.0 / v.clip.w.max(NEAR_CLIP_EPS);
    let ndc_x = v.clip.x * inv_w;
    let ndc_y = v.clip.y * inv_w;
    let depth = v.clip.z * inv_w;
    ScreenVertex {
        sx: (ndc_x * 0.5 + 0.5) * width,
        sy: (0.5 - ndc_y * 0.5) * height,
        depth,
        inv_w,
        world: v.world,
        uv: v.uv,
        ao: v.ao,
    }
}

#[inline]
pub(super) fn edge_fn(ax: f32, ay: f32, bx: f32, by: f32, px: f32, py: f32) -> f32 {
    (bx - ax) * (py - ay) - (by - ay) * (px - ax)
}

/// Returns `true` when an [`SurfacePattern::AcrylicGlass`] interior pane pixel should be
/// discarded so background `-Z` transport shafts remain visible behind framed glass windows.
#[inline]
pub(super) fn should_discard_fragment(uv: [f32; 2], def: lib_render_desc::MaterialDef) -> bool {
    match def.pattern {
        SurfacePattern::AcrylicGlass => {
            let edge_dist = uv[0].min(1.0 - uv[0]).min(uv[1].min(1.0 - uv[1]));
            let is_frame = edge_dist < 0.045;
            let diag_glint = (uv[0] - uv[1]).abs() < 0.016;
            !is_frame && !diag_glint
        }
        SurfacePattern::FogShroud => {
            let edge_dist = uv[0].min(1.0 - uv[0]).min(uv[1].min(1.0 - uv[1]));
            if edge_dist < 0.028 {
                return false;
            }
            let scan_y = (uv[1] * 12.0).fract();
            scan_y >= 0.74
        }
        SurfacePattern::DepthFadedGhost => {
            let edge_dist = uv[0].min(1.0 - uv[0]).min(uv[1].min(1.0 - uv[1]));
            if edge_dist < 0.045 {
                return false;
            }
            let scan = (uv[1] * 10.0).fract();
            scan >= 0.32
        }
        _ => false,
    }
}

#[allow(clippy::too_many_arguments)]
#[inline]
pub(super) fn shade_fragment(
    world_pos: Vec3f,
    normal: Vec3f,
    uv: [f32; 2],
    ao: f32,
    def: lib_render_desc::MaterialDef,
    eye: Vec3f,
    lights: &[PointLight],
    storm_intensity: f32,
) -> Vec3f {
    let edge_u = uv[0].min(1.0 - uv[0]);
    let edge_v = uv[1].min(1.0 - uv[1]);
    let edge_dist = edge_u.min(edge_v);
    let bevel = smoothstep(0.0, 0.065, edge_dist);

    let base_albedo = Vec3f::from(def.albedo);
    let emissive_color = Vec3f::from(def.emissive_rgb);

    let mut albedo = base_albedo;
    let mut spec_strength = def.specular;
    let mut shininess = def.shininess;
    let mut emissive = Vec3f::ZERO;

    match def.pattern {
        SurfacePattern::WetConcrete => {
            let grain = ((world_pos.x * 3.7).sin() * (world_pos.z * 3.1).cos()
                + (world_pos.y * 5.3).sin() * 0.35)
                * 0.5
                + 0.5;
            let puddle = smoothstep(
                0.35,
                0.78,
                ((world_pos.x * 0.85 + 0.4).sin() * (world_pos.z * 0.92 - 0.3).cos()) * 0.5 + 0.5,
            );
            let seam = 0.72 + 0.28 * bevel;
            let top_wet = if normal.y > 0.5 {
                puddle
            } else {
                puddle * 0.35
            };
            albedo = albedo.scale((0.86 + 0.24 * grain) * seam * (1.0 - 0.22 * top_wet));
            spec_strength += top_wet * 0.72;
            shininess += top_wet * 54.0;
        }
        SurfacePattern::CatwalkGrate => {
            let gx = (uv[0] * 4.0).fract();
            let gy = (uv[1] * 4.0).fract();
            let rib_x = gx < 0.20 || gx > 0.80;
            let rib_y = gy < 0.20 || gy > 0.80;
            let frame_border = edge_dist < 0.085;
            if frame_border {
                albedo = Vec3f::new(0.24, 0.28, 0.35);
                spec_strength = 0.92;
                shininess = 78.0;
            } else if rib_x || rib_y {
                albedo = albedo.scale(1.18);
                spec_strength = 0.88;
                shininess = 72.0;
            } else {
                albedo = Vec3f::new(0.028, 0.036, 0.056);
                spec_strength = 0.16;
                shininess = 18.0;
            }
        }
        SurfacePattern::BrushedSteel => {
            let brushed = 0.92 + 0.14 * ((uv[0] * 14.0 + uv[1] * 2.0).sin() * 0.5 + 0.5);
            let rim_highlight = if edge_dist < 0.055 { 1.28 } else { 1.0 };
            albedo = albedo.scale(brushed * rim_highlight * (0.82 + 0.18 * bevel));
            spec_strength = 0.95;
            shininess = 92.0;
        }
        SurfacePattern::NeonTube => {
            let housing = smoothstep(0.055, 0.115, edge_dist);
            let core_hot = smoothstep(0.16, 0.44, edge_dist);
            let frame_albedo = Vec3f::new(0.06, 0.07, 0.10);
            albedo = frame_albedo.lerp(base_albedo, housing);
            let hot_tint = emissive_color.lerp(Vec3f::ONE, core_hot * def.neon_white_mix);
            emissive = hot_tint.scale(def.emissive_strength * housing * (0.85 + 0.45 * core_hot));
        }
        SurfacePattern::SparkCore => {
            albedo = base_albedo;
            emissive = emissive_color.scale(def.emissive_strength);
        }
        SurfacePattern::AcidLiquid => {
            let shimmer = 0.88 + 0.24 * ((world_pos.x * 6.0 + world_pos.z * 5.0).sin() * 0.5 + 0.5);
            albedo = base_albedo.scale(shimmer);
            emissive = emissive_color.scale(def.emissive_strength * shimmer);
        }
        SurfacePattern::AcidRainStreak => {
            let tip_glow = 0.65 + 0.55 * (1.0 - uv[1]);
            albedo = base_albedo;
            emissive = emissive_color.scale(def.emissive_strength * tip_glow);
        }
        SurfacePattern::AcrylicGlass => {
            let is_frame = edge_dist < 0.045;
            if is_frame {
                albedo = Vec3f::new(0.14, 0.22, 0.30);
                emissive = emissive_color.scale(def.emissive_strength * 0.30);
            } else {
                albedo = base_albedo.lerp(Vec3f::ONE, 0.35);
                emissive = emissive_color.scale(def.emissive_strength * 0.42);
            }
            spec_strength = 0.95;
            shininess = 112.0;
        }
        SurfacePattern::FogShroud => {
            if edge_dist < 0.028 {
                albedo = Vec3f::new(0.04, 0.09, 0.16);
                emissive = emissive_color.scale(def.emissive_strength * 0.72);
            } else {
                albedo = base_albedo;
                emissive = emissive_color.scale(def.emissive_strength * 0.09);
            }
        }
        SurfacePattern::DepthFadedGhost => {
            if edge_dist < 0.045 {
                albedo = base_albedo;
                emissive = emissive_color.scale(def.emissive_strength * 0.65);
            } else {
                albedo = base_albedo.scale(0.75);
                emissive = emissive_color.scale(def.emissive_strength * 0.22);
            }
        }
        SurfacePattern::Plain => {
            albedo = albedo.scale(0.8 + 0.2 * bevel);
            if def.is_emissive() {
                emissive = emissive_color.scale(def.emissive_strength);
            }
        }
    }

    let view_dir = eye.sub(world_pos).normalize();

    let hemi_t = normal.y * 0.5 + 0.5;
    let sky_ambient =
        Vec3f::new(0.075, 0.105, 0.195).lerp(Vec3f::new(0.058, 0.165, 0.125), storm_intensity);
    let ground_ambient =
        Vec3f::new(0.048, 0.022, 0.082).lerp(Vec3f::new(0.032, 0.070, 0.055), storm_intensity);
    let ambient = ground_ambient.lerp(sky_ambient, hemi_t).scale(ao);

    let key_dir = Vec3f::new(0.42, 0.80, 0.42).normalize();
    let key_color =
        Vec3f::new(0.36, 0.44, 0.64).lerp(Vec3f::new(0.24, 0.52, 0.44), storm_intensity * 0.75);
    let key_ndotl = normal.dot(key_dir).max(0.0);
    let key_half = key_dir.add(view_dir).normalize();
    let key_spec = normal.dot(key_half).max(0.0).powf(shininess) * spec_strength * 0.36;

    let fill_dir = Vec3f::new(-0.60, 0.35, -0.72).normalize();
    let fill_color = Vec3f::new(0.18, 0.08, 0.25);
    let fill_ndotl = (normal.dot(fill_dir) * 0.5 + 0.5).max(0.0) * 0.50;

    let axis_tint = if normal.y > 0.5 {
        1.08
    } else if normal.x.abs() > 0.5 {
        0.96
    } else {
        0.88
    };

    let mut color = albedo
        .mul_comp(
            ambient
                .add(key_color.scale(key_ndotl * (0.45 + 0.55 * ao)))
                .add(fill_color.scale(fill_ndotl * ao)),
        )
        .scale(axis_tint)
        .add(key_color.scale(key_spec * ao));

    for light in lights {
        let to_light = light.position.sub(world_pos);
        let dist_sq = to_light.length_sq();
        let max_r2 = light.radius * light.radius;
        if dist_sq >= max_r2 || dist_sq < 1e-6 {
            continue;
        }

        let dist = dist_sq.sqrt();
        let l_dir = to_light.scale(1.0 / dist);
        let window = (1.0 - dist_sq / max_r2).max(0.0);
        let atten = (window * window) / (1.0 + dist_sq * 0.38);

        let ndotl = normal.dot(l_dir);
        let diff = ndotl.max(0.0);
        let wrap = ((ndotl + 0.25) / 1.25).max(0.0) * 0.16;

        let light_energy = light.color.scale(light.intensity * atten);
        let ao_mix = 0.42 + 0.58 * ao;
        color = color.add(albedo.mul_comp(light_energy).scale((diff + wrap) * ao_mix));

        if diff > 0.0 {
            let half_vec = l_dir.add(view_dir).normalize();
            let spec = normal.dot(half_vec).max(0.0).powf(shininess) * spec_strength;
            color = color.add(light_energy.scale(spec * 0.65 * ao_mix));
        }
    }

    let fresnel = (1.0 - normal.dot(view_dir).max(0.0)).powf(3.0);
    let rim_col = Vec3f::new(0.04, 0.09, 0.15).lerp(Vec3f::new(0.06, 0.22, 0.12), storm_intensity);
    color =
        color.add(rim_col.scale(fresnel * spec_strength * (0.35 + 0.45 * storm_intensity) * ao));

    color.add(emissive)
}

#[inline]
pub(super) fn hash_i32(x: i32) -> f32 {
    let mut n = (x as u32).wrapping_mul(0x27d4_eb2d);
    n ^= n >> 15;
    n = n.wrapping_mul(0x85eb_ca6b);
    n ^= n >> 13;
    (n & 0xFFFF) as f32 / 65_535.0
}

#[inline]
pub(super) fn hash_2i(x: i32, y: i32) -> f32 {
    hash_i32(
        x.wrapping_mul(374_761_393)
            .wrapping_add(y.wrapping_mul(668_265_263)),
    )
}
