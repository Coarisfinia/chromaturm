// Chromaturm Step 2 v1 Voxel + Cyberpunk Backdrop WGSL Shader
//
// Renders:
// 1. Procedural cyberpunk night-sky skyline backdrop with distant megacity towers,
//    neon apartment windows, and acid-rain storm atmosphere (`vs_backdrop` / `fs_backdrop`).
// 2. Culled chunk & dynamic voxel geometry with 4-corner vertex AO, procedural surface
//    patterns (wet concrete, catwalk grate, brushed steel, glowing neon tubes, sparks,
//    acid puddles & rain streaks), and up to 64 dynamic neon point lights (`vs_voxel` / `fs_voxel`).

struct FrameUniforms {
    view_proj: mat4x4<f32>,
    camera_pos_storm: vec4<f32>,  // xyz = camera eye, w = storm_intensity [0..1]
    viewport_cutaway: vec4<f32>,  // x = width, y = height, z = cutaway_limit_y, w = front_cutaway_limit_z
    light_meta: vec4<u32>,        // x = active_light_count, y = material_count, z = 0, w = 0
}

struct GpuPointLight {
    pos_radius: vec4<f32>,        // xyz = world position, w = radius
    color_intensity: vec4<f32>,   // rgb = linear color, w = intensity
}

struct GpuMaterial {
    albedo_roughness: vec4<f32>,  // rgb = linear albedo, a = roughness
    emissive_strength: vec4<f32>, // rgb = linear emissive tint, a = emissive_strength
    spec_params: vec4<f32>,       // x = specular, y = shininess, z = neon_white_mix, w = pattern_id
}

@group(0) @binding(0)
var<uniform> frame: FrameUniforms;

@group(0) @binding(1)
var<storage, read> lights: array<GpuPointLight>;

@group(0) @binding(2)
var<storage, read> materials: array<GpuMaterial>;

// -----------------------------------------------------------------------------
// Backdrop Pass (fullscreen triangle)
// -----------------------------------------------------------------------------

struct BackdropOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
}

fn hash_u32(x: u32) -> f32 {
    var n = x * 0x27d4eb2du;
    n = n ^ (n >> 15u);
    n = n * 0x85ebca6bu;
    n = n ^ (n >> 13u);
    return f32(n & 0xFFFFu) / 65535.0;
}

fn hash_2i(x: i32, y: i32) -> f32 {
    let ux = bitcast<u32>(x);
    let uy = bitcast<u32>(y);
    return hash_u32(ux * 374761393u + uy * 668265263u);
}

@vertex
fn vs_backdrop(@builtin(vertex_index) vid: u32) -> BackdropOut {
    var positions = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(3.0, -1.0),
        vec2<f32>(-1.0, 3.0),
    );
    let p = positions[vid];
    var out: BackdropOut;
    out.clip_pos = vec4<f32>(p, 0.999999, 1.0);
    out.uv = vec2<f32>(p.x * 0.5 + 0.5, 0.5 - p.y * 0.5);
    return out;
}

@fragment
fn fs_backdrop(in: BackdropOut) -> @location(0) vec4<f32> {
    let u = clamp(in.uv.x, 0.0, 1.0);
    let v = clamp(in.uv.y, 0.0, 1.0);
    let storm = clamp(frame.camera_pos_storm.w, 0.0, 1.0);

    let zenith = mix(vec3<f32>(0.010, 0.015, 0.038), vec3<f32>(0.008, 0.032, 0.036), storm);
    let mid_sky = mix(vec3<f32>(0.022, 0.024, 0.062), vec3<f32>(0.014, 0.056, 0.058), storm);
    let horizon_left = mix(vec3<f32>(0.080, 0.022, 0.095), vec3<f32>(0.025, 0.110, 0.065), storm);
    let horizon_right = mix(vec3<f32>(0.014, 0.068, 0.098), vec3<f32>(0.018, 0.135, 0.085), storm);
    let lower_abyss = mix(vec3<f32>(0.008, 0.010, 0.024), vec3<f32>(0.007, 0.022, 0.020), storm);

    let horizon_color = mix(horizon_left, horizon_right, u);
    let upper = mix(zenith, mid_sky, smoothstep(0.0, 0.48, v));
    let horizon_glow = clamp(1.0 - abs((v - 0.58) / 0.28), 0.0, 1.0);
    var sky = mix(upper, lower_abyss, smoothstep(0.55, 0.98, v))
        + horizon_color * (horizon_glow * horizon_glow * 0.68);

    // Distant megacity tower silhouettes along the horizon.
    let col_bucket = i32(floor(u * 38.0));
    let tower_hash = hash_u32(bitcast<u32>(col_bucket));
    let tower_top = 0.34 + tower_hash * 0.30;
    if (v > tower_top && v < 0.82) {
        let silhouette_fade = 1.0 - smoothstep(0.62, 0.82, v);
        let tower_tint = mix(vec3<f32>(0.009, 0.011, 0.025), vec3<f32>(0.007, 0.020, 0.022), storm);
        sky = mix(sky, tower_tint, 0.55 * silhouette_fade);

        let wx = i32(floor(u * 380.0));
        let wy = i32(floor(v * 210.0));
        if ((wx & 1) == 0 && (wy - (wy / 3) * 3) == 0) {
            let win_h = hash_2i(wx, wy);
            if (win_h > 0.945) {
                var win_col: vec3<f32>;
                if (win_h > 0.975) {
                    win_col = mix(vec3<f32>(0.08, 0.55, 0.68), vec3<f32>(0.14, 0.72, 0.36), storm);
                } else {
                    win_col = vec3<f32>(0.62, 0.14, 0.42);
                }
                sky = sky + win_col * (0.42 * silhouette_fade);
            }
        }
    }

    // Subtle atmospheric storm rain haze in the distant sky backdrop.
    let streak_base = max(sin(u * 42.0 + v * 12.0) * 0.5 + 0.5, 0.0001);
    let streak = pow(streak_base, 8.0);
    let streak_col = mix(vec3<f32>(0.008, 0.015, 0.024), vec3<f32>(0.010, 0.036, 0.024), storm);
    sky = sky + streak_col * (streak * (0.28 + 0.22 * storm));

    return vec4<f32>(sky, 1.0);
}

// -----------------------------------------------------------------------------
// Voxel Geometry Pass
// -----------------------------------------------------------------------------

struct VoxelVertexIn {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) ao: f32,
    @location(4) material_slot: u32,
    @location(5) tint_packed: u32,
}

struct VoxelVertexOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) world_pos: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) ao: f32,
    @location(4) @interpolate(flat) material_slot: u32,
    @location(5) @interpolate(flat) tint_packed: u32,
}

@vertex
fn vs_voxel(in: VoxelVertexIn) -> VoxelVertexOut {
    var out: VoxelVertexOut;
    out.clip_pos = frame.view_proj * vec4<f32>(in.position, 1.0);
    out.world_pos = in.position;
    out.normal = in.normal;
    out.uv = in.uv;
    out.ao = in.ao;
    out.material_slot = in.material_slot;
    out.tint_packed = in.tint_packed;
    return out;
}

fn srgb_u8_to_linear(v: u32) -> f32 {
    let s = f32(v & 255u) / 255.0;
    return select(pow((s + 0.055) / 1.055, 2.4), s / 12.92, s <= 0.04045);
}

fn shade_voxel_fragment(in: VoxelVertexOut) -> vec4<f32> {
    let mat_count = max(frame.light_meta.y, 1u);
    let slot = min(in.material_slot, mat_count - 1u);
    let def = materials[slot];

    let world_pos = in.world_pos;
    let normal = normalize(in.normal);
    let uv = in.uv;
    let ao = clamp(in.ao, 0.25, 1.0);
    let eye = frame.camera_pos_storm.xyz;
    let storm_intensity = clamp(frame.camera_pos_storm.w, 0.0, 1.0);

    let edge_u = min(uv.x, 1.0 - uv.x);
    let edge_v = min(uv.y, 1.0 - uv.y);
    let edge_dist = min(edge_u, edge_v);
    let bevel = smoothstep(0.0, 0.065, edge_dist);

    var base_albedo = def.albedo_roughness.rgb;
    var emissive_color = def.emissive_strength.rgb;
    var emissive_strength = def.emissive_strength.a;
    let tint_mode = (in.tint_packed >> 24u) & 255u;
    if (tint_mode > 0u) {
        let tint_rgb = vec3<f32>(
            srgb_u8_to_linear(in.tint_packed),
            srgb_u8_to_linear(in.tint_packed >> 8u),
            srgb_u8_to_linear(in.tint_packed >> 16u),
        );
        base_albedo = tint_rgb;
        if (tint_mode >= 2u) {
            emissive_color = tint_rgb;
            emissive_strength = max(emissive_strength, 2.4);
        }
    }
    let neon_white_mix = def.spec_params.z;
    let pattern_id = select(u32(def.spec_params.w + 0.5), 0u, tint_mode > 0u);

    var albedo = base_albedo;
    var spec_strength = def.spec_params.x;
    var shininess = max(def.spec_params.y, 1.0);
    var emissive = vec3<f32>(0.0, 0.0, 0.0);

    // Procedural surface patterns matching `lib_render_desc::SurfacePattern`:
    // 0=Plain, 1=WetConcrete, 2=CatwalkGrate, 3=BrushedSteel,
    // 4=NeonTube, 5=SparkCore, 6=AcidLiquid, 7=AcidRainStreak, 8=AcrylicGlass
    if (pattern_id == 1u) {
        let grain = (sin(world_pos.x * 3.7) * cos(world_pos.z * 3.1)
            + sin(world_pos.y * 5.3) * 0.35) * 0.5 + 0.5;
        let puddle = smoothstep(
            0.35,
            0.78,
            (sin(world_pos.x * 0.85 + 0.4) * cos(world_pos.z * 0.92 - 0.3)) * 0.5 + 0.5,
        );
        let seam = 0.72 + 0.28 * bevel;
        let top_wet = select(puddle * 0.35, puddle, normal.y > 0.5);
        albedo = albedo * ((0.86 + 0.24 * grain) * seam * (1.0 - 0.22 * top_wet));
        spec_strength = spec_strength + top_wet * 0.72;
        shininess = shininess + top_wet * 54.0;
    } else if (pattern_id == 2u) {
        let gx = fract(uv.x * 4.0);
        let gy = fract(uv.y * 4.0);
        let rib_x = gx < 0.20 || gx > 0.80;
        let rib_y = gy < 0.20 || gy > 0.80;
        let frame_border = edge_dist < 0.085;
        if (frame_border) {
            albedo = vec3<f32>(0.24, 0.28, 0.35);
            spec_strength = 0.92;
            shininess = 78.0;
        } else if (rib_x || rib_y) {
            albedo = albedo * 1.18;
            spec_strength = 0.88;
            shininess = 72.0;
        } else {
            albedo = vec3<f32>(0.028, 0.036, 0.056);
            spec_strength = 0.16;
            shininess = 18.0;
        }
    } else if (pattern_id == 3u) {
        let brushed = 0.92 + 0.14 * (sin(uv.x * 14.0 + uv.y * 2.0) * 0.5 + 0.5);
        let rim_highlight = select(1.0, 1.28, edge_dist < 0.055);
        albedo = albedo * (brushed * rim_highlight * (0.82 + 0.18 * bevel));
        spec_strength = 0.95;
        shininess = 92.0;
    } else if (pattern_id == 4u) {
        let housing = smoothstep(0.055, 0.115, edge_dist);
        let core_hot = smoothstep(0.16, 0.44, edge_dist);
        let frame_albedo = vec3<f32>(0.06, 0.07, 0.10);
        albedo = mix(frame_albedo, base_albedo, housing);
        let hot_tint = mix(emissive_color, vec3<f32>(1.0, 1.0, 1.0), core_hot * neon_white_mix);
        emissive = hot_tint * (emissive_strength * housing * (0.85 + 0.45 * core_hot));
    } else if (pattern_id == 5u) {
        albedo = base_albedo;
        emissive = emissive_color * emissive_strength;
    } else if (pattern_id == 6u) {
        let shimmer = 0.88 + 0.24 * (sin(world_pos.x * 6.0 + world_pos.z * 5.0) * 0.5 + 0.5);
        albedo = base_albedo * shimmer;
        emissive = emissive_color * (emissive_strength * shimmer);
    } else if (pattern_id == 7u) {
        let tip_glow = 0.65 + 0.55 * (1.0 - uv.y);
        albedo = base_albedo;
        emissive = emissive_color * (emissive_strength * tip_glow);
    } else if (pattern_id == 8u) {
        let is_frame = edge_dist < 0.045;
        let diag_glint = abs(uv.x - uv.y) < 0.016;
        if (is_frame) {
            albedo = vec3<f32>(0.14, 0.22, 0.30);
            emissive = emissive_color * (emissive_strength * 0.30);
            spec_strength = 0.92;
            shininess = 104.0;
        } else if (diag_glint) {
            albedo = mix(base_albedo, vec3<f32>(1.0, 1.0, 1.0), 0.35);
            emissive = emissive_color * (emissive_strength * 0.42);
            spec_strength = 0.95;
            shininess = 112.0;
        } else {
            discard;
        }
    } else if (pattern_id == 9u) {
        // Holographic 2.5D Fog-of-War shroud: dark scanline veil with subtle perimeter trim.
        let is_border = edge_dist < 0.028;
        let scan_y = fract(world_pos.y * 5.0);
        let scan_x = fract(world_pos.x * 2.5);
        if (is_border) {
            albedo = vec3<f32>(0.04, 0.09, 0.16);
            emissive = emissive_color * (emissive_strength * 0.72);
        } else if (scan_y < 0.74 || scan_x < 0.22) {
            let band_mod = 0.85 + 0.15 * sin(world_pos.y * 14.0 + world_pos.x * 3.0);
            albedo = base_albedo * band_mod;
            emissive = emissive_color * (emissive_strength * 0.09);
        } else {
            discard;
        }
    } else if (pattern_id == 10u) {
        // Depth-faded foreground +Z vehicle ghost (~35% coverage) preserving focused room readability.
        let is_wire = edge_dist < 0.045;
        let scan = fract((world_pos.y + world_pos.x * 0.35) * 6.0);
        if (is_wire) {
            albedo = base_albedo;
            emissive = emissive_color * (emissive_strength * 0.65);
        } else if (scan < 0.32) {
            albedo = base_albedo * 0.75;
            emissive = emissive_color * (emissive_strength * 0.22);
        } else {
            discard;
        }
    } else {
        albedo = albedo * (0.8 + 0.2 * bevel);
        if (emissive_strength > 0.0) {
            emissive = emissive_color * emissive_strength;
        }
    }

    let view_dir = normalize(eye - world_pos);

    let hemi_t = normal.y * 0.5 + 0.5;
    let sky_ambient = mix(vec3<f32>(0.075, 0.105, 0.195), vec3<f32>(0.058, 0.165, 0.125), storm_intensity);
    let ground_ambient = mix(vec3<f32>(0.048, 0.022, 0.082), vec3<f32>(0.032, 0.070, 0.055), storm_intensity);
    let ambient = mix(ground_ambient, sky_ambient, hemi_t) * ao;

    let key_dir = normalize(vec3<f32>(0.42, 0.80, 0.42));
    let key_color = mix(vec3<f32>(0.36, 0.44, 0.64), vec3<f32>(0.24, 0.52, 0.44), storm_intensity * 0.75);
    let key_ndotl = max(dot(normal, key_dir), 0.0);
    let key_half = normalize(key_dir + view_dir);
    let key_ndoth = max(dot(normal, key_half), 0.0);
    var key_spec = 0.0;
    if (key_ndoth > 0.0001) {
        key_spec = pow(key_ndoth, shininess) * spec_strength * 0.36;
    }

    let fill_dir = normalize(vec3<f32>(-0.60, 0.35, -0.72));
    let fill_color = vec3<f32>(0.18, 0.08, 0.25);
    let fill_ndotl = max(dot(normal, fill_dir) * 0.5 + 0.5, 0.0) * 0.50;

    var axis_tint = 0.88;
    if (normal.y > 0.5) {
        axis_tint = 1.08;
    } else if (abs(normal.x) > 0.5) {
        axis_tint = 0.96;
    }

    var color = (albedo * (ambient
        + key_color * (key_ndotl * (0.45 + 0.55 * ao))
        + fill_color * (fill_ndotl * ao))) * axis_tint
        + key_color * (key_spec * ao);

    // Up to 64 dynamic neon point lights.
    let light_count = min(frame.light_meta.x, 64u);
    let ao_mix = 0.42 + 0.58 * ao;
    for (var i = 0u; i < light_count; i = i + 1u) {
        let light = lights[i];
        let to_light = light.pos_radius.xyz - world_pos;
        let dist_sq = dot(to_light, to_light);
        let radius = light.pos_radius.w;
        let max_r2 = radius * radius;
        if (dist_sq >= max_r2 || dist_sq < 1e-6) {
            continue;
        }

        let inv_dist = inverseSqrt(dist_sq);
        let l_dir = to_light * inv_dist;
        let window = max(1.0 - dist_sq / max_r2, 0.0);
        let atten = (window * window) / (1.0 + dist_sq * 0.38);

        let ndotl = dot(normal, l_dir);
        let diff = max(ndotl, 0.0);
        let wrap = max((ndotl + 0.25) / 1.25, 0.0) * 0.16;

        let light_energy = light.color_intensity.rgb * (light.color_intensity.w * atten);
        color = color + albedo * light_energy * ((diff + wrap) * ao_mix);

        if (diff > 0.0) {
            let half_vec = normalize(l_dir + view_dir);
            let ndoth = max(dot(normal, half_vec), 0.0);
            if (ndoth > 0.0001) {
                let spec = pow(ndoth, shininess) * spec_strength;
                color = color + light_energy * (spec * 0.65 * ao_mix);
            }
        }
    }

    let fresnel_base = max(1.0 - max(dot(normal, view_dir), 0.0), 0.0001);
    let fresnel = pow(fresnel_base, 3.0);
    let rim_col = mix(vec3<f32>(0.04, 0.09, 0.15), vec3<f32>(0.06, 0.22, 0.12), storm_intensity);
    color = color + rim_col * (fresnel * spec_strength * (0.35 + 0.45 * storm_intensity) * ao);

    return vec4<f32>(color + emissive, 1.0);
}

@fragment
fn fs_voxel(in: VoxelVertexOut) -> @location(0) vec4<f32> {
    if (in.world_pos.y > frame.viewport_cutaway.z || in.world_pos.z > frame.viewport_cutaway.w) {
        discard;
    }
    return shade_voxel_fragment(in);
}

@fragment
fn fs_voxel_dynamic(in: VoxelVertexOut) -> @location(0) vec4<f32> {
    return shade_voxel_fragment(in);
}
