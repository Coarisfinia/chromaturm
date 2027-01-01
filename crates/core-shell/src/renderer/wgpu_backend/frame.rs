use std::sync::mpsc;
use std::time::Instant;

use crate::egui_hud;
use crate::renderer::{FrameStats, PointLight, RenderFrameInput};

use super::pipelines::encode_fullscreen_pass;
use super::{
    EguiRenderTarget, FRAME_UNIFORM_U32_LEN, GPU_LIGHT_STRIDE_U32, MAX_GPU_LIGHTS, WgpuBackend,
};

impl WgpuBackend {
    pub(super) fn prepare_frame_and_encode(
        &mut self,
        frame: &RenderFrameInput<'_>,
        surface_target: Option<(&wgpu::TextureView, wgpu::TextureFormat)>,
        readback_to_cpu: bool,
        egui_raw_input: Option<egui::RawInput>,
    ) -> FrameStats {
        let render_start = Instant::now();
        let storm_intensity = frame.weather.map_or(0.0, |w| w.storm_intensity());
        let aspect = (self.width as f32) / (self.height.max(1) as f32);
        let vp = frame.camera.view_projection(aspect);
        let eye = frame.camera.position;

        // Collect up to 64 dynamic neon point lights (accent + dynamic entities/sparks/weather + chunk emitters).
        let mut active_lights: Vec<PointLight> = Vec::with_capacity(MAX_GPU_LIGHTS);
        for &light in frame.lights {
            if active_lights.len() < MAX_GPU_LIGHTS {
                active_lights.push(light);
            }
        }
        if let Some(dynamic) = frame.dynamic_mesh {
            for &light in &dynamic.lights {
                if active_lights.len() < MAX_GPU_LIGHTS {
                    active_lights.push(light);
                }
            }
        }

        let mut stats = FrameStats {
            width: self.width,
            height: self.height,
            active_chunks: self.gpu_chunks.len(),
            dynamic_entities: frame.dynamic_mesh.map_or(0, |d| d.entity_count),
            spark_bursts: frame.dynamic_mesh.map_or(0, |d| d.spark_count),
            rain_streaks: frame.dynamic_mesh.map_or(0, |d| d.rain_streak_count),
            ..FrameStats::default()
        };

        for chunk in self.gpu_chunks.values() {
            stats.solid_voxels += chunk.solid_voxels;
            stats.visible_faces += chunk.visible_faces;
            stats.culled_faces += chunk.culled_faces;
            stats.triangles_submitted += chunk.triangle_count;
            for &light in &chunk.emissive_lights {
                if active_lights.len() < MAX_GPU_LIGHTS {
                    active_lights.push(light);
                }
            }
        }

        let dynamic_index_count = if let Some(dynamic) = frame.dynamic_mesh {
            stats.triangles_submitted += dynamic.triangle_count();
            self.upload_dynamic_mesh(&dynamic.vertices, &dynamic.indices)
        } else {
            0
        };

        // Hardware rasterizes all submitted visible chunk & dynamic triangles.
        stats.triangles_rasterized = stats.triangles_submitted;
        stats.active_lights = active_lights.len();
        stats.pixels_shaded = (self.width as usize) * (self.height as usize);

        // Flush any newly encountered materials into the GPU material table before binding.
        self.flush_material_buffer();

        // Upload point lights buffer.
        let mut light_words = vec![0u32; MAX_GPU_LIGHTS * GPU_LIGHT_STRIDE_U32];
        for (i, light) in active_lights.iter().enumerate() {
            let base = i * GPU_LIGHT_STRIDE_U32;
            light_words[base] = light.position.x.to_bits();
            light_words[base + 1] = light.position.y.to_bits();
            light_words[base + 2] = light.position.z.to_bits();
            light_words[base + 3] = light.radius.to_bits();
            light_words[base + 4] = light.color.x.to_bits();
            light_words[base + 5] = light.color.y.to_bits();
            light_words[base + 6] = light.color.z.to_bits();
            light_words[base + 7] = light.intensity.to_bits();
        }
        self.queue
            .write_buffer(&self.light_buffer, 0, bytemuck::cast_slice(&light_words));

        // Upload per-frame camera, cutaway, weather, and light count uniforms.
        let cutaway_limit = frame.cutaway_y as f32 + 1.0001;
        let front_cutaway_limit = frame.front_cutaway_z.map_or(1e9_f32, |z| z as f32 + 1.0001);
        let mut frame_words = [0u32; FRAME_UNIFORM_U32_LEN];
        let mut cursor = 0;
        for col in vp.cols {
            for v in col {
                frame_words[cursor] = v.to_bits();
                cursor += 1;
            }
        }
        frame_words[16] = eye.x.to_bits();
        frame_words[17] = eye.y.to_bits();
        frame_words[18] = eye.z.to_bits();
        frame_words[19] = storm_intensity.to_bits();
        frame_words[20] = (self.width as f32).to_bits();
        frame_words[21] = (self.height as f32).to_bits();
        frame_words[22] = cutaway_limit.to_bits();
        frame_words[23] = front_cutaway_limit.to_bits();
        frame_words[24] = u32::try_from(active_lights.len()).unwrap_or(MAX_GPU_LIGHTS as u32);
        frame_words[25] = u32::try_from(self.gpu_materials.len()).unwrap_or(1);
        frame_words[26] = self.frame_counter;
        frame_words[27] = 0;
        self.queue.write_buffer(
            &self.frame_uniform_buffer,
            0,
            bytemuck::cast_slice(&frame_words),
        );

        if let Some((_, surface_format)) = surface_target {
            self.ensure_surface_composite(surface_format);
        }

        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("chromaturm-frame-encoder"),
            });

        // Pass 1: HDR cyberpunk skyline backdrop + 3D depth-tested voxel chunks & dynamic entities.
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("hdr-scene-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.targets.hdr_view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: 0.01,
                            g: 0.015,
                            b: 0.035,
                            a: 1.0,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.targets.depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
            });

            // 1a. Cyberpunk night skyline & storm atmosphere backdrop.
            pass.set_pipeline(&self.backdrop_pipeline);
            pass.set_bind_group(0, &self.scene_bg, &[]);
            pass.draw(0..3, 0..1);

            // 1b. Culled chunk voxel geometry + dynamic articulated voxel assemblies.
            pass.set_pipeline(&self.voxel_pipeline);
            pass.set_bind_group(0, &self.scene_bg, &[]);

            for chunk in self.gpu_chunks.values() {
                pass.set_vertex_buffer(0, chunk.vertex_buffer.slice(..));
                pass.set_index_buffer(chunk.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
                pass.draw_indexed(0..chunk.index_count, 0, 0..1);
            }

            if dynamic_index_count > 0
                && let Some(dyn_gpu) = &self.dynamic_gpu
            {
                // Dynamic entities are filtered by base height in `build_dynamic_voxel_mesh`
                // and must not be sliced mid-body by the chunk cutaway fragment plane.
                pass.set_pipeline(&self.dynamic_voxel_pipeline);
                pass.set_bind_group(0, &self.scene_bg, &[]);
                pass.set_vertex_buffer(0, dyn_gpu.vertex_buffer.slice(..));
                pass.set_index_buffer(dyn_gpu.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
                pass.draw_indexed(0..dynamic_index_count, 0, 0..1);
            }
        }

        // Pass 2: Quarter-res bright-pass threshold + 4x4 downsample (`hdr` -> `bloom_a`).
        encode_fullscreen_pass(
            &mut encoder,
            "bloom-downsample-pass",
            &self.targets.bloom_a_view,
            &self.bloom_downsample_pipeline,
            &self.targets.bg_downsample,
        );

        // Pass 3: Two iterations of separable 9-tap Gaussian blur (`bloom_a <-> bloom_b`).
        for _ in 0..2 {
            encode_fullscreen_pass(
                &mut encoder,
                "bloom-blur-h-pass",
                &self.targets.bloom_b_view,
                &self.bloom_blur_pipeline,
                &self.targets.bg_blur_h,
            );
            encode_fullscreen_pass(
                &mut encoder,
                "bloom-blur-v-pass",
                &self.targets.bloom_a_view,
                &self.bloom_blur_pipeline,
                &self.targets.bg_blur_v,
            );
        }

        // Pass 4: Composite + vignette + ACES filmic tone map into target (surface or offscreen).
        if let Some((surface_view, _)) = surface_target {
            if let Some(surface_comp) = &self.targets.surface_composite {
                encode_fullscreen_pass(
                    &mut encoder,
                    "surface-composite-pass",
                    surface_view,
                    &surface_comp.pipeline,
                    &surface_comp.bind_group,
                );
            }
        } else {
            encode_fullscreen_pass(
                &mut encoder,
                "offscreen-composite-pass",
                &self.targets.output_view,
                &self.composite_offscreen_pipeline,
                &self.targets.bg_composite_offscreen,
            );
        }

        // Pass 5: Stateless `egui` cyberpunk HUD overlay on top of the composited 2.5D scene.
        let mut extra_cmd_buffers = Vec::new();
        self.last_ui_actions.clear();
        if let Some(ui_tree) = frame.ui_tree {
            let mut raw_input = egui_raw_input.unwrap_or_else(|| egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::Vec2::new(self.width as f32, self.height as f32),
                )),
                ..Default::default()
            });
            if raw_input.screen_rect.is_none() {
                raw_input.screen_rect = Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::Vec2::new(self.width as f32, self.height as f32),
                ));
            }

            let (egui_target, color_view) =
                if let Some((surface_view, surface_format)) = surface_target {
                    let needs_new = self
                        .egui_surface
                        .as_ref()
                        .is_none_or(|(fmt, _)| *fmt != surface_format);
                    if needs_new {
                        let target = EguiRenderTarget::new(&self.device, surface_format);
                        self.egui_surface = Some((surface_format, target));
                    }
                    let (_, target) = self
                        .egui_surface
                        .as_mut()
                        .expect("surface egui target initialized");
                    (target, surface_view)
                } else {
                    (&mut self.egui_offscreen, &self.targets.output_view)
                };

            // Warm up egui layout once per independent target so auto-sized popovers/panels
            // settle cleanly even on single-frame headless `--screenshot` captures, while
            // uploading initial font-atlas `textures_delta` to THIS target's renderer.
            let hud_opts = egui_hud::HudRenderOptions {
                pseudo_l10n: self.pseudo_l10n,
            };
            if !egui_target.warmed_up {
                let warmup_output = egui_target.ctx.run(raw_input.clone(), |ctx| {
                    let _ = egui_hud::draw_ui_tree_with_options(ctx, ui_tree, hud_opts);
                });
                for (id, image_delta) in &warmup_output.textures_delta.set {
                    egui_target.renderer.update_texture(
                        &self.device,
                        &self.queue,
                        *id,
                        image_delta,
                    );
                }
                for id in &warmup_output.textures_delta.free {
                    egui_target.renderer.free_texture(id);
                }
                egui_target.warmed_up = true;
            }

            let mut frame_actions = Vec::new();
            let full_output = egui_target.ctx.run(raw_input, |ctx| {
                frame_actions = egui_hud::draw_ui_tree_with_options(ctx, ui_tree, hud_opts);
                egui_hud::viewport::draw(ctx, ui_tree, frame.camera, &mut frame_actions);
            });
            self.last_ui_actions = frame_actions;

            let pixels_per_point = full_output.pixels_per_point;
            let clipped_primitives = egui_target
                .ctx
                .tessellate(full_output.shapes, pixels_per_point);
            let screen_descriptor = egui_wgpu::ScreenDescriptor {
                size_in_pixels: [self.width, self.height],
                pixels_per_point,
            };

            for (id, image_delta) in &full_output.textures_delta.set {
                egui_target
                    .renderer
                    .update_texture(&self.device, &self.queue, *id, image_delta);
            }
            extra_cmd_buffers = egui_target.renderer.update_buffers(
                &self.device,
                &self.queue,
                &mut encoder,
                &clipped_primitives,
                &screen_descriptor,
            );

            {
                let pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("egui-hud-overlay-pass"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: color_view,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Load,
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                });
                let mut pass = pass.forget_lifetime();
                egui_target
                    .renderer
                    .render(&mut pass, &clipped_primitives, &screen_descriptor);
            }

            for id in &full_output.textures_delta.free {
                egui_target.renderer.free_texture(id);
            }
        }

        if readback_to_cpu {
            encoder.copy_texture_to_buffer(
                wgpu::TexelCopyTextureInfo {
                    texture: &self.targets.output_texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                wgpu::TexelCopyBufferInfo {
                    buffer: &self.targets.staging_buffer,
                    layout: wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(self.targets.padded_bytes_per_row),
                        rows_per_image: Some(self.height),
                    },
                },
                wgpu::Extent3d {
                    width: self.width,
                    height: self.height,
                    depth_or_array_layers: 1,
                },
            );
        }

        extra_cmd_buffers.push(encoder.finish());
        self.queue.submit(extra_cmd_buffers);

        if readback_to_cpu {
            self.readback_staging_buffer();
        }

        self.frame_counter = self.frame_counter.wrapping_add(1);
        stats.remesh_us = self.last_remesh_us;
        stats.render_us = u64::try_from(render_start.elapsed().as_micros()).unwrap_or(u64::MAX);
        stats
    }

    fn readback_staging_buffer(&mut self) {
        let slice = self.targets.staging_buffer.slice(..);
        let (tx, rx) = mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |res| {
            let _ = tx.send(res);
        });
        self.device.poll(wgpu::Maintain::Wait);
        rx.recv()
            .expect("GPU readback channel should receive map callback")
            .expect("GPU staging buffer map should succeed");

        {
            let data = slice.get_mapped_range();
            let row_bytes = (self.width as usize) * 4;
            let padded_row = self.targets.padded_bytes_per_row as usize;
            let dst = self.framebuffer.pixels_mut();
            for y in 0..(self.height as usize) {
                let src_start = y * padded_row;
                let dst_start = y * row_bytes;
                dst[dst_start..dst_start + row_bytes]
                    .copy_from_slice(&data[src_start..src_start + row_bytes]);
            }
        }
        self.targets.staging_buffer.unmap();
    }
}
