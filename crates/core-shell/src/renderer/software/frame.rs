use std::time::Instant;

use chromaturm_core::ChunkCoord;
use lib_render_desc::MaterialPalette;

use crate::render_consumer::ChunkSnapshotCache;
use crate::renderer::math::{Vec3f, Vec4f};
use crate::renderer::mesher::{VoxelVertex, mesh_chunk_with_cutaways};
use crate::renderer::png::RgbaFramebuffer;
use crate::renderer::{FrameStats, PointLight, RenderFrameInput, RendererBackend};

use super::shading::{clip_triangle_near, to_screen};
use super::{ClipVertex, MAX_ACTIVE_LIGHTS, SoftwareRenderer};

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
                        v0.tint_packed,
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
                        v0.tint_packed,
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
