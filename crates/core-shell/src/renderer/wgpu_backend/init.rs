use std::collections::{BTreeMap, HashMap};

use lib_render_desc::MaterialPalette;
use wgpu::util::DeviceExt;

use crate::renderer::png::RgbaFramebuffer;

use super::pipelines::{
    create_composite_pipeline, create_offscreen_targets, create_post_pipeline,
    create_scene_bind_group, pack_material, request_headless_device,
};
use super::{
    DEPTH_FORMAT, EguiRenderTarget, FRAME_UNIFORM_U32_LEN, GPU_LIGHT_STRIDE_U32,
    GPU_MATERIAL_STRIDE_U32, HDR_FORMAT, MAX_GPU_LIGHTS, OFFSCREEN_COLOR_FORMAT,
    POSTPROCESS_SHADER_WGSL, VOXEL_SHADER_WGSL, VOXEL_VERTEX_STRIDE_BYTES, WgpuBackend,
    WgpuInitError,
};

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

        const VOXEL_ATTRS: [wgpu::VertexAttribute; 6] = [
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
            wgpu::VertexAttribute {
                format: wgpu::VertexFormat::Uint32,
                offset: 40,
                shader_location: 5,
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
            pseudo_l10n: false,
        }
    }
}
