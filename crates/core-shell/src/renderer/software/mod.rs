//! Zero-dependency, pure-Rust 3D perspective software rasterizer implementing [`RendererBackend`].

use std::collections::BTreeMap;
use std::ops::Add;

use chromaturm_core::{ChunkCoord, VoxelMaterialId};
use lib_render_desc::MaterialPalette;

use crate::renderer::PointLight;
use crate::renderer::math::{Vec3f, Vec4f, aces_tonemap, linear_to_srgb_u8, smoothstep};
use crate::renderer::mesher::ChunkMesh;
use crate::renderer::png::RgbaFramebuffer;

use shading::{edge_fn, hash_2i, hash_i32, shade_fragment, should_discard_fragment};

const NEAR_CLIP_EPS: f32 = 1e-4;
const MAX_ACTIVE_LIGHTS: usize = 64;

#[derive(Debug, Clone, Copy)]
struct ClipVertex {
    clip: Vec4f,
    world: Vec3f,
    uv: [f32; 2],
    ao: f32,
}

impl ClipVertex {
    #[inline]
    fn lerp(self, rhs: Self, t: f32) -> Self {
        Self {
            clip: self.clip.lerp(rhs.clip, t),
            world: self.world.lerp(rhs.world, t),
            uv: [
                self.uv[0] + (rhs.uv[0] - self.uv[0]) * t,
                self.uv[1] + (rhs.uv[1] - self.uv[1]) * t,
            ],
            ao: self.ao + (rhs.ao - self.ao) * t,
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct ScreenVertex {
    sx: f32,
    sy: f32,
    depth: f32,
    inv_w: f32,
    world: Vec3f,
    uv: [f32; 2],
    ao: f32,
}

/// Pure-Rust CPU 3D renderer implementing [`RendererBackend`].
#[derive(Debug)]
pub struct SoftwareRenderer {
    width: u32,
    height: u32,
    cutaway_y: i32,
    front_cutaway_z: Option<i32>,
    palette: MaterialPalette,
    chunk_meshes: BTreeMap<ChunkCoord, ChunkMesh>,
    hdr_buffer: Vec<Vec3f>,
    depth_buffer: Vec<f32>,
    framebuffer: RgbaFramebuffer,
    last_remesh_us: u64,
}

impl SoftwareRenderer {
    pub fn new(width: u32, height: u32) -> Self {
        Self::with_palette(width, height, MaterialPalette::new())
    }

    pub fn with_palette(width: u32, height: u32, palette: MaterialPalette) -> Self {
        let w = width.max(1);
        let h = height.max(1);
        let pixel_count = (w as usize) * (h as usize);
        Self {
            width: w,
            height: h,
            cutaway_y: i32::MAX,
            front_cutaway_z: None,
            palette,
            chunk_meshes: BTreeMap::new(),
            hdr_buffer: vec![Vec3f::ZERO; pixel_count],
            depth_buffer: vec![f32::INFINITY; pixel_count],
            framebuffer: RgbaFramebuffer::new(w, h),
            last_remesh_us: 0,
        }
    }

    pub fn chunk_mesh_count(&self) -> usize {
        self.chunk_meshes.len()
    }

    fn paint_cyberpunk_backdrop(&mut self, storm_intensity: f32) {
        let w = self.width as usize;
        let h = self.height as usize;
        let inv_w = 1.0 / (w.max(1) as f32);
        let inv_h = 1.0 / (h.max(1) as f32);
        let storm = storm_intensity.clamp(0.0, 1.0);

        let zenith = Vec3f::new(0.010, 0.015, 0.038).lerp(Vec3f::new(0.008, 0.032, 0.036), storm);
        let mid_sky = Vec3f::new(0.022, 0.024, 0.062).lerp(Vec3f::new(0.014, 0.056, 0.058), storm);
        let horizon_left =
            Vec3f::new(0.080, 0.022, 0.095).lerp(Vec3f::new(0.025, 0.110, 0.065), storm);
        let horizon_right =
            Vec3f::new(0.014, 0.068, 0.098).lerp(Vec3f::new(0.018, 0.135, 0.085), storm);
        let lower_abyss =
            Vec3f::new(0.008, 0.010, 0.024).lerp(Vec3f::new(0.007, 0.022, 0.020), storm);

        for y in 0..h {
            let v = (y as f32 + 0.5) * inv_h; // 0 = top, 1 = bottom
            let row_start = y * w;
            for x in 0..w {
                let u = (x as f32 + 0.5) * inv_w;

                let horizon_color = horizon_left.lerp(horizon_right, u);
                let upper = zenith.lerp(mid_sky, smoothstep(0.0, 0.48, v));
                let horizon_glow = (1.0 - ((v - 0.58) / 0.28).abs()).clamp(0.0, 1.0);
                let mut sky = upper
                    .lerp(lower_abyss, smoothstep(0.55, 0.98, v))
                    .add(horizon_color.scale(horizon_glow * horizon_glow * 0.68));

                // Subtle distant megacity tower silhouettes near the horizon line.
                let col_bucket = (u * 38.0).floor() as i32;
                let tower_hash = hash_i32(col_bucket);
                let tower_top = 0.34 + tower_hash * 0.30;
                if v > tower_top && v < 0.82 {
                    let silhouette_fade = 1.0 - smoothstep(0.62, 0.82, v);
                    let tower_tint = Vec3f::new(0.009, 0.011, 0.025)
                        .lerp(Vec3f::new(0.007, 0.020, 0.022), storm);
                    sky = sky.lerp(tower_tint, 0.55 * silhouette_fade);

                    // Sparse distant neon apartment windows on background towers.
                    let wx = (u * 380.0).floor() as i32;
                    let wy = (v * 210.0).floor() as i32;
                    if (wx & 1) == 0 && (wy % 3) == 0 {
                        let win_h = hash_2i(wx, wy);
                        if win_h > 0.945 {
                            let win_col = if win_h > 0.975 {
                                Vec3f::new(0.08, 0.55, 0.68)
                                    .lerp(Vec3f::new(0.14, 0.72, 0.36), storm)
                            } else {
                                Vec3f::new(0.62, 0.14, 0.42)
                            };
                            sky = sky.add(win_col.scale(0.42 * silhouette_fade));
                        }
                    }
                }

                // Subtle atmospheric storm rain haze in the distant sky backdrop.
                let streak = ((u * 42.0 + v * 12.0).sin() * 0.5 + 0.5).powf(8.0);
                let streak_col =
                    Vec3f::new(0.008, 0.015, 0.024).lerp(Vec3f::new(0.010, 0.036, 0.024), storm);
                sky = sky.add(streak_col.scale(streak * (0.28 + 0.22 * storm)));

                self.hdr_buffer[row_start + x] = sky;
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn rasterize_triangle(
        &mut self,
        v0: ScreenVertex,
        v1: ScreenVertex,
        v2: ScreenVertex,
        normal: Vec3f,
        material: VoxelMaterialId,
        tint_packed: u32,
        eye: Vec3f,
        lights: &[PointLight],
        storm_intensity: f32,
        pixels_shaded: &mut usize,
    ) -> bool {
        // Screen space has +Y downward, so CCW front-facing triangles have negative signed area.
        let area = edge_fn(v0.sx, v0.sy, v1.sx, v1.sy, v2.sx, v2.sy);
        if area >= -1e-5 {
            return false;
        }
        let inv_area = 1.0 / area;

        let min_x = v0.sx.min(v1.sx).min(v2.sx).floor().max(0.0) as i32;
        let max_x = v0
            .sx
            .max(v1.sx)
            .max(v2.sx)
            .ceil()
            .min((self.width as i32 - 1) as f32) as i32;
        let min_y = v0.sy.min(v1.sy).min(v2.sy).floor().max(0.0) as i32;
        let max_y = v0
            .sy
            .max(v1.sy)
            .max(v2.sy)
            .ceil()
            .min((self.height as i32 - 1) as f32) as i32;

        if min_x > max_x || min_y > max_y {
            return false;
        }

        let width_usize = self.width as usize;

        let dx12 = v1.sy - v2.sy;
        let dy12 = v2.sx - v1.sx;
        let dx20 = v2.sy - v0.sy;
        let dy20 = v0.sx - v2.sx;
        let dx01 = v0.sy - v1.sy;
        let dy01 = v1.sx - v0.sx;

        let start_x = min_x as f32 + 0.5;
        let start_y = min_y as f32 + 0.5;

        let mut row_e0 = edge_fn(v1.sx, v1.sy, v2.sx, v2.sy, start_x, start_y);
        let mut row_e1 = edge_fn(v2.sx, v2.sy, v0.sx, v0.sy, start_x, start_y);
        let mut row_e2 = edge_fn(v0.sx, v0.sy, v1.sx, v1.sy, start_x, start_y);

        let mut shaded_any = false;
        let mut def = self.palette.get(material);
        let tint_mode = (tint_packed >> 24) & 255;
        if tint_mode > 0 {
            let rgb = [
                (tint_packed & 255) as u8,
                ((tint_packed >> 8) & 255) as u8,
                ((tint_packed >> 16) & 255) as u8,
            ];
            let linear = lib_render_desc::PawnPalette::srgb_to_linear(rgb);
            def.albedo = linear;
            def.pattern = lib_render_desc::SurfacePattern::Plain;
            if tint_mode >= 2 {
                def.emissive_rgb = linear;
                def.emissive_strength = def.emissive_strength.max(2.4);
            }
        }

        for py in min_y..=max_y {
            let mut e0 = row_e0;
            let mut e1 = row_e1;
            let mut e2 = row_e2;
            let row_offset = (py as usize) * width_usize;

            for px in min_x..=max_x {
                if e0 <= 0.0 && e1 <= 0.0 && e2 <= 0.0 {
                    let b0 = e0 * inv_area;
                    let b1 = e1 * inv_area;
                    let b2 = e2 * inv_area;

                    let depth = b0 * v0.depth + b1 * v1.depth + b2 * v2.depth;
                    let idx = row_offset + (px as usize);

                    if depth >= 0.0 && depth < self.depth_buffer[idx] {
                        let w_recip = b0 * v0.inv_w + b1 * v1.inv_w + b2 * v2.inv_w;
                        let inv_w_sum = 1.0 / w_recip.max(1e-8);
                        let p0 = b0 * v0.inv_w * inv_w_sum;
                        let p1 = b1 * v1.inv_w * inv_w_sum;
                        let p2 = b2 * v2.inv_w * inv_w_sum;

                        let uv = [
                            p0 * v0.uv[0] + p1 * v1.uv[0] + p2 * v2.uv[0],
                            p0 * v0.uv[1] + p1 * v1.uv[1] + p2 * v2.uv[1],
                        ];
                        if should_discard_fragment(uv, def) {
                            e0 += dx12;
                            e1 += dx20;
                            e2 += dx01;
                            continue;
                        }

                        self.depth_buffer[idx] = depth;

                        let world_pos = Vec3f::new(
                            p0 * v0.world.x + p1 * v1.world.x + p2 * v2.world.x,
                            p0 * v0.world.y + p1 * v1.world.y + p2 * v2.world.y,
                            p0 * v0.world.z + p1 * v1.world.z + p2 * v2.world.z,
                        );
                        let ao = (p0 * v0.ao + p1 * v1.ao + p2 * v2.ao).clamp(0.25, 1.0);

                        self.hdr_buffer[idx] = shade_fragment(
                            world_pos,
                            normal,
                            uv,
                            ao,
                            def,
                            eye,
                            lights,
                            storm_intensity,
                        );
                        *pixels_shaded += 1;
                        shaded_any = true;
                    }
                }

                e0 += dx12;
                e1 += dx20;
                e2 += dx01;
            }

            row_e0 += dy12;
            row_e1 += dy20;
            row_e2 += dy01;
        }

        shaded_any
    }

    /// Runs quarter-resolution separable Gaussian bloom over HDR neon highlights and
    /// writes ACES-tonemapped sRGB pixels into `self.framebuffer`.
    fn postprocess_bloom_and_tonemap(&mut self) {
        let w = self.width as usize;
        let h = self.height as usize;

        let bw = (w / 4).max(1);
        let bh = (h / 4).max(1);
        let mut bright = vec![Vec3f::ZERO; bw * bh];

        // 1. Threshold + 4x4 box downsample into bloom buffer.
        for by in 0..bh {
            let sy0 = (by * 4).min(h - 1);
            let sy1 = (sy0 + 4).min(h);
            for bx in 0..bw {
                let sx0 = (bx * 4).min(w - 1);
                let sx1 = (sx0 + 4).min(w);
                let mut sum = Vec3f::ZERO;
                let mut count = 0.0_f32;
                for sy in sy0..sy1 {
                    let row = sy * w;
                    for sx in sx0..sx1 {
                        let c = self.hdr_buffer[row + sx];
                        let excess = Vec3f::new(
                            (c.x - 0.92).max(0.0),
                            (c.y - 0.92).max(0.0),
                            (c.z - 0.92).max(0.0),
                        );
                        sum = sum.add(excess);
                        count += 1.0;
                    }
                }
                bright[by * bw + bx] = sum.scale(1.0 / count.max(1.0));
            }
        }

        // 2. Two separable 9-tap Gaussian blur passes for smooth neon halos.
        let mut scratch = vec![Vec3f::ZERO; bw * bh];
        const KERNEL: [f32; 5] = [0.227_027, 0.194_595, 0.121_622, 0.054_054, 0.016_216];

        for _ in 0..2 {
            for y in 0..bh {
                let row = y * bw;
                for x in 0..bw {
                    let mut acc = bright[row + x].scale(KERNEL[0]);
                    for (tap, &weight) in KERNEL.iter().enumerate().skip(1) {
                        let lx = x.saturating_sub(tap);
                        let rx = (x + tap).min(bw - 1);
                        acc = acc.add(bright[row + lx].add(bright[row + rx]).scale(weight));
                    }
                    scratch[row + x] = acc;
                }
            }
            for y in 0..bh {
                for x in 0..bw {
                    let mut acc = scratch[y * bw + x].scale(KERNEL[0]);
                    for (tap, &weight) in KERNEL.iter().enumerate().skip(1) {
                        let uy = y.saturating_sub(tap);
                        let dy = (y + tap).min(bh - 1);
                        acc = acc.add(scratch[uy * bw + x].add(scratch[dy * bw + x]).scale(weight));
                    }
                    bright[y * bw + x] = acc;
                }
            }
        }

        // 3. Bilinear upsample + vignette + ACES filmic tone map + sRGB output.
        let inv_w = 1.0 / (w.max(1) as f32);
        let inv_h = 1.0 / (h.max(1) as f32);
        let pixels = self.framebuffer.pixels_mut();

        for y in 0..h {
            let fy = ((y as f32 + 0.5) * 0.25 - 0.5).clamp(0.0, (bh - 1) as f32);
            let y0 = fy.floor() as usize;
            let y1 = (y0 + 1).min(bh - 1);
            let ty = fy - y0 as f32;
            let ny = (y as f32 + 0.5) * inv_h - 0.5;

            for x in 0..w {
                let fx = ((x as f32 + 0.5) * 0.25 - 0.5).clamp(0.0, (bw - 1) as f32);
                let x0 = fx.floor() as usize;
                let x1 = (x0 + 1).min(bw - 1);
                let tx = fx - x0 as f32;

                let b00 = bright[y0 * bw + x0];
                let b10 = bright[y0 * bw + x1];
                let b01 = bright[y1 * bw + x0];
                let b11 = bright[y1 * bw + x1];
                let bloom = b00.lerp(b10, tx).lerp(b01.lerp(b11, tx), ty);

                let nx = (x as f32 + 0.5) * inv_w - 0.5;
                let r2 = nx * nx + ny * ny;
                let vignette = (1.0 - r2 * 0.55).clamp(0.68, 1.0);

                let hdr = self.hdr_buffer[y * w + x]
                    .add(bloom.scale(0.88))
                    .scale(1.12 * vignette);
                let mapped = aces_tonemap(hdr);

                let out_idx = (y * w + x) * 4;
                pixels[out_idx] = linear_to_srgb_u8(mapped.x);
                pixels[out_idx + 1] = linear_to_srgb_u8(mapped.y);
                pixels[out_idx + 2] = linear_to_srgb_u8(mapped.z);
                pixels[out_idx + 3] = 255;
            }
        }
    }
}

mod frame;
mod shading;

#[cfg(test)]
mod tests;
