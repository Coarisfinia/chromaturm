use lib_render_desc::{MaterialDef, SurfacePattern};
use wgpu::util::DeviceExt;

use super::{
    DEPTH_FORMAT, GPU_MATERIAL_STRIDE_U32, HDR_FORMAT, OFFSCREEN_COLOR_FORMAT, OffscreenTargets,
    POST_UNIFORM_U32_LEN, WgpuInitError,
};

pub(super) fn request_headless_device()
-> Result<(wgpu::Device, wgpu::Queue, wgpu::AdapterInfo), WgpuInitError> {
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

pub(super) fn pack_material(def: MaterialDef) -> [u32; GPU_MATERIAL_STRIDE_U32] {
    let pattern_id = match def.pattern {
        SurfacePattern::Plain => 0.0_f32,
        SurfacePattern::WetConcrete => 1.0_f32,
        SurfacePattern::CatwalkGrate => 2.0_f32,
        SurfacePattern::BrushedSteel => 3.0_f32,
        SurfacePattern::NeonTube => 4.0_f32,
        SurfacePattern::SparkCore => 5.0_f32,
        SurfacePattern::AcidLiquid => 6.0_f32,
        SurfacePattern::AcidRainStreak => 7.0_f32,
        SurfacePattern::AcrylicGlass => 8.0_f32,
        SurfacePattern::FogShroud => 9.0_f32,
        SurfacePattern::DepthFadedGhost => 10.0_f32,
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

pub(super) fn pack_post_uniform(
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

pub(super) fn create_scene_bind_group(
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

pub(super) fn create_post_pipeline(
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

pub(super) fn create_composite_pipeline(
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

pub(super) fn create_offscreen_targets(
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

pub(super) fn encode_fullscreen_pass(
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
