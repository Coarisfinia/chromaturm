// Chromaturm Step 2 v1 HDR Post-Processing WGSL Shader
//
// Implements:
// 1. Bright-pass threshold + 4x4 quarter-resolution box downsample (`fs_bloom_downsample`).
// 2. Separable 9-tap Gaussian blur (`fs_bloom_blur`).
// 3. Bilinear bloom composite + subtle vignette + Narkowicz ACES filmic tone mapping
//    with optional manual sRGB encoding when targeting non-sRGB swapchains (`fs_composite`).

struct PostUniforms {
    texel_size: vec2<f32>, // 1.0 / source_width, 1.0 / source_height
    direction: vec2<f32>,  // (1,0) horizontal blur, (0,1) vertical blur
    params: vec4<f32>,     // x = threshold, y = bloom_strength, z = exposure, w = manual_srgb (0 or 1)
}

@group(0) @binding(0)
var<uniform> post: PostUniforms;

@group(0) @binding(1)
var linear_sampler: sampler;

@group(0) @binding(2)
var src_texture: texture_2d<f32>;

@group(0) @binding(3)
var bloom_texture: texture_2d<f32>;

struct FullscreenOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
}

@vertex
fn vs_fullscreen(@builtin(vertex_index) vid: u32) -> FullscreenOut {
    var positions = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(3.0, -1.0),
        vec2<f32>(-1.0, 3.0),
    );
    let p = positions[vid];
    var out: FullscreenOut;
    out.clip_pos = vec4<f32>(p, 0.0, 1.0);
    out.uv = vec2<f32>(p.x * 0.5 + 0.5, 0.5 - p.y * 0.5);
    return out;
}

@fragment
fn fs_bloom_downsample(in: FullscreenOut) -> @location(0) vec4<f32> {
    let ts = post.texel_size;
    let threshold = post.params.x;

    // 4 bilinear taps placed at (+/-1, +/-1) source texels cleanly cover a full 4x4 footprint.
    let s0 = textureSample(src_texture, linear_sampler, in.uv + vec2<f32>(-ts.x, -ts.y)).rgb;
    let s1 = textureSample(src_texture, linear_sampler, in.uv + vec2<f32>( ts.x, -ts.y)).rgb;
    let s2 = textureSample(src_texture, linear_sampler, in.uv + vec2<f32>(-ts.x,  ts.y)).rgb;
    let s3 = textureSample(src_texture, linear_sampler, in.uv + vec2<f32>( ts.x,  ts.y)).rgb;

    let e0 = max(s0 - vec3<f32>(threshold), vec3<f32>(0.0));
    let e1 = max(s1 - vec3<f32>(threshold), vec3<f32>(0.0));
    let e2 = max(s2 - vec3<f32>(threshold), vec3<f32>(0.0));
    let e3 = max(s3 - vec3<f32>(threshold), vec3<f32>(0.0));

    let avg = (e0 + e1 + e2 + e3) * 0.25;
    return vec4<f32>(avg, 1.0);
}

@fragment
fn fs_bloom_blur(in: FullscreenOut) -> @location(0) vec4<f32> {
    let step = post.texel_size * post.direction;

    var acc = textureSample(src_texture, linear_sampler, in.uv).rgb * 0.227027;
    acc = acc + (
        textureSample(src_texture, linear_sampler, in.uv - step * 1.0).rgb
        + textureSample(src_texture, linear_sampler, in.uv + step * 1.0).rgb
    ) * 0.194595;
    acc = acc + (
        textureSample(src_texture, linear_sampler, in.uv - step * 2.0).rgb
        + textureSample(src_texture, linear_sampler, in.uv + step * 2.0).rgb
    ) * 0.121622;
    acc = acc + (
        textureSample(src_texture, linear_sampler, in.uv - step * 3.0).rgb
        + textureSample(src_texture, linear_sampler, in.uv + step * 3.0).rgb
    ) * 0.054054;
    acc = acc + (
        textureSample(src_texture, linear_sampler, in.uv - step * 4.0).rgb
        + textureSample(src_texture, linear_sampler, in.uv + step * 4.0).rgb
    ) * 0.016216;

    return vec4<f32>(acc, 1.0);
}

fn aces_tonemap(hdr: vec3<f32>) -> vec3<f32> {
    let x = max(hdr, vec3<f32>(0.0));
    let num = x * (2.51 * x + 0.03);
    let den = x * (2.43 * x + 0.59) + 0.14;
    return clamp(num / den, vec3<f32>(0.0), vec3<f32>(1.0));
}

fn linear_to_srgb_channel(c: f32) -> f32 {
    let x = clamp(c, 0.0, 1.0);
    if (x <= 0.0031308) {
        return 12.92 * x;
    }
    return 1.055 * pow(x, 1.0 / 2.4) - 0.055;
}

@fragment
fn fs_composite(in: FullscreenOut) -> @location(0) vec4<f32> {
    let hdr_scene = textureSample(src_texture, linear_sampler, in.uv).rgb;
    let bloom = textureSample(bloom_texture, linear_sampler, in.uv).rgb;

    let centered = in.uv - vec2<f32>(0.5, 0.5);
    let r2 = dot(centered, centered);
    let vignette = clamp(1.0 - r2 * 0.55, 0.68, 1.0);

    let bloom_strength = post.params.y;
    let exposure = post.params.z;

    let combined = (hdr_scene + bloom * bloom_strength) * (exposure * vignette);
    var mapped = aces_tonemap(combined);

    if (post.params.w > 0.5) {
        mapped = vec3<f32>(
            linear_to_srgb_channel(mapped.r),
            linear_to_srgb_channel(mapped.g),
            linear_to_srgb_channel(mapped.b),
        );
    }

    return vec4<f32>(mapped, 1.0);
}
