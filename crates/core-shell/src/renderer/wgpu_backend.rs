//! Real GPU `wgpu` renderer implementing [`RendererBackend`] (Step 2 v1).
//!
//! Renders culled voxel chunks and dynamic voxel assemblies on Vulkan / Metal / DX12 via:
//! - Offscreen HDR target (`Rgba16Float`) + `Depth32Float` depth buffer
//! - Procedural cyberpunk skyline backdrop + 4-corner vertex AO + procedural surface materials
//! - Up to 64 dynamic neon point lights in a GPU storage buffer
//! - Quarter-resolution separable 9-tap Gaussian bloom + Narkowicz ACES filmic tone mapping
//! - Synchronous staging-buffer readback to [`RgbaFramebuffer`] for headless PNG export, plus
//!   direct swapchain presentation via [`WgpuBackend::render_to_surface`] for `winit` windows.
//!
//! Zero `unsafe` code (`unsafe_code = "forbid"`) and zero `slice-*` crate dependencies.

use std::collections::{BTreeMap, HashMap};
use std::error::Error;
use std::fmt;
use std::sync::mpsc;
use std::time::Instant;

use chromaturm_core::{ChunkCoord, VoxelMaterialId};
use lib_render_desc::{MaterialDef, MaterialPalette, SurfacePattern};
use lib_ui_contract::UiAction;
use wgpu::util::DeviceExt;

use crate::egui_hud;
use crate::render_consumer::ChunkSnapshotCache;

use super::mesher::{ChunkMesh, VoxelVertex, mesh_chunk_with_cutaways};
use super::png::RgbaFramebuffer;
use super::{FrameStats, PointLight, RenderFrameInput, RendererBackend};

const MAX_GPU_LIGHTS: usize = 64;
const VOXEL_VERTEX_STRIDE_U32: usize = 10; // pos(3) + normal(3) + uv(2) + ao(1) + mat_slot(1)
const VOXEL_VERTEX_STRIDE_BYTES: wgpu::BufferAddress = (VOXEL_VERTEX_STRIDE_U32 * 4) as u64;
const GPU_MATERIAL_STRIDE_U32: usize = 12; // 3 x vec4<f32> = 48 bytes
const GPU_LIGHT_STRIDE_U32: usize = 8; // 2 x vec4<f32> = 32 bytes
const FRAME_UNIFORM_U32_LEN: usize = 28; // mat4(16) + 3 x vec4(12) = 112 bytes
const POST_UNIFORM_U32_LEN: usize = 8; // vec2 + vec2 + vec4 = 32 bytes

const HDR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
const OFFSCREEN_COLOR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;

const VOXEL_SHADER_WGSL: &str = include_str!("shaders/voxel.wgsl");
const POSTPROCESS_SHADER_WGSL: &str = include_str!("shaders/postprocess.wgsl");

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

impl WgpuBackend {
    /// Initializes a headless `wgpu` GPU backend using the best available system adapter.
    pub fn new(width: u32, height: u32) -> Result<Self, WgpuInitError> {
        Self::with_palette(width, height, MaterialPalette::new())
    }

    /// Initializes a headless `wgpu` GPU backend with an explicit [`MaterialPalette`].
    pub fn with_palette(
        width: u32,
        height: u32,
        palette: MaterialPalette,
    ) -> Result<Self, WgpuInitError> {
        let (device, queue, adapter_info) = request_headless_device()?;
        Ok(Self::from_device(
            device,
            queue,
            adapter_info,
            width,
            height,
            palette,
        ))
    }

    /// Constructs a [`WgpuBackend`] around an already-created `wgpu` device & queue
    /// (shared by the `winit` windowed runner so headless and windowed paths run the
    /// exact same GPU pipelines and shaders).
    pub fn from_device(
        device: wgpu::Device,
        queue: wgpu::Queue,
        adapter_info: wgpu::AdapterInfo,
        width: u32,
        height: u32,
        palette: MaterialPalette,
    ) -> Self {
        let w = width.max(1);
        let h = height.max(1);

        let voxel_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("chromaturm-voxel-wgsl"),
            source: wgpu::ShaderSource::Wgsl(VOXEL_SHADER_WGSL.into()),
        });
        let post_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("chromaturm-postprocess-wgsl"),
            source: wgpu::ShaderSource::Wgsl(POSTPROCESS_SHADER_WGSL.into()),
        });

        let scene_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("scene-bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });

        let bloom_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("bloom-bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });

        let composite_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("composite-bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });

        let linear_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("postprocess-linear-sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::FilterMode::Nearest,
            ..Default::default()
        });

        let scene_pipeline_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("scene-pipeline-layout"),
                bind_group_layouts: &[&scene_bgl],
                push_constant_ranges: &[],
            });

        let backdrop_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("backdrop-pipeline"),
            layout: Some(&scene_pipeline_layout),
            vertex: wgpu::VertexState {
                module: &voxel_shader,
                entry_point: Some("vs_backdrop"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &voxel_shader,
                entry_point: Some("fs_backdrop"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: HDR_FORMAT,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                strip_index_format: None,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: None,
                polygon_mode: wgpu::PolygonMode::Fill,
                unclipped_depth: false,
                conservative: false,
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: false,
                depth_compare: wgpu::CompareFunction::Always,
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        });

        const VOXEL_ATTRS: [wgpu::VertexAttribute; 5] = [
            wgpu::VertexAttribute {
                format: wgpu::VertexFormat::Float32x3,
                offset: 0,
                shader_location: 0,
            },
            wgpu::VertexAttribute {
                format: wgpu::VertexFormat::Float32x3,
                offset: 12,
                shader_location: 1,
            },
            wgpu::VertexAttribute {
                format: wgpu::VertexFormat::Float32x2,
                offset: 24,
                shader_location: 2,
            },
            wgpu::VertexAttribute {
                format: wgpu::VertexFormat::Float32,
                offset: 32,
                shader_location: 3,
            },
            wgpu::VertexAttribute {
                format: wgpu::VertexFormat::Uint32,
                offset: 36,
                shader_location: 4,
            },
        ];

        let create_voxel_pipeline = |label: &str, fs_entry: &str| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&scene_pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &voxel_shader,
                    entry_point: Some("vs_voxel"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    buffers: &[wgpu::VertexBufferLayout {
                        array_stride: VOXEL_VERTEX_STRIDE_BYTES,
                        step_mode: wgpu::VertexStepMode::Vertex,
                        attributes: &VOXEL_ATTRS,
                    }],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &voxel_shader,
                    entry_point: Some(fs_entry),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: HDR_FORMAT,
                        blend: None,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleList,
                    strip_index_format: None,
                    front_face: wgpu::FrontFace::Ccw,
                    cull_mode: Some(wgpu::Face::Back),
                    polygon_mode: wgpu::PolygonMode::Fill,
                    unclipped_depth: false,
                    conservative: false,
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: DEPTH_FORMAT,
                    depth_write_enabled: true,
                    depth_compare: wgpu::CompareFunction::Less,
                    stencil: wgpu::StencilState::default(),
                    bias: wgpu::DepthBiasState::default(),
                }),
                multisample: wgpu::MultisampleState::default(),
                multiview: None,
                cache: None,
            })
        };

        let voxel_pipeline = create_voxel_pipeline("voxel-pipeline", "fs_voxel");
        let dynamic_voxel_pipeline =
            create_voxel_pipeline("dynamic-voxel-pipeline", "fs_voxel_dynamic");

        let bloom_pipeline_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("bloom-pipeline-layout"),
                bind_group_layouts: &[&bloom_bgl],
                push_constant_ranges: &[],
            });

        let bloom_downsample_pipeline = create_post_pipeline(
            &device,
            "bloom-downsample-pipeline",
            &bloom_pipeline_layout,
            &post_shader,
            "fs_bloom_downsample",
            HDR_FORMAT,
        );
        let bloom_blur_pipeline = create_post_pipeline(
            &device,
            "bloom-blur-pipeline",
            &bloom_pipeline_layout,
            &post_shader,
            "fs_bloom_blur",
            HDR_FORMAT,
        );
        let composite_offscreen_pipeline = create_composite_pipeline(
            &device,
            &composite_bgl,
            &post_shader,
            OFFSCREEN_COLOR_FORMAT,
        );

        let frame_uniform_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("frame-uniform-buffer"),
            size: (FRAME_UNIFORM_U32_LEN * 4) as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let light_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("point-lights-storage-buffer"),
            size: (MAX_GPU_LIGHTS * GPU_LIGHT_STRIDE_U32 * 4) as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        // Slot 0 is always the palette fallback material.
        let gpu_materials = vec![pack_material(palette.fallback())];
        let material_buffer_capacity = 64usize;
        let mut initial_mat_words = vec![0u32; material_buffer_capacity * GPU_MATERIAL_STRIDE_U32];
        initial_mat_words[..GPU_MATERIAL_STRIDE_U32].copy_from_slice(&gpu_materials[0]);
        let material_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("material-palette-storage-buffer"),
            contents: bytemuck::cast_slice(&initial_mat_words),
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        });

        let scene_bg = create_scene_bind_group(
            &device,
            &scene_bgl,
            &frame_uniform_buffer,
            &light_buffer,
            &material_buffer,
        );

        let targets =
            create_offscreen_targets(&device, w, h, &bloom_bgl, &composite_bgl, &linear_sampler);
        let egui_offscreen = EguiRenderTarget::new(&device, OFFSCREEN_COLOR_FORMAT);

        Self {
            adapter_info,
            device,
            queue,
            width: w,
            height: h,
            cutaway_y: i32::MAX,
            front_cutaway_z: None,
            palette,
            material_slots: HashMap::new(),
            gpu_materials,
            material_buffer,
            material_buffer_capacity,
            materials_dirty: false,
            frame_uniform_buffer,
            light_buffer,
            scene_bgl,
            scene_bg,
            bloom_bgl,
            composite_bgl,
            linear_sampler,
            backdrop_pipeline,
            voxel_pipeline,
            dynamic_voxel_pipeline,
            bloom_downsample_pipeline,
            bloom_blur_pipeline,
            composite_offscreen_pipeline,
            post_shader,
            targets,
            cpu_chunks: BTreeMap::new(),
            gpu_chunks: BTreeMap::new(),
            dynamic_gpu: None,
            framebuffer: RgbaFramebuffer::new(w, h),
            frame_counter: 0,
            last_remesh_us: 0,
            egui_offscreen,
            egui_surface: None,
            last_ui_actions: Vec::new(),
        }
    }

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

    fn flush_material_buffer(&mut self) {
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
        }
        out
    }

    fn upload_chunk_mesh(&mut self, coord: ChunkCoord, mesh: &ChunkMesh) {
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

    fn upload_dynamic_mesh(&mut self, vertices: &[VoxelVertex], indices: &[u32]) -> u32 {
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

    fn ensure_surface_composite(&mut self, surface_format: wgpu::TextureFormat) {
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

    fn prepare_frame_and_encode(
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
            if !egui_target.warmed_up {
                let warmup_output = egui_target.ctx.run(raw_input.clone(), |ctx| {
                    let _ = egui_hud::draw_ui_tree(ctx, ui_tree);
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
                frame_actions = egui_hud::draw_ui_tree(ctx, ui_tree);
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

fn request_headless_device() -> Result<(wgpu::Device, wgpu::Queue, wgpu::AdapterInfo), WgpuInitError>
{
    let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor {
        backends: wgpu::Backends::PRIMARY,
        ..Default::default()
    });

    let adapter = pollster::block_on(async {
        if let Some(a) = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                compatible_surface: None,
                force_fallback_adapter: false,
            })
            .await
        {
            return Some(a);
        }
        // Fallback: try all available backends (e.g. GL / software Vulkan ICD).
        let fallback_instance = wgpu::Instance::new(&wgpu::InstanceDescriptor {
            backends: wgpu::Backends::all(),
            ..Default::default()
        });
        if let Some(a) = fallback_instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::LowPower,
                compatible_surface: None,
                force_fallback_adapter: false,
            })
            .await
        {
            return Some(a);
        }
        fallback_instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::LowPower,
                compatible_surface: None,
                force_fallback_adapter: true,
            })
            .await
    })
    .ok_or(WgpuInitError::NoAdapterFound)?;

    let adapter_info = adapter.get_info();
    let (device, queue) = pollster::block_on(adapter.request_device(
        &wgpu::DeviceDescriptor {
            label: Some("chromaturm-wgpu-device"),
            required_features: wgpu::Features::empty(),
            required_limits: wgpu::Limits::downlevel_defaults().using_resolution(adapter.limits()),
            memory_hints: wgpu::MemoryHints::Performance,
        },
        None,
    ))
    .map_err(|e| WgpuInitError::RequestDeviceFailed(e.to_string()))?;

    Ok((device, queue, adapter_info))
}

fn pack_material(def: MaterialDef) -> [u32; GPU_MATERIAL_STRIDE_U32] {
    let pattern_id = match def.pattern {
        SurfacePattern::Plain => 0.0_f32,
        SurfacePattern::WetConcrete => 1.0_f32,
        SurfacePattern::CatwalkGrate => 2.0_f32,
        SurfacePattern::BrushedSteel => 3.0_f32,
        SurfacePattern::NeonTube => 4.0_f32,
        SurfacePattern::SparkCore => 5.0_f32,
        SurfacePattern::AcidLiquid => 6.0_f32,
        SurfacePattern::AcidRainStreak => 7.0_f32,
    };
    [
        def.albedo[0].to_bits(),
        def.albedo[1].to_bits(),
        def.albedo[2].to_bits(),
        def.roughness.to_bits(),
        def.emissive_rgb[0].to_bits(),
        def.emissive_rgb[1].to_bits(),
        def.emissive_rgb[2].to_bits(),
        def.emissive_strength.to_bits(),
        def.specular.to_bits(),
        def.shininess.to_bits(),
        def.neon_white_mix.to_bits(),
        pattern_id.to_bits(),
    ]
}

fn pack_post_uniform(
    texel_x: f32,
    texel_y: f32,
    dir_x: f32,
    dir_y: f32,
    manual_srgb: f32,
) -> [u32; POST_UNIFORM_U32_LEN] {
    [
        texel_x.to_bits(),
        texel_y.to_bits(),
        dir_x.to_bits(),
        dir_y.to_bits(),
        0.92_f32.to_bits(), // bloom threshold
        0.88_f32.to_bits(), // bloom strength
        1.12_f32.to_bits(), // exposure
        manual_srgb.to_bits(),
    ]
}

fn create_scene_bind_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    frame_uniform: &wgpu::Buffer,
    lights: &wgpu::Buffer,
    materials: &wgpu::Buffer,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("scene-bg"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: frame_uniform.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: lights.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: materials.as_entire_binding(),
            },
        ],
    })
}

fn create_post_pipeline(
    device: &wgpu::Device,
    label: &str,
    layout: &wgpu::PipelineLayout,
    shader: &wgpu::ShaderModule,
    fs_entry: &str,
    format: wgpu::TextureFormat,
) -> wgpu::RenderPipeline {
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(label),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some("vs_fullscreen"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            buffers: &[],
        },
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some(fs_entry),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            strip_index_format: None,
            front_face: wgpu::FrontFace::Ccw,
            cull_mode: None,
            polygon_mode: wgpu::PolygonMode::Fill,
            unclipped_depth: false,
            conservative: false,
        },
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        multiview: None,
        cache: None,
    })
}

fn create_composite_pipeline(
    device: &wgpu::Device,
    composite_bgl: &wgpu::BindGroupLayout,
    shader: &wgpu::ShaderModule,
    format: wgpu::TextureFormat,
) -> wgpu::RenderPipeline {
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("composite-pipeline-layout"),
        bind_group_layouts: &[composite_bgl],
        push_constant_ranges: &[],
    });
    create_post_pipeline(
        device,
        "composite-pipeline",
        &layout,
        shader,
        "fs_composite",
        format,
    )
}

fn create_offscreen_targets(
    device: &wgpu::Device,
    width: u32,
    height: u32,
    bloom_bgl: &wgpu::BindGroupLayout,
    composite_bgl: &wgpu::BindGroupLayout,
    linear_sampler: &wgpu::Sampler,
) -> OffscreenTargets {
    let bloom_width = (width / 4).max(1);
    let bloom_height = (height / 4).max(1);

    let make_color_tex = |label: &str, w: u32, h: u32, format: wgpu::TextureFormat, usage| {
        let tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage,
            view_formats: &[],
        });
        let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
        (tex, view)
    };

    let (hdr_texture, hdr_view) = make_color_tex(
        "hdr-color-target",
        width,
        height,
        HDR_FORMAT,
        wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
    );
    let (depth_texture, depth_view) = make_color_tex(
        "depth-target",
        width,
        height,
        DEPTH_FORMAT,
        wgpu::TextureUsages::RENDER_ATTACHMENT,
    );
    let (bloom_a_texture, bloom_a_view) = make_color_tex(
        "bloom-a-target",
        bloom_width,
        bloom_height,
        HDR_FORMAT,
        wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
    );
    let (bloom_b_texture, bloom_b_view) = make_color_tex(
        "bloom-b-target",
        bloom_width,
        bloom_height,
        HDR_FORMAT,
        wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
    );
    let (output_texture, output_view) = make_color_tex(
        "offscreen-output-target",
        width,
        height,
        OFFSCREEN_COLOR_FORMAT,
        wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
    );

    let unpadded_bytes_per_row = width * 4;
    let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
    let padded_bytes_per_row = unpadded_bytes_per_row.div_ceil(align) * align;
    let staging_buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("offscreen-readback-staging"),
        size: u64::from(padded_bytes_per_row) * u64::from(height),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });

    let make_bloom_bg =
        |label: &str, uniform_words: &[u32; POST_UNIFORM_U32_LEN], src: &wgpu::TextureView| {
            let buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some(label),
                contents: bytemuck::cast_slice(uniform_words),
                usage: wgpu::BufferUsages::UNIFORM,
            });
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some(label),
                layout: bloom_bgl,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: buf.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Sampler(linear_sampler),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::TextureView(src),
                    },
                ],
            })
        };

    let downsample_u = pack_post_uniform(1.0 / width as f32, 1.0 / height as f32, 0.0, 0.0, 0.0);
    let blur_h_u = pack_post_uniform(
        1.0 / bloom_width as f32,
        1.0 / bloom_height as f32,
        1.0,
        0.0,
        0.0,
    );
    let blur_v_u = pack_post_uniform(
        1.0 / bloom_width as f32,
        1.0 / bloom_height as f32,
        0.0,
        1.0,
        0.0,
    );
    // `OFFSCREEN_COLOR_FORMAT` is `Rgba8UnormSrgb`, so hardware applies sRGB OETF automatically.
    let composite_u = pack_post_uniform(1.0 / width as f32, 1.0 / height as f32, 0.0, 0.0, 0.0);

    let bg_downsample = make_bloom_bg("bg-bloom-downsample", &downsample_u, &hdr_view);
    let bg_blur_h = make_bloom_bg("bg-bloom-blur-h", &blur_h_u, &bloom_a_view);
    let bg_blur_v = make_bloom_bg("bg-bloom-blur-v", &blur_v_u, &bloom_b_view);

    let comp_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("offscreen-composite-uniform"),
        contents: bytemuck::cast_slice(&composite_u),
        usage: wgpu::BufferUsages::UNIFORM,
    });
    let bg_composite_offscreen = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("bg-composite-offscreen"),
        layout: composite_bgl,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: comp_buf.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Sampler(linear_sampler),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::TextureView(&hdr_view),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: wgpu::BindingResource::TextureView(&bloom_a_view),
            },
        ],
    });

    OffscreenTargets {
        width,
        height,
        _hdr_texture: hdr_texture,
        hdr_view,
        _depth_texture: depth_texture,
        depth_view,
        _bloom_a_texture: bloom_a_texture,
        bloom_a_view,
        _bloom_b_texture: bloom_b_texture,
        bloom_b_view,
        output_texture,
        output_view,
        staging_buffer,
        padded_bytes_per_row,
        bg_downsample,
        bg_blur_h,
        bg_blur_v,
        bg_composite_offscreen,
        surface_composite: None,
    }
}

fn encode_fullscreen_pass(
    encoder: &mut wgpu::CommandEncoder,
    label: &str,
    target_view: &wgpu::TextureView,
    pipeline: &wgpu::RenderPipeline,
    bind_group: &wgpu::BindGroup,
) {
    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some(label),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: target_view,
            resolve_target: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                store: wgpu::StoreOp::Store,
            },
        })],
        depth_stencil_attachment: None,
        timestamp_writes: None,
        occlusion_query_set: None,
    });
    pass.set_pipeline(pipeline);
    pass.set_bind_group(0, bind_group, &[]);
    pass.draw(0..3, 0..1);
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use chromaturm_core::VoxelChunk;

    use super::super::Camera;
    use super::super::math::Vec3f;
    use super::*;

    #[test]
    fn gpu_vertex_and_material_packing_matches_wgsl_layouts() {
        assert_eq!(VOXEL_VERTEX_STRIDE_BYTES, 40);
        assert_eq!(GPU_MATERIAL_STRIDE_U32 * 4, 48);
        assert_eq!(GPU_LIGHT_STRIDE_U32 * 4, 32);
        assert_eq!(FRAME_UNIFORM_U32_LEN * 4, 112);
        assert_eq!(POST_UNIFORM_U32_LEN * 4, 32);

        let def = MaterialDef {
            albedo: [0.1, 0.2, 0.3],
            emissive_rgb: [0.4, 0.5, 0.6],
            emissive_strength: 2.5,
            roughness: 0.4,
            specular: 0.8,
            shininess: 64.0,
            pattern: SurfacePattern::CatwalkGrate,
            neon_white_mix: 0.25,
        };
        let packed = pack_material(def);
        assert_eq!(f32::from_bits(packed[0]), 0.1);
        assert_eq!(f32::from_bits(packed[7]), 2.5);
        assert_eq!(f32::from_bits(packed[11]), 2.0);
    }

    #[test]
    fn headless_wgpu_renders_voxel_scene_cutaway_and_resize_when_adapter_available() {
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

        let mut backend = match WgpuBackend::with_palette(160, 90, palette.clone()) {
            Ok(b) => b,
            Err(WgpuInitError::NoAdapterFound) => return,
            Err(err) => panic!("unexpected wgpu device init error: {err}"),
        };

        let mut chunk = VoxelChunk::new();
        chunk.set(0, 0, 0, 1);
        chunk.set(1, 0, 0, 2);
        chunk.set(0, 1, 0, 2);

        let coord = ChunkCoord::new(0, 0, 0);
        let mut cache = ChunkSnapshotCache::new();
        cache.insert(coord, Arc::new(chunk));

        backend.set_cutaway_y(16);
        backend.sync_dirty_chunks(&cache, &[coord]);
        assert_eq!(backend.chunk_mesh_count(), 1);
        assert!(!backend.adapter_summary().is_empty());

        let camera = Camera {
            position: Vec3f::new(4.5, 3.8, 4.5),
            target: Vec3f::new(0.8, 0.6, 0.5),
            up: Vec3f::Y,
            fov_y_degrees: 45.0,
            near: 0.2,
            far: 100.0,
        };
        let stats = backend.render_frame(&RenderFrameInput {
            camera: &camera,
            lights: &[],
            cutaway_y: 16,
            front_cutaway_z: None,
            dynamic_mesh: None,
            weather: None,
            ui_tree: None,
        });
        assert_eq!(stats.width, 160);
        assert_eq!(stats.height, 90);
        assert_eq!(stats.active_chunks, 1);
        assert_eq!(stats.solid_voxels, 3);
        assert!(stats.triangles_submitted > 0);
        assert!(stats.active_lights > 0);

        let full_png = backend.framebuffer().unwrap().encode_png();
        assert_eq!(&full_png[0..8], &[137, 80, 78, 71, 13, 10, 26, 10]);
        assert!(
            backend
                .framebuffer()
                .unwrap()
                .pixels()
                .as_chunks::<4>()
                .0
                .iter()
                .any(|px| px[0] > 20 || px[1] > 20 || px[2] > 20),
            "GPU framebuffer must contain lit non-black pixels"
        );

        // Verify cutaway and palette update + resize work cleanly.
        backend.set_cutaway_y(0);
        backend.sync_dirty_chunks(&cache, &[coord]);
        backend.set_material_palette(palette);
        let cut_stats = backend.render_frame(&RenderFrameInput {
            camera: &camera,
            lights: &[],
            cutaway_y: 0,
            front_cutaway_z: None,
            dynamic_mesh: None,
            weather: None,
            ui_tree: None,
        });
        assert_eq!(cut_stats.solid_voxels, 2);
        let cut_png = backend.framebuffer().unwrap().encode_png();
        assert_ne!(full_png, cut_png);

        backend.resize(128, 72);
        assert_eq!(backend.viewport(), (128, 72));
        let resized_stats = backend.render_frame(&RenderFrameInput {
            camera: &camera,
            lights: &[],
            cutaway_y: 0,
            front_cutaway_z: None,
            dynamic_mesh: None,
            weather: None,
            ui_tree: None,
        });
        assert_eq!(resized_stats.width, 128);
        assert_eq!(resized_stats.height, 72);
    }

    #[test]
    fn dynamic_voxel_mesh_is_not_clipped_above_chunk_cutaway_plane() {
        use super::super::entities::{DynamicVoxelMesh, push_voxel_box};

        let mut palette = MaterialPalette::new();
        palette.register(
            9,
            MaterialDef {
                albedo: [1.0, 0.08, 0.06],
                emissive_rgb: [1.0, 0.08, 0.06],
                emissive_strength: 3.5,
                roughness: 0.2,
                specular: 0.5,
                shininess: 32.0,
                pattern: SurfacePattern::SparkCore,
                neon_white_mix: 0.0,
            },
        );

        let mut backend = match WgpuBackend::with_palette(128, 96, palette) {
            Ok(b) => b,
            Err(WgpuInitError::NoAdapterFound) => return,
            Err(err) => panic!("unexpected wgpu device init error: {err}"),
        };

        // Camera aimed straight at y = 3.5 — strictly above `cutaway_y = 1` (limit 2.0001).
        let camera = Camera {
            position: Vec3f::new(0.0, 3.5, 4.0),
            target: Vec3f::new(0.0, 3.5, 0.0),
            up: Vec3f::Y,
            fov_y_degrees: 45.0,
            near: 0.2,
            far: 50.0,
        };

        // Baseline frame without dynamic mesh (just dark cyberpunk backdrop).
        backend.render_frame(&RenderFrameInput {
            camera: &camera,
            lights: &[],
            cutaway_y: 1,
            front_cutaway_z: None,
            dynamic_mesh: None,
            weather: None,
            ui_tree: None,
        });
        let center_without = backend.framebuffer().unwrap().get_pixel(64, 48);

        // Dynamic entity box at y = 3.0..4.0 (e.g., pawn alert pip / tall kiosk top above cutaway_y=1).
        let mut dynamic = DynamicVoxelMesh {
            entity_count: 1,
            ..DynamicVoxelMesh::default()
        };
        push_voxel_box(
            &mut dynamic,
            Vec3f::new(-0.5, 3.0, -0.5),
            Vec3f::new(0.5, 4.0, 0.5),
            9,
        );

        backend.render_frame(&RenderFrameInput {
            camera: &camera,
            lights: &[],
            cutaway_y: 1,
            front_cutaway_z: None,
            dynamic_mesh: Some(&dynamic),
            weather: None,
            ui_tree: None,
        });
        let center_with = backend.framebuffer().unwrap().get_pixel(64, 48);

        assert!(
            center_with[0] > 180 && center_with[0] > center_without[0].saturating_add(100),
            "dynamic mesh above cutaway_y=1 must not be clipped by chunk cutaway discard (without={center_without:?}, with={center_with:?})"
        );
    }

    #[test]
    fn offscreen_egui_hud_retains_font_atlas_after_surface_render() {
        use lib_ui_contract::{UiDock, UiNode, UiPanel, UiTone, UiTree};

        let mut backend = match WgpuBackend::new(640, 360) {
            Ok(b) => b,
            Err(WgpuInitError::NoAdapterFound) => return,
            Err(err) => panic!("unexpected wgpu device init error: {err}"),
        };

        let camera = Camera {
            position: Vec3f::new(0.0, 2.0, 6.0),
            target: Vec3f::new(0.0, 2.0, 0.0),
            up: Vec3f::Y,
            fov_y_degrees: 45.0,
            near: 0.2,
            far: 50.0,
        };

        let tree = UiTree {
            top_bar_title: "CHROMATURM // REGRESSION TEST".into(),
            selected_pawn: None,
            panels: vec![UiPanel {
                panel_id: "test-panel".into(),
                owner_slice: "slice-test".into(),
                title: "PAWN STATS".into(),
                dock: UiDock::Right,
                order: 1,
                nodes: vec![UiNode::StatRow {
                    stat_id: 1,
                    label: "Tempo".into(),
                    value: 25.0,
                    min: 0.0,
                    base_max: 30.0,
                    effective_max: 30.0,
                    help_topic_id: Some("stat:tempo".into()),
                    accent_tag: UiTone::Amber,
                }],
            }],
            active_popover: None,
        };

        // 1. Render to a simulated surface texture first (matching `--windowed --screenshot`).
        let surface_format = wgpu::TextureFormat::Bgra8UnormSrgb;
        let mock_surface = backend.device().create_texture(&wgpu::TextureDescriptor {
            label: Some("mock-surface"),
            size: wgpu::Extent3d {
                width: 640,
                height: 360,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: surface_format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let mock_view = mock_surface.create_view(&wgpu::TextureViewDescriptor::default());
        let _ = backend.surface_egui_context(surface_format);
        backend.render_to_surface(
            &RenderFrameInput {
                camera: &camera,
                lights: &[],
                cutaway_y: 16,
                front_cutaway_z: None,
                dynamic_mesh: None,
                weather: None,
                ui_tree: Some(&tree),
            },
            &mock_view,
            surface_format,
        );

        // 2. Capture offscreen frame WITHOUT UiTree vs WITH UiTree after surface render.
        backend.render_frame(&RenderFrameInput {
            camera: &camera,
            lights: &[],
            cutaway_y: 16,
            front_cutaway_z: None,
            dynamic_mesh: None,
            weather: None,
            ui_tree: None,
        });
        let without_hud = backend.framebuffer().unwrap().pixels().to_vec();

        backend.render_frame(&RenderFrameInput {
            camera: &camera,
            lights: &[],
            cutaway_y: 16,
            front_cutaway_z: None,
            dynamic_mesh: None,
            weather: None,
            ui_tree: Some(&tree),
        });
        let with_hud = backend.framebuffer().unwrap().pixels().to_vec();

        let changed_pixels = without_hud
            .as_chunks::<4>()
            .0
            .iter()
            .zip(with_hud.as_chunks::<4>().0.iter())
            .filter(|(a, b)| a != b)
            .count();
        assert!(
            changed_pixels > 5_000,
            "offscreen egui HUD must render visibly even after prior surface render (changed_pixels={changed_pixels})"
        );
    }
}
