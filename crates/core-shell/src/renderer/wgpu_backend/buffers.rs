use chromaturm_core::{ChunkCoord, VoxelMaterialId};
use lib_ui_contract::UiAction;
use wgpu::util::DeviceExt;

use crate::renderer::mesher::{ChunkMesh, VoxelVertex};
use crate::renderer::{FrameStats, RenderFrameInput};

use super::pipelines::{
    create_composite_pipeline, create_scene_bind_group, pack_material, pack_post_uniform,
};
use super::{
    DynamicGpuBuffer, EguiRenderTarget, GPU_MATERIAL_STRIDE_U32, GpuChunkBuffer,
    SurfaceCompositeCache, VOXEL_VERTEX_STRIDE_U32, WgpuBackend,
};

impl WgpuBackend {
    /// Returns metadata describing the active physical GPU adapter and backend.
    pub fn adapter_info(&self) -> &wgpu::AdapterInfo {
        &self.adapter_info
    }

    /// Human-readable one-line summary of the active `wgpu` adapter.
    pub fn adapter_summary(&self) -> String {
        format!(
            "{} ({:?}, {:?}, driver: {})",
            self.adapter_info.name,
            self.adapter_info.backend,
            self.adapter_info.device_type,
            if self.adapter_info.driver.is_empty() {
                "unknown"
            } else {
                &self.adapter_info.driver
            }
        )
    }

    pub fn device(&self) -> &wgpu::Device {
        &self.device
    }

    pub fn queue(&self) -> &wgpu::Queue {
        &self.queue
    }

    pub fn chunk_mesh_count(&self) -> usize {
        self.gpu_chunks.len()
    }

    /// Ensures the surface [`egui::Context`] + renderer exist for `surface_format` and returns
    /// a handle to that surface context (kept separate from the offscreen screenshot context so
    /// neither renderer ever misses initial font-atlas `textures_delta` uploads).
    pub fn surface_egui_context(&mut self, surface_format: wgpu::TextureFormat) -> egui::Context {
        let needs_new = self
            .egui_surface
            .as_ref()
            .is_none_or(|(fmt, _)| *fmt != surface_format);
        if needs_new {
            let target = EguiRenderTarget::new(&self.device, surface_format);
            self.egui_surface = Some((surface_format, target));
        }
        self.egui_surface
            .as_ref()
            .expect("surface egui target initialized")
            .1
            .ctx
            .clone()
    }

    /// Drains any typed [`UiAction`]s emitted by the stateless `egui` HUD during the last frame.
    pub fn drain_ui_actions(&mut self) -> Vec<UiAction> {
        std::mem::take(&mut self.last_ui_actions)
    }

    /// Renders a frame and composites directly onto a `winit` swapchain [`wgpu::TextureView`],
    /// avoiding CPU readback overhead during interactive windowed rendering.
    pub fn render_to_surface(
        &mut self,
        frame: &RenderFrameInput<'_>,
        surface_view: &wgpu::TextureView,
        surface_format: wgpu::TextureFormat,
    ) -> FrameStats {
        self.render_to_surface_with_egui_input(frame, surface_view, surface_format, None)
    }

    /// Renders a frame onto a `winit` swapchain with explicit `egui::RawInput` (for interactive clicks).
    pub fn render_to_surface_with_egui_input(
        &mut self,
        frame: &RenderFrameInput<'_>,
        surface_view: &wgpu::TextureView,
        surface_format: wgpu::TextureFormat,
        egui_raw_input: Option<egui::RawInput>,
    ) -> FrameStats {
        self.prepare_frame_and_encode(
            frame,
            Some((surface_view, surface_format)),
            false,
            egui_raw_input,
        )
    }

    fn resolve_material_slot(&mut self, material_id: VoxelMaterialId) -> u32 {
        if let Some(&slot) = self.material_slots.get(&material_id) {
            return slot;
        }
        let slot = u32::try_from(self.gpu_materials.len()).expect("material count fits in u32");
        let def = self.palette.get(material_id);
        self.gpu_materials.push(pack_material(def));
        self.material_slots.insert(material_id, slot);
        self.materials_dirty = true;
        slot
    }

    pub(super) fn flush_material_buffer(&mut self) {
        if !self.materials_dirty {
            return;
        }
        let required = self.gpu_materials.len().max(1);
        if required > self.material_buffer_capacity {
            let new_cap = required.next_power_of_two().max(64);
            let mut words = vec![0u32; new_cap * GPU_MATERIAL_STRIDE_U32];
            for (i, mat) in self.gpu_materials.iter().enumerate() {
                let start = i * GPU_MATERIAL_STRIDE_U32;
                words[start..start + GPU_MATERIAL_STRIDE_U32].copy_from_slice(mat);
            }
            self.material_buffer =
                self.device
                    .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                        label: Some("material-palette-storage-buffer"),
                        contents: bytemuck::cast_slice(&words),
                        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                    });
            self.material_buffer_capacity = new_cap;
            self.scene_bg = create_scene_bind_group(
                &self.device,
                &self.scene_bgl,
                &self.frame_uniform_buffer,
                &self.light_buffer,
                &self.material_buffer,
            );
        } else {
            let mut words = Vec::with_capacity(self.gpu_materials.len() * GPU_MATERIAL_STRIDE_U32);
            for mat in &self.gpu_materials {
                words.extend_from_slice(mat);
            }
            self.queue
                .write_buffer(&self.material_buffer, 0, bytemuck::cast_slice(&words));
        }
        self.materials_dirty = false;
    }

    fn pack_vertices(&mut self, vertices: &[VoxelVertex]) -> Vec<u32> {
        let mut out = Vec::with_capacity(vertices.len() * VOXEL_VERTEX_STRIDE_U32);
        for v in vertices {
            let slot = self.resolve_material_slot(v.material);
            out.push(v.position.x.to_bits());
            out.push(v.position.y.to_bits());
            out.push(v.position.z.to_bits());
            out.push(v.normal.x.to_bits());
            out.push(v.normal.y.to_bits());
            out.push(v.normal.z.to_bits());
            out.push(v.uv[0].to_bits());
            out.push(v.uv[1].to_bits());
            out.push(v.ao.to_bits());
            out.push(slot);
            out.push(v.tint_packed);
        }
        out
    }

    pub(super) fn upload_chunk_mesh(&mut self, coord: ChunkCoord, mesh: &ChunkMesh) {
        if mesh.solid_voxels == 0 || mesh.indices.is_empty() {
            self.gpu_chunks.remove(&coord);
            return;
        }
        let packed_verts = self.pack_vertices(&mesh.vertices);
        let vertex_buffer = self
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("chunk-vertex-buffer"),
                contents: bytemuck::cast_slice(&packed_verts),
                usage: wgpu::BufferUsages::VERTEX,
            });
        let index_buffer = self
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("chunk-index-buffer"),
                contents: bytemuck::cast_slice(&mesh.indices),
                usage: wgpu::BufferUsages::INDEX,
            });

        self.gpu_chunks.insert(
            coord,
            GpuChunkBuffer {
                vertex_buffer,
                index_buffer,
                index_count: u32::try_from(mesh.indices.len()).expect("chunk indices fit in u32"),
                triangle_count: mesh.triangle_count(),
                solid_voxels: mesh.solid_voxels,
                visible_faces: mesh.visible_faces,
                culled_faces: mesh.culled_faces,
                emissive_lights: mesh.emissive_lights.clone(),
            },
        );
    }

    pub(super) fn upload_dynamic_mesh(&mut self, vertices: &[VoxelVertex], indices: &[u32]) -> u32 {
        if vertices.is_empty() || indices.is_empty() {
            return 0;
        }
        let packed_verts = self.pack_vertices(vertices);
        let vert_bytes = bytemuck::cast_slice::<u32, u8>(&packed_verts);
        let idx_bytes = bytemuck::cast_slice::<u32, u8>(indices);

        let needs_realloc = match &self.dynamic_gpu {
            Some(buf) => {
                buf.vertex_capacity_bytes < vert_bytes.len()
                    || buf.index_capacity_bytes < idx_bytes.len()
            }
            None => true,
        };

        if needs_realloc {
            let v_cap = vert_bytes.len().next_power_of_two().max(4096);
            let i_cap = idx_bytes.len().next_power_of_two().max(2048);
            let vertex_buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("dynamic-voxel-vertex-buffer"),
                size: v_cap as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            let index_buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("dynamic-voxel-index-buffer"),
                size: i_cap as u64,
                usage: wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            self.dynamic_gpu = Some(DynamicGpuBuffer {
                vertex_buffer,
                index_buffer,
                vertex_capacity_bytes: v_cap,
                index_capacity_bytes: i_cap,
            });
        }

        if let Some(buf) = &self.dynamic_gpu {
            self.queue.write_buffer(&buf.vertex_buffer, 0, vert_bytes);
            self.queue.write_buffer(&buf.index_buffer, 0, idx_bytes);
        }

        u32::try_from(indices.len()).expect("dynamic indices fit in u32")
    }

    pub(super) fn ensure_surface_composite(&mut self, surface_format: wgpu::TextureFormat) {
        let matches = self
            .targets
            .surface_composite
            .as_ref()
            .is_some_and(|c| c.format == surface_format);
        if matches {
            return;
        }

        let pipeline = create_composite_pipeline(
            &self.device,
            &self.composite_bgl,
            &self.post_shader,
            surface_format,
        );
        let manual_srgb = if surface_format.is_srgb() { 0.0 } else { 1.0 };
        let uniform_words = pack_post_uniform(
            1.0 / (self.targets.width as f32),
            1.0 / (self.targets.height as f32),
            0.0,
            0.0,
            manual_srgb,
        );
        let uniform_buf = self
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("surface-composite-uniform"),
                contents: bytemuck::cast_slice(&uniform_words),
                usage: wgpu::BufferUsages::UNIFORM,
            });
        let bind_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("surface-composite-bg"),
            layout: &self.composite_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&self.linear_sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&self.targets.hdr_view),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(&self.targets.bloom_a_view),
                },
            ],
        });
        self.targets.surface_composite = Some(SurfaceCompositeCache {
            format: surface_format,
            pipeline,
            bind_group,
        });
    }
}
