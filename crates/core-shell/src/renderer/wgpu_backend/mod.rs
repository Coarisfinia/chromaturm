//! Real GPU `wgpu` renderer implementing [`RendererBackend`] (Step 2 v1).

use std::collections::{BTreeMap, HashMap};
use std::error::Error;
use std::fmt;
use std::time::Instant;

use chromaturm_core::{ChunkCoord, VoxelMaterialId};
use lib_render_desc::MaterialPalette;
use lib_ui_contract::UiAction;

use crate::render_consumer::ChunkSnapshotCache;
use crate::renderer::mesher::{ChunkMesh, mesh_chunk_with_cutaways};
use crate::renderer::png::RgbaFramebuffer;
use crate::renderer::{FrameStats, PointLight, RenderFrameInput, RendererBackend};

use pipelines::{create_offscreen_targets, pack_material};

const MAX_GPU_LIGHTS: usize = 64;
const VOXEL_VERTEX_STRIDE_U32: usize = 11; // pos(3) + normal(3) + uv(2) + ao(1) + mat_slot(1) + tint(1)
const VOXEL_VERTEX_STRIDE_BYTES: wgpu::BufferAddress = (VOXEL_VERTEX_STRIDE_U32 * 4) as u64;
const GPU_MATERIAL_STRIDE_U32: usize = 12; // 3 x vec4<f32> = 48 bytes
const GPU_LIGHT_STRIDE_U32: usize = 8; // 2 x vec4<f32> = 32 bytes
const FRAME_UNIFORM_U32_LEN: usize = 28; // mat4(16) + 3 x vec4(12) = 112 bytes
const POST_UNIFORM_U32_LEN: usize = 8; // vec2 + vec2 + vec4 = 32 bytes

const HDR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
const OFFSCREEN_COLOR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;

const VOXEL_SHADER_WGSL: &str = include_str!("../shaders/voxel.wgsl");
const POSTPROCESS_SHADER_WGSL: &str = include_str!("../shaders/postprocess.wgsl");

/// Error returned when initializing a `wgpu` GPU adapter or logical device fails.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WgpuInitError {
    /// No compatible GPU adapter (Vulkan/Metal/DX12/GL/software) was found on this machine.
    NoAdapterFound,
    /// Creating a logical `wgpu::Device` failed.
    RequestDeviceFailed(String),
}

impl fmt::Display for WgpuInitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoAdapterFound => {
                write!(f, "no compatible wgpu GPU adapter found on this system")
            }
            Self::RequestDeviceFailed(msg) => {
                write!(f, "failed to create wgpu logical device: {msg}")
            }
        }
    }
}

impl Error for WgpuInitError {}

struct GpuChunkBuffer {
    vertex_buffer: wgpu::Buffer,
    index_buffer: wgpu::Buffer,
    index_count: u32,
    triangle_count: usize,
    solid_voxels: usize,
    visible_faces: usize,
    culled_faces: usize,
    emissive_lights: Vec<PointLight>,
}

struct DynamicGpuBuffer {
    vertex_buffer: wgpu::Buffer,
    index_buffer: wgpu::Buffer,
    vertex_capacity_bytes: usize,
    index_capacity_bytes: usize,
}

struct SurfaceCompositeCache {
    format: wgpu::TextureFormat,
    pipeline: wgpu::RenderPipeline,
    bind_group: wgpu::BindGroup,
}

struct EguiRenderTarget {
    ctx: egui::Context,
    renderer: egui_wgpu::Renderer,
    warmed_up: bool,
}

impl EguiRenderTarget {
    fn new(device: &wgpu::Device, target_format: wgpu::TextureFormat) -> Self {
        Self {
            ctx: egui::Context::default(),
            renderer: egui_wgpu::Renderer::new(device, target_format, None, 1, false),
            warmed_up: false,
        }
    }
}

struct OffscreenTargets {
    width: u32,
    height: u32,
    _hdr_texture: wgpu::Texture,
    hdr_view: wgpu::TextureView,
    _depth_texture: wgpu::Texture,
    depth_view: wgpu::TextureView,
    _bloom_a_texture: wgpu::Texture,
    bloom_a_view: wgpu::TextureView,
    _bloom_b_texture: wgpu::Texture,
    bloom_b_view: wgpu::TextureView,
    output_texture: wgpu::Texture,
    output_view: wgpu::TextureView,
    staging_buffer: wgpu::Buffer,
    padded_bytes_per_row: u32,
    bg_downsample: wgpu::BindGroup,
    bg_blur_h: wgpu::BindGroup,
    bg_blur_v: wgpu::BindGroup,
    bg_composite_offscreen: wgpu::BindGroup,
    surface_composite: Option<SurfaceCompositeCache>,
}

/// Real GPU `wgpu` implementation of [`RendererBackend`] (Vulkan / Metal / DX12).
pub struct WgpuBackend {
    adapter_info: wgpu::AdapterInfo,
    device: wgpu::Device,
    queue: wgpu::Queue,
    width: u32,
    height: u32,
    cutaway_y: i32,
    front_cutaway_z: Option<i32>,
    palette: MaterialPalette,
    material_slots: HashMap<VoxelMaterialId, u32>,
    gpu_materials: Vec<[u32; GPU_MATERIAL_STRIDE_U32]>,
    material_buffer: wgpu::Buffer,
    material_buffer_capacity: usize,
    materials_dirty: bool,
    frame_uniform_buffer: wgpu::Buffer,
    light_buffer: wgpu::Buffer,
    scene_bgl: wgpu::BindGroupLayout,
    scene_bg: wgpu::BindGroup,
    bloom_bgl: wgpu::BindGroupLayout,
    composite_bgl: wgpu::BindGroupLayout,
    linear_sampler: wgpu::Sampler,
    backdrop_pipeline: wgpu::RenderPipeline,
    voxel_pipeline: wgpu::RenderPipeline,
    dynamic_voxel_pipeline: wgpu::RenderPipeline,
    bloom_downsample_pipeline: wgpu::RenderPipeline,
    bloom_blur_pipeline: wgpu::RenderPipeline,
    composite_offscreen_pipeline: wgpu::RenderPipeline,
    post_shader: wgpu::ShaderModule,
    targets: OffscreenTargets,
    cpu_chunks: BTreeMap<ChunkCoord, ChunkMesh>,
    gpu_chunks: BTreeMap<ChunkCoord, GpuChunkBuffer>,
    dynamic_gpu: Option<DynamicGpuBuffer>,
    framebuffer: RgbaFramebuffer,
    frame_counter: u32,
    last_remesh_us: u64,
    egui_offscreen: EguiRenderTarget,
    egui_surface: Option<(wgpu::TextureFormat, EguiRenderTarget)>,
    last_ui_actions: Vec<UiAction>,
    pseudo_l10n: bool,
}

impl fmt::Debug for WgpuBackend {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WgpuBackend")
            .field("adapter", &self.adapter_info.name)
            .field("backend", &self.adapter_info.backend)
            .field("device_type", &self.adapter_info.device_type)
            .field("viewport", &(self.width, self.height))
            .field("cutaway_y", &self.cutaway_y)
            .field("chunk_meshes", &self.gpu_chunks.len())
            .finish()
    }
}

impl RendererBackend for WgpuBackend {
    fn name(&self) -> &'static str {
        "wgpu-gpu-renderer"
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
        self.targets = create_offscreen_targets(
            &self.device,
            w,
            h,
            &self.bloom_bgl,
            &self.composite_bgl,
            &self.linear_sampler,
        );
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
        self.material_slots.clear();
        self.gpu_materials.clear();
        self.gpu_materials
            .push(pack_material(self.palette.fallback()));
        self.materials_dirty = true;

        let existing: Vec<(ChunkCoord, ChunkMesh)> = self
            .cpu_chunks
            .iter()
            .map(|(&coord, mesh)| (coord, mesh.clone()))
            .collect();
        self.gpu_chunks.clear();
        for (coord, mesh) in existing {
            self.upload_chunk_mesh(coord, &mesh);
        }
    }

    fn set_pseudo_l10n(&mut self, enabled: bool) {
        self.pseudo_l10n = enabled;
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
                self.cpu_chunks.remove(&coord);
                self.gpu_chunks.remove(&coord);
            } else {
                self.upload_chunk_mesh(coord, &mesh);
                self.cpu_chunks.insert(coord, mesh);
            }
        }
        self.last_remesh_us = u64::try_from(start.elapsed().as_micros()).unwrap_or(u64::MAX);
    }

    fn render_frame(&mut self, frame: &RenderFrameInput<'_>) -> FrameStats {
        self.prepare_frame_and_encode(frame, None, true, None)
    }

    fn framebuffer(&self) -> Option<&RgbaFramebuffer> {
        Some(&self.framebuffer)
    }
}

mod buffers;
mod frame;
mod init;
mod pipelines;

#[cfg(test)]
mod tests;
