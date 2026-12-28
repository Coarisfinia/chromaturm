//! Zero-dependency, pure-Rust 3D perspective software rasterizer implementing [`RendererBackend`].
//!
//! 100% data-driven through [`lib_render_desc::MaterialPalette`], [`lib_render_desc::SurfacePattern`],
//! and [`ChunkSnapshotCache`] — zero `slice-*` imports and zero direct `Simulation::voxels()` reads.

use std::collections::BTreeMap;
use std::ops::{Add, Sub};
use std::time::Instant;

use chromaturm_core::{ChunkCoord, VoxelMaterialId};
use lib_render_desc::{MaterialPalette, SurfacePattern};

use crate::render_consumer::ChunkSnapshotCache;

use super::math::{Vec3f, Vec4f, aces_tonemap, linear_to_srgb_u8, smoothstep};
use super::mesher::{ChunkMesh, VoxelVertex, mesh_chunk_with_cutaways};
use super::png::RgbaFramebuffer;
use super::{FrameStats, PointLight, RenderFrameInput, RendererBackend};

const NEAR_CLIP_EPS: f32 = 1e-4;
const MAX_ACTIVE_LIGHTS: usize = 32;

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
        let def = self.palette.get(material);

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
                        self.depth_buffer[idx] = depth;

                        let w_recip = b0 * v0.inv_w + b1 * v1.inv_w + b2 * v2.inv_w;
                        let inv_w_sum = 1.0 / w_recip.max(1e-8);
                        let p0 = b0 * v0.inv_w * inv_w_sum;
                        let p1 = b1 * v1.inv_w * inv_w_sum;
                        let p2 = b2 * v2.inv_w * inv_w_sum;

                        let world_pos = Vec3f::new(
                            p0 * v0.world.x + p1 * v1.world.x + p2 * v2.world.x,
                            p0 * v0.world.y + p1 * v1.world.y + p2 * v2.world.y,
                            p0 * v0.world.z + p1 * v1.world.z + p2 * v2.world.z,
                        );
                        let uv = [
                            p0 * v0.uv[0] + p1 * v1.uv[0] + p2 * v2.uv[0],
                            p0 * v0.uv[1] + p1 * v1.uv[1] + p2 * v2.uv[1],
                        ];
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

impl RendererBackend for SoftwareRenderer {
    fn name(&self) -> &'static str {
        "pure-rust-software-rasterizer"
    }

    fn viewport(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    fn resize(&mut self, width: u32, height: u32) {
        let w = width.max(1);
        let h = height.max(1);
        if self.width == w && self.height == h {
            return;
        }
        self.width = w;
        self.height = h;
        let pixel_count = (w as usize) * (h as usize);
        self.hdr_buffer.resize(pixel_count, Vec3f::ZERO);
        self.depth_buffer.resize(pixel_count, f32::INFINITY);
        self.framebuffer = RgbaFramebuffer::new(w, h);
    }

    fn set_cutaway_y(&mut self, cutaway_y: i32) {
        self.cutaway_y = cutaway_y;
    }

    fn set_front_cutaway_z(&mut self, front_cutaway_z: Option<i32>) {
        self.front_cutaway_z = front_cutaway_z;
    }

    fn set_material_palette(&mut self, palette: MaterialPalette) {
        self.palette = palette;
    }

    fn sync_dirty_chunks(&mut self, chunks: &ChunkSnapshotCache, dirty_chunks: &[ChunkCoord]) {
        if dirty_chunks.is_empty() {
            return;
        }
        let start = Instant::now();
        for &coord in dirty_chunks {
            let mesh = mesh_chunk_with_cutaways(
                chunks,
                coord,
                self.cutaway_y,
                self.front_cutaway_z,
                &self.palette,
            );
            if mesh.solid_voxels == 0 {
                self.chunk_meshes.remove(&coord);
            } else {
                self.chunk_meshes.insert(coord, mesh);
            }
        }
        self.last_remesh_us = u64::try_from(start.elapsed().as_micros()).unwrap_or(u64::MAX);
    }

    fn render_frame(&mut self, frame: &RenderFrameInput<'_>) -> FrameStats {
        let render_start = Instant::now();
        let storm_intensity = frame.weather.map_or(0.0, |w| w.storm_intensity());

        self.paint_cyberpunk_backdrop(storm_intensity);
        self.depth_buffer.fill(f32::INFINITY);

        let aspect = (self.width as f32) / (self.height.max(1) as f32);
        let vp = frame.camera.view_projection(aspect);
        let eye = frame.camera.position;

        let mut active_lights: Vec<PointLight> = Vec::with_capacity(MAX_ACTIVE_LIGHTS);
        active_lights.extend_from_slice(frame.lights);

        if let Some(dynamic) = frame.dynamic_mesh {
            for &light in &dynamic.lights {
                if active_lights.len() < MAX_ACTIVE_LIGHTS {
                    active_lights.push(light);
                }
            }
        }

        let mut stats = FrameStats {
            width: self.width,
            height: self.height,
            active_chunks: self.chunk_meshes.len(),
            dynamic_entities: frame.dynamic_mesh.map_or(0, |d| d.entity_count),
            spark_bursts: frame.dynamic_mesh.map_or(0, |d| d.spark_count),
            rain_streaks: frame.dynamic_mesh.map_or(0, |d| d.rain_streak_count),
            ..FrameStats::default()
        };

        for mesh in self.chunk_meshes.values() {
            stats.solid_voxels += mesh.solid_voxels;
            stats.visible_faces += mesh.visible_faces;
            stats.culled_faces += mesh.culled_faces;
            for &light in &mesh.emissive_lights {
                if active_lights.len() < MAX_ACTIVE_LIGHTS {
                    active_lights.push(light);
                }
            }
        }
        stats.active_lights = active_lights.len();

        let cutaway_limit = frame.cutaway_y as f32 + 1.0001;
        let front_cutaway_limit = frame.front_cutaway_z.map(|z| z as f32 + 1.0001);
        let width_f = self.width as f32;
        let height_f = self.height as f32;

        // 1. Rasterize chunked voxel geometry.
        let chunk_keys: Vec<ChunkCoord> = self.chunk_meshes.keys().copied().collect();
        for coord in chunk_keys {
            let mesh_verts: Vec<VoxelVertex>;
            let mesh_indices: Vec<u32>;
            {
                let mesh = &self.chunk_meshes[&coord];
                mesh_verts = mesh.vertices.clone();
                mesh_indices = mesh.indices.clone();
            }

            for tri in mesh_indices.as_chunks::<3>().0 {
                let v0 = mesh_verts[tri[0] as usize];
                let v1 = mesh_verts[tri[1] as usize];
                let v2 = mesh_verts[tri[2] as usize];

                let max_y = v0.position.y.max(v1.position.y).max(v2.position.y);
                if max_y > cutaway_limit {
                    continue;
                }
                if let Some(z_limit) = front_cutaway_limit {
                    let max_z = v0.position.z.max(v1.position.z).max(v2.position.z);
                    if max_z > z_limit {
                        continue;
                    }
                }

                stats.triangles_submitted += 1;

                let c0 = ClipVertex {
                    clip: vp.mul_vec4(Vec4f::new(v0.position.x, v0.position.y, v0.position.z, 1.0)),
                    world: v0.position,
                    uv: v0.uv,
                    ao: v0.ao,
                };
                let c1 = ClipVertex {
                    clip: vp.mul_vec4(Vec4f::new(v1.position.x, v1.position.y, v1.position.z, 1.0)),
                    world: v1.position,
                    uv: v1.uv,
                    ao: v1.ao,
                };
                let c2 = ClipVertex {
                    clip: vp.mul_vec4(Vec4f::new(v2.position.x, v2.position.y, v2.position.z, 1.0)),
                    world: v2.position,
                    uv: v2.uv,
                    ao: v2.ao,
                };

                let mut clipped = [c0; 4];
                let clipped_len = clip_triangle_near([c0, c1, c2], &mut clipped);
                if clipped_len < 3 {
                    continue;
                }

                for fan in 1..(clipped_len - 1) {
                    let s0 = to_screen(clipped[0], width_f, height_f);
                    let s1 = to_screen(clipped[fan], width_f, height_f);
                    let s2 = to_screen(clipped[fan + 1], width_f, height_f);

                    if self.rasterize_triangle(
                        s0,
                        s1,
                        s2,
                        v0.normal,
                        v0.material,
                        eye,
                        &active_lights,
                        storm_intensity,
                        &mut stats.pixels_shaded,
                    ) {
                        stats.triangles_rasterized += 1;
                    }
                }
            }
        }

        // 2. Rasterize blocky voxel entity assemblies, spark bursts & rain streaks.
        if let Some(dynamic) = frame.dynamic_mesh {
            for tri in dynamic.indices.as_chunks::<3>().0 {
                let v0 = dynamic.vertices[tri[0] as usize];
                let v1 = dynamic.vertices[tri[1] as usize];
                let v2 = dynamic.vertices[tri[2] as usize];

                stats.triangles_submitted += 1;

                let c0 = ClipVertex {
                    clip: vp.mul_vec4(Vec4f::new(v0.position.x, v0.position.y, v0.position.z, 1.0)),
                    world: v0.position,
                    uv: v0.uv,
                    ao: v0.ao,
                };
                let c1 = ClipVertex {
                    clip: vp.mul_vec4(Vec4f::new(v1.position.x, v1.position.y, v1.position.z, 1.0)),
                    world: v1.position,
                    uv: v1.uv,
                    ao: v1.ao,
                };
                let c2 = ClipVertex {
                    clip: vp.mul_vec4(Vec4f::new(v2.position.x, v2.position.y, v2.position.z, 1.0)),
                    world: v2.position,
                    uv: v2.uv,
                    ao: v2.ao,
                };

                let mut clipped = [c0; 4];
                let clipped_len = clip_triangle_near([c0, c1, c2], &mut clipped);
                if clipped_len < 3 {
                    continue;
                }

                for fan in 1..(clipped_len - 1) {
                    let s0 = to_screen(clipped[0], width_f, height_f);
                    let s1 = to_screen(clipped[fan], width_f, height_f);
                    let s2 = to_screen(clipped[fan + 1], width_f, height_f);

                    if self.rasterize_triangle(
                        s0,
                        s1,
                        s2,
                        v0.normal,
                        v0.material,
                        eye,
                        &active_lights,
                        storm_intensity,
                        &mut stats.pixels_shaded,
                    ) {
                        stats.triangles_rasterized += 1;
                    }
                }
            }
        }

        self.postprocess_bloom_and_tonemap();
        stats.remesh_us = self.last_remesh_us;
        stats.render_us = u64::try_from(render_start.elapsed().as_micros()).unwrap_or(u64::MAX);
        stats
    }

    fn framebuffer(&self) -> Option<&RgbaFramebuffer> {
        Some(&self.framebuffer)
    }
}

/// Clips a triangle against the right-handed `[0, 1]` near plane (`clip.z >= 0 && clip.w >= eps`).
fn clip_triangle_near(input: [ClipVertex; 3], out: &mut [ClipVertex; 4]) -> usize {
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
fn to_screen(v: ClipVertex, width: f32, height: f32) -> ScreenVertex {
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
fn edge_fn(ax: f32, ay: f32, bx: f32, by: f32, px: f32, py: f32) -> f32 {
    (bx - ax) * (py - ay) - (by - ay) * (px - ax)
}

#[allow(clippy::too_many_arguments)]
#[inline]
fn shade_fragment(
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
fn hash_i32(x: i32) -> f32 {
    let mut n = (x as u32).wrapping_mul(0x27d4_eb2d);
    n ^= n >> 15;
    n = n.wrapping_mul(0x85eb_ca6b);
    n ^= n >> 13;
    (n & 0xFFFF) as f32 / 65_535.0
}

#[inline]
fn hash_2i(x: i32, y: i32) -> f32 {
    hash_i32(
        x.wrapping_mul(374_761_393)
            .wrapping_add(y.wrapping_mul(668_265_263)),
    )
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use chromaturm_core::VoxelChunk;
    use lib_render_desc::MaterialDef;

    use super::super::Camera;
    use super::*;

    #[test]
    fn renders_non_empty_voxel_scene_with_depth_and_neon_glow() {
        let mut palette = MaterialPalette::new();
        palette.register(
            1,
            MaterialDef {
                albedo: [0.052, 0.064, 0.095],
                emissive_rgb: [0.0, 0.0, 0.0],
                emissive_strength: 0.0,
                roughness: 0.52,
                specular: 0.48,
                shininess: 42.0,
                pattern: SurfacePattern::WetConcrete,
                neon_white_mix: 0.0,
            },
        );
        palette.register(
            2,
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
        palette.register(
            3,
            MaterialDef {
                albedo: [1.0, 0.10, 0.66],
                emissive_rgb: [1.0, 0.10, 0.66],
                emissive_strength: 3.0,
                roughness: 0.35,
                specular: 0.5,
                shininess: 48.0,
                pattern: SurfacePattern::NeonTube,
                neon_white_mix: 0.42,
            },
        );

        let mut chunk = VoxelChunk::new();
        chunk.set(0, 0, 0, 1);
        chunk.set(1, 0, 0, 2);
        chunk.set(0, 1, 0, 3);

        let coord = ChunkCoord::new(0, 0, 0);
        let mut cache = ChunkSnapshotCache::new();
        cache.insert(coord, Arc::new(chunk));

        let mut renderer = SoftwareRenderer::with_palette(160, 90, palette);
        renderer.sync_dirty_chunks(&cache, &[coord]);

        let camera = Camera {
            position: Vec3f::new(4.5, 3.8, 4.5),
            target: Vec3f::new(0.8, 0.6, 0.5),
            up: Vec3f::Y,
            fov_y_degrees: 45.0,
            near: 0.2,
            far: 100.0,
        };
        let stats = renderer.render_frame(&RenderFrameInput {
            camera: &camera,
            lights: &[],
            cutaway_y: 16,
            front_cutaway_z: None,
            dynamic_mesh: None,
            weather: None,
            ui_tree: None,
        });

        assert_eq!(stats.active_chunks, 1);
        assert_eq!(stats.solid_voxels, 3);
        assert_eq!(stats.culled_faces, 4);
        assert_eq!(stats.visible_faces, 14);
        assert!(stats.triangles_rasterized > 0);
        assert!(stats.pixels_shaded > 100);

        let png = renderer.framebuffer().unwrap().encode_png();
        assert!(png.len() > 1000);
        assert_eq!(&png[0..8], &[137, 80, 78, 71, 13, 10, 26, 10]);
    }
}
