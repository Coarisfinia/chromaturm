//! Pure-Rust, zero-`unsafe` GLB 2.0 / glTF binary container parser and asset inspector.
//!
//! Inspired by `khovax/src/game-models/inspect_meshy.py`, extracting file fingerprints,
//! generator/AI markers, world-transformed AABB bounds, ground clearance, horizontal footprint,
//! mesh/primitive/triangle/shell statistics, materials/textures, skins/joints, and animation clips.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt;
use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};

const GLB_MAGIC: &[u8; 4] = b"glTF";
const GLB_VERSION_2: u32 = 2;
const CHUNK_TYPE_JSON: &[u8; 4] = b"JSON";
const CHUNK_TYPE_BIN: &[u8; 4] = b"BIN\0";

const COMPONENT_UNSIGNED_BYTE: u32 = 5121;
const COMPONENT_UNSIGNED_SHORT: u32 = 5123;
const COMPONENT_UNSIGNED_INT: u32 = 5125;
const COMPONENT_FLOAT: u32 = 5126;

const MODE_TRIANGLES: u32 = 4;
const MODE_TRIANGLE_STRIP: u32 = 5;
const MODE_TRIANGLE_FAN: u32 = 6;

const MAX_NODE_TRAVERSAL_DEPTH: usize = 256;

/// Errors returned while reading or parsing a GLB 2.0 asset.
#[derive(Debug)]
pub enum GlbError {
    Io(std::io::Error),
    InvalidHeader(String),
    TruncatedChunk { offset: usize, declared: usize },
    MissingJsonChunk,
    InvalidJson(String),
    ExternalUri(String),
    InvalidAccessor(String),
}

impl fmt::Display for GlbError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(err) => write!(f, "I/O error reading GLB: {err}"),
            Self::InvalidHeader(msg) => write!(f, "invalid GLB header: {msg}"),
            Self::TruncatedChunk { offset, declared } => write!(
                f,
                "truncated GLB chunk at byte offset {offset} (declared {declared} bytes)"
            ),
            Self::MissingJsonChunk => write!(f, "GLB file has no JSON chunk"),
            Self::InvalidJson(msg) => write!(f, "invalid glTF JSON chunk: {msg}"),
            Self::ExternalUri(uri) => {
                write!(f, "refused GLB referencing external URI '{uri}'")
            }
            Self::InvalidAccessor(msg) => write!(f, "invalid glTF accessor/bufferView: {msg}"),
        }
    }
}

impl std::error::Error for GlbError {}

impl From<std::io::Error> for GlbError {
    fn from(value: std::io::Error) -> Self {
        Self::Io(value)
    }
}

/// Axis-aligned bounding box in world space (glTF right-handed Y-up coordinates).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AabbBounds {
    pub min_xyz: [f32; 3],
    pub max_xyz: [f32; 3],
    pub width: f32,
    pub height: f32,
    pub depth: f32,
    /// Minimum Y coordinate (`min_xyz[1]`); `0.0` means resting flush on the ground plane.
    pub ground_clearance: f32,
    /// Maximum horizontal Euclidean distance `sqrt(x^2 + z^2)` from the origin.
    pub footprint_radius: f32,
}

/// Summary of a single glTF PBR material.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MaterialReport {
    pub index: usize,
    pub name: Option<String>,
    pub alpha_mode: String,
    pub double_sided: bool,
    pub base_color_factor: [f32; 4],
    pub metallic_factor: f32,
    pub roughness_factor: f32,
    /// Linear Rec.709 luminance of `base_color_factor` RGB.
    pub albedo_luminance: f32,
    pub has_base_color_texture: bool,
    pub has_normal_texture: bool,
    pub has_metallic_roughness_texture: bool,
    pub has_emissive_texture: bool,
    pub referenced_by_primitives: usize,
}

/// Summary of an embedded image/texture in the GLB BIN chunk.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TextureReport {
    pub index: usize,
    pub name: Option<String>,
    pub mime_type: String,
    pub byte_size: usize,
    pub dimensions: Option<[u32; 2]>,
    pub metadata_tags: Vec<String>,
}

/// Summary of an animation clip.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AnimationClipReport {
    pub name: String,
    pub duration_seconds: f32,
    pub channel_count: usize,
}

/// Complete inspection report for a GLB 2.0 asset.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GlbInspectionReport {
    pub file_name: Option<String>,
    pub file_size_bytes: usize,
    pub sha256: String,
    pub gltf_version: String,
    pub generator: Option<String>,
    pub copyright: Option<String>,
    pub generator_markers: Vec<String>,
    pub scene_count: usize,
    pub node_count: usize,
    pub rotated_mesh_nodes: Vec<String>,
    pub mesh_count: usize,
    pub primitive_count: usize,
    pub vertex_count: usize,
    pub triangle_count: usize,
    pub non_finite_vertices: usize,
    pub has_normals: bool,
    pub has_uvs: bool,
    pub connected_shells: usize,
    pub bounds: Option<AabbBounds>,
    pub materials: Vec<MaterialReport>,
    pub invalid_material_refs: Vec<usize>,
    pub textures: Vec<TextureReport>,
    pub skin_count: usize,
    pub joint_count: usize,
    pub animations: Vec<AnimationClipReport>,
}

// --- Serde glTF 2.0 JSON subset ---

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct GltfRoot {
    #[serde(default)]
    asset: GltfAsset,
    scene: Option<usize>,
    #[serde(default)]
    scenes: Vec<GltfScene>,
    #[serde(default)]
    nodes: Vec<GltfNode>,
    #[serde(default)]
    meshes: Vec<GltfMesh>,
    #[serde(default)]
    materials: Vec<GltfMaterial>,
    #[serde(default)]
    images: Vec<GltfImage>,
    #[serde(default)]
    buffers: Vec<GltfBuffer>,
    #[serde(default)]
    buffer_views: Vec<GltfBufferView>,
    #[serde(default)]
    accessors: Vec<GltfAccessor>,
    #[serde(default)]
    skins: Vec<GltfSkin>,
    #[serde(default)]
    animations: Vec<GltfAnimation>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct GltfAsset {
    #[serde(default)]
    version: String,
    generator: Option<String>,
    copyright: Option<String>,
}

#[derive(Debug, Deserialize)]
struct GltfScene {
    #[serde(default)]
    nodes: Vec<usize>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct GltfNode {
    name: Option<String>,
    #[serde(default)]
    children: Vec<usize>,
    mesh: Option<usize>,
    matrix: Option<[f64; 16]>,
    translation: Option<[f64; 3]>,
    rotation: Option<[f64; 4]>,
    scale: Option<[f64; 3]>,
}

#[derive(Debug, Deserialize)]
struct GltfMesh {
    #[serde(default)]
    primitives: Vec<GltfPrimitive>,
}

#[derive(Debug, Deserialize)]
struct GltfPrimitive {
    #[serde(default)]
    attributes: BTreeMap<String, usize>,
    indices: Option<usize>,
    material: Option<usize>,
    mode: Option<u32>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct GltfMaterial {
    name: Option<String>,
    alpha_mode: Option<String>,
    #[serde(default)]
    double_sided: bool,
    pbr_metallic_roughness: Option<GltfPbrMetallicRoughness>,
    normal_texture: Option<serde_json::Value>,
    emissive_texture: Option<serde_json::Value>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct GltfPbrMetallicRoughness {
    base_color_factor: Option<[f32; 4]>,
    metallic_factor: Option<f32>,
    roughness_factor: Option<f32>,
    base_color_texture: Option<serde_json::Value>,
    metallic_roughness_texture: Option<serde_json::Value>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct GltfImage {
    name: Option<String>,
    uri: Option<String>,
    mime_type: Option<String>,
    buffer_view: Option<usize>,
}

#[derive(Debug, Deserialize)]
struct GltfBuffer {
    uri: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct GltfBufferView {
    #[serde(default)]
    byte_offset: usize,
    byte_length: usize,
    byte_stride: Option<usize>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct GltfAccessor {
    buffer_view: Option<usize>,
    #[serde(default)]
    byte_offset: usize,
    component_type: u32,
    count: usize,
    #[serde(rename = "type")]
    accessor_type: String,
    #[serde(default)]
    max: Option<Vec<f32>>,
}

#[derive(Debug, Deserialize)]
struct GltfSkin {
    #[serde(default)]
    joints: Vec<usize>,
}

#[derive(Debug, Deserialize)]
struct GltfAnimation {
    name: Option<String>,
    #[serde(default)]
    channels: Vec<serde_json::Value>,
    #[serde(default)]
    samplers: Vec<GltfAnimationSampler>,
}

#[derive(Debug, Deserialize)]
struct GltfAnimationSampler {
    input: usize,
}

/// Reads a `.glb` file from disk and returns a full [`GlbInspectionReport`].
pub fn inspect_glb_file(path: &Path) -> Result<GlbInspectionReport, GlbError> {
    let bytes = fs::read(path)?;
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .map(ToOwned::to_owned);
    inspect_glb_bytes(&bytes, file_name)
}

/// Parses raw GLB 2.0 bytes in memory and returns a full [`GlbInspectionReport`].
pub fn inspect_glb_bytes(
    bytes: &[u8],
    file_name: Option<String>,
) -> Result<GlbInspectionReport, GlbError> {
    let (json_chunk, bin_chunk) = parse_glb_container(bytes)?;
    let raw_json: serde_json::Value =
        serde_json::from_slice(json_chunk).map_err(|e| GlbError::InvalidJson(e.to_string()))?;
    let gltf: GltfRoot = serde_json::from_value(raw_json.clone())
        .map_err(|e| GlbError::InvalidJson(e.to_string()))?;

    // Reject external file URIs so inspection is strictly self-contained.
    for buffer in &gltf.buffers {
        if let Some(uri) = &buffer.uri
            && !uri.starts_with("data:")
        {
            return Err(GlbError::ExternalUri(uri.clone()));
        }
    }
    for image in &gltf.images {
        if let Some(uri) = &image.uri
            && !uri.starts_with("data:")
        {
            return Err(GlbError::ExternalUri(uri.clone()));
        }
    }

    let sha256 = lib_crypto::sha256_hex(bytes);

    // Embedded textures & image metadata tags.
    let mut textures = Vec::with_capacity(gltf.images.len());
    let mut generator_markers = Vec::new();
    for (idx, img) in gltf.images.iter().enumerate() {
        let img_bytes = img
            .buffer_view
            .and_then(|bv| extract_buffer_view(bin_chunk, &gltf.buffer_views, bv).ok());
        let (detected_mime, dimensions, metadata_tags) = match img_bytes {
            Some(data) => inspect_image_bytes(data),
            None => ("external/unknown".to_string(), None, Vec::new()),
        };
        let mime_type = img.mime_type.clone().unwrap_or(detected_mime);
        for tag in &metadata_tags {
            generator_markers.push(format!("image[{idx}].{tag}"));
        }
        textures.push(TextureReport {
            index: idx,
            name: img.name.clone(),
            mime_type,
            byte_size: img_bytes.map_or(0, <[u8]>::len),
            dimensions,
            metadata_tags,
        });
    }

    // Detect Meshy / Blender / AI markers in asset metadata and extras.
    if let Some(generator) = &gltf.asset.generator
        && let Some(tag) = detect_marker_label(generator)
    {
        generator_markers.push(format!("asset.generator:{tag}"));
    }
    if let Some(copy) = &gltf.asset.copyright
        && let Some(tag) = detect_marker_label(copy)
    {
        generator_markers.push(format!("asset.copyright:{tag}"));
    }
    if has_marked_extras(&raw_json) {
        generator_markers.push("extras:ai_marker".to_string());
    }

    // Traverse scene graph to gather world transforms for every instanced mesh node.
    let mut mesh_instances: Vec<(usize, [f64; 16])> = Vec::new();
    let mut rotated_mesh_nodes = Vec::new();

    let root_nodes = collect_root_nodes(&gltf);
    let mut stack_visited = BTreeSet::new();
    for root_idx in root_nodes {
        traverse_node(
            &gltf.nodes,
            root_idx,
            MAT4_IDENTITY,
            0,
            &mut stack_visited,
            &mut mesh_instances,
            &mut rotated_mesh_nodes,
        );
    }

    // If the GLB defines meshes but no scene/node references them, still inspect raw meshes at identity.
    if mesh_instances.is_empty() && !gltf.meshes.is_empty() {
        for mesh_idx in 0..gltf.meshes.len() {
            mesh_instances.push((mesh_idx, MAT4_IDENTITY));
        }
    }

    // Accumulate geometry stats, AABB bounds, material references, and connected components.
    let mut primitive_count = 0usize;
    let mut vertex_count = 0usize;
    let mut triangle_count = 0usize;
    let mut non_finite_vertices = 0usize;
    let mut has_normals = false;
    let mut has_uvs = false;
    let mut material_ref_counts = vec![0usize; gltf.materials.len()];
    let mut invalid_material_refs = Vec::new();

    let mut min_xyz = [f64::INFINITY; 3];
    let mut max_xyz = [f64::NEG_INFINITY; 3];
    let mut max_footprint_sq = 0.0_f64;
    let mut any_finite_vertex = false;

    let mut weld_map: HashMap<(i64, i64, i64), usize> = HashMap::new();
    let mut dsu = DisjointSet::new();
    let mut used_in_triangle: Vec<bool> = Vec::new();

    for (mesh_idx, world_mat) in &mesh_instances {
        let Some(mesh) = gltf.meshes.get(*mesh_idx) else {
            continue;
        };
        for prim in &mesh.primitives {
            primitive_count += 1;
            if prim.attributes.contains_key("NORMAL") {
                has_normals = true;
            }
            if prim.attributes.contains_key("TEXCOORD_0") {
                has_uvs = true;
            }
            if let Some(mat_idx) = prim.material {
                if let Some(slot) = material_ref_counts.get_mut(mat_idx) {
                    *slot += 1;
                } else {
                    invalid_material_refs.push(mat_idx);
                }
            }

            let Some(&pos_acc_idx) = prim.attributes.get("POSITION") else {
                continue;
            };
            let local_positions = read_vec3_f32_accessor(
                &gltf.accessors,
                &gltf.buffer_views,
                bin_chunk,
                pos_acc_idx,
            )?;
            vertex_count += local_positions.len();

            // Transform vertices into world space and map to welded vertex IDs.
            let mut prim_welded_ids: Vec<Option<usize>> = Vec::with_capacity(local_positions.len());
            for pos in &local_positions {
                let wp =
                    mat4_transform_point(world_mat, [pos[0] as f64, pos[1] as f64, pos[2] as f64]);
                if wp.iter().all(|v| v.is_finite()) {
                    any_finite_vertex = true;
                    for axis in 0..3 {
                        if wp[axis] < min_xyz[axis] {
                            min_xyz[axis] = wp[axis];
                        }
                        if wp[axis] > max_xyz[axis] {
                            max_xyz[axis] = wp[axis];
                        }
                    }
                    let fp_sq = wp[0] * wp[0] + wp[2] * wp[2];
                    if fp_sq > max_footprint_sq {
                        max_footprint_sq = fp_sq;
                    }
                    let key = (
                        (wp[0] * 100_000.0).round() as i64,
                        (wp[1] * 100_000.0).round() as i64,
                        (wp[2] * 100_000.0).round() as i64,
                    );
                    let id = *weld_map.entry(key).or_insert_with(|| {
                        let next = dsu.push();
                        used_in_triangle.push(false);
                        next
                    });
                    prim_welded_ids.push(Some(id));
                } else {
                    non_finite_vertices += 1;
                    prim_welded_ids.push(None);
                }
            }

            let mode = prim.mode.unwrap_or(MODE_TRIANGLES);
            let indices: Vec<usize> = match prim.indices {
                Some(idx_acc) => {
                    read_indices_accessor(&gltf.accessors, &gltf.buffer_views, bin_chunk, idx_acc)?
                }
                None => (0..local_positions.len()).collect(),
            };

            let tri_iter = extract_triangles(mode, &indices);
            for [a, b, c] in tri_iter {
                triangle_count += 1;
                if let (Some(Some(wa)), Some(Some(wb)), Some(Some(wc))) = (
                    prim_welded_ids.get(a),
                    prim_welded_ids.get(b),
                    prim_welded_ids.get(c),
                ) {
                    used_in_triangle[*wa] = true;
                    used_in_triangle[*wb] = true;
                    used_in_triangle[*wc] = true;
                    dsu.union(*wa, *wb);
                    dsu.union(*wb, *wc);
                }
            }
        }
    }

    let mut shell_roots = BTreeSet::new();
    for (id, &used) in used_in_triangle.iter().enumerate() {
        if used {
            shell_roots.insert(dsu.find(id));
        }
    }
    let connected_shells = shell_roots.len();

    let bounds = if any_finite_vertex {
        let min_f = [min_xyz[0] as f32, min_xyz[1] as f32, min_xyz[2] as f32];
        let max_f = [max_xyz[0] as f32, max_xyz[1] as f32, max_xyz[2] as f32];
        Some(AabbBounds {
            min_xyz: min_f,
            max_xyz: max_f,
            width: (max_xyz[0] - min_xyz[0]) as f32,
            height: (max_xyz[1] - min_xyz[1]) as f32,
            depth: (max_xyz[2] - min_xyz[2]) as f32,
            ground_clearance: min_xyz[1] as f32,
            footprint_radius: max_footprint_sq.sqrt() as f32,
        })
    } else {
        None
    };

    // Materials report.
    let materials: Vec<MaterialReport> = gltf
        .materials
        .iter()
        .enumerate()
        .map(|(idx, mat)| {
            let pbr = mat.pbr_metallic_roughness.as_ref();
            let base_color = pbr
                .and_then(|p| p.base_color_factor)
                .unwrap_or([1.0, 1.0, 1.0, 1.0]);
            let metallic = pbr.and_then(|p| p.metallic_factor).unwrap_or(1.0);
            let roughness = pbr.and_then(|p| p.roughness_factor).unwrap_or(1.0);
            let albedo_luminance =
                0.2126 * base_color[0] + 0.7152 * base_color[1] + 0.0722 * base_color[2];
            MaterialReport {
                index: idx,
                name: mat.name.clone(),
                alpha_mode: mat
                    .alpha_mode
                    .clone()
                    .unwrap_or_else(|| "OPAQUE".to_string()),
                double_sided: mat.double_sided,
                base_color_factor: base_color,
                metallic_factor: metallic,
                roughness_factor: roughness,
                albedo_luminance,
                has_base_color_texture: pbr.is_some_and(|p| p.base_color_texture.is_some()),
                has_normal_texture: mat.normal_texture.is_some(),
                has_metallic_roughness_texture: pbr
                    .is_some_and(|p| p.metallic_roughness_texture.is_some()),
                has_emissive_texture: mat.emissive_texture.is_some(),
                referenced_by_primitives: material_ref_counts[idx],
            }
        })
        .collect();

    // Skins & joints.
    let unique_joints: BTreeSet<usize> = gltf
        .skins
        .iter()
        .flat_map(|s| s.joints.iter().copied())
        .collect();

    // Animations & durations.
    let mut animations = Vec::with_capacity(gltf.animations.len());
    for (idx, anim) in gltf.animations.iter().enumerate() {
        let mut max_time = 0.0_f32;
        for sampler in &anim.samplers {
            let duration = read_animation_input_max(
                &gltf.accessors,
                &gltf.buffer_views,
                bin_chunk,
                sampler.input,
            )?;
            if duration > max_time {
                max_time = duration;
            }
        }
        animations.push(AnimationClipReport {
            name: anim
                .name
                .clone()
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| format!("clip_{idx}")),
            duration_seconds: max_time,
            channel_count: anim.channels.len(),
        });
    }

    Ok(GlbInspectionReport {
        file_name,
        file_size_bytes: bytes.len(),
        sha256,
        gltf_version: if gltf.asset.version.is_empty() {
            "2.0".to_string()
        } else {
            gltf.asset.version
        },
        generator: gltf.asset.generator,
        copyright: gltf.asset.copyright,
        generator_markers,
        scene_count: gltf.scenes.len(),
        node_count: gltf.nodes.len(),
        rotated_mesh_nodes,
        mesh_count: gltf.meshes.len(),
        primitive_count,
        vertex_count,
        triangle_count,
        non_finite_vertices,
        has_normals,
        has_uvs,
        connected_shells,
        bounds,
        materials,
        invalid_material_refs,
        textures,
        skin_count: gltf.skins.len(),
        joint_count: unique_joints.len(),
        animations,
    })
}

fn parse_glb_container(bytes: &[u8]) -> Result<(&[u8], &[u8]), GlbError> {
    if bytes.len() < 12 {
        return Err(GlbError::InvalidHeader(format!(
            "file too small ({} bytes, minimum 12)",
            bytes.len()
        )));
    }
    if &bytes[0..4] != GLB_MAGIC {
        return Err(GlbError::InvalidHeader(
            "missing 'glTF' magic bytes".to_string(),
        ));
    }
    let version = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
    if version != GLB_VERSION_2 {
        return Err(GlbError::InvalidHeader(format!(
            "unsupported GLB version {version} (expected 2)"
        )));
    }
    let declared_len = u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]) as usize;
    if declared_len < 12 || declared_len > bytes.len() {
        return Err(GlbError::InvalidHeader(format!(
            "declared GLB length {declared_len} out of bounds for {} bytes",
            bytes.len()
        )));
    }

    let mut offset = 12usize;
    let mut json_chunk: Option<&[u8]> = None;
    let mut bin_chunk: &[u8] = &[];

    while offset < declared_len {
        let header_end = offset.checked_add(8).ok_or(GlbError::TruncatedChunk {
            offset,
            declared: 8,
        })?;
        if header_end > declared_len {
            return Err(GlbError::TruncatedChunk {
                offset,
                declared: 8,
            });
        }
        let chunk_len = u32::from_le_bytes([
            bytes[offset],
            bytes[offset + 1],
            bytes[offset + 2],
            bytes[offset + 3],
        ]) as usize;
        let chunk_type = &bytes[offset + 4..offset + 8];
        let chunk_end = header_end
            .checked_add(chunk_len)
            .ok_or(GlbError::TruncatedChunk {
                offset,
                declared: chunk_len,
            })?;
        if chunk_end > declared_len {
            return Err(GlbError::TruncatedChunk {
                offset,
                declared: chunk_len,
            });
        }
        let payload = &bytes[header_end..chunk_end];
        if chunk_type == CHUNK_TYPE_JSON && json_chunk.is_none() {
            json_chunk = Some(payload);
        } else if chunk_type == CHUNK_TYPE_BIN && bin_chunk.is_empty() {
            bin_chunk = payload;
        }
        offset = chunk_end;
    }

    let json = json_chunk.ok_or(GlbError::MissingJsonChunk)?;
    Ok((json, bin_chunk))
}

fn extract_buffer_view<'a>(
    bin: &'a [u8],
    views: &[GltfBufferView],
    view_idx: usize,
) -> Result<&'a [u8], GlbError> {
    let view = views.get(view_idx).ok_or_else(|| {
        GlbError::InvalidAccessor(format!("bufferView index {view_idx} out of bounds"))
    })?;
    let end = view
        .byte_offset
        .checked_add(view.byte_length)
        .ok_or_else(|| {
            GlbError::InvalidAccessor(format!("bufferView {view_idx} byte range overflow"))
        })?;
    if end > bin.len() {
        return Err(GlbError::InvalidAccessor(format!(
            "bufferView {view_idx} range {}..{end} exceeds BIN chunk size {}",
            view.byte_offset,
            bin.len()
        )));
    }
    Ok(&bin[view.byte_offset..end])
}

const MAX_VIRTUAL_ACCESSOR_ELEMENTS: usize = 10_000_000;

fn validate_accessor_span(
    label: &str,
    acc_idx: usize,
    count: usize,
    byte_offset: usize,
    stride: usize,
    elem_size: usize,
    slice_len: usize,
) -> Result<(), GlbError> {
    if count == 0 {
        return Ok(());
    }
    let last_offset = byte_offset
        .checked_add((count - 1).checked_mul(stride).ok_or_else(|| {
            GlbError::InvalidAccessor(format!("{label} accessor {acc_idx} stride overflow"))
        })?)
        .ok_or_else(|| {
            GlbError::InvalidAccessor(format!("{label} accessor {acc_idx} byte offset overflow"))
        })?;
    let required_end = last_offset.checked_add(elem_size).ok_or_else(|| {
        GlbError::InvalidAccessor(format!("{label} accessor {acc_idx} end byte overflow"))
    })?;
    if required_end > slice_len {
        return Err(GlbError::InvalidAccessor(format!(
            "{label} accessor {acc_idx} requires {required_end} bytes (count={count}), exceeding bufferView length {slice_len}"
        )));
    }
    Ok(())
}

fn read_vec3_f32_accessor(
    accessors: &[GltfAccessor],
    views: &[GltfBufferView],
    bin: &[u8],
    acc_idx: usize,
) -> Result<Vec<[f32; 3]>, GlbError> {
    let acc = accessors.get(acc_idx).ok_or_else(|| {
        GlbError::InvalidAccessor(format!("POSITION accessor {acc_idx} out of bounds"))
    })?;
    if acc.component_type != COMPONENT_FLOAT || acc.accessor_type != "VEC3" {
        return Err(GlbError::InvalidAccessor(format!(
            "POSITION accessor {acc_idx} must be FLOAT VEC3 (got componentType={}, type={})",
            acc.component_type, acc.accessor_type
        )));
    }
    let Some(view_idx) = acc.buffer_view else {
        if acc.count > MAX_VIRTUAL_ACCESSOR_ELEMENTS {
            return Err(GlbError::InvalidAccessor(format!(
                "POSITION accessor {acc_idx} without bufferView has excessive count {}",
                acc.count
            )));
        }
        return Ok(vec![[0.0; 3]; acc.count]);
    };
    let view = views
        .get(view_idx)
        .ok_or_else(|| GlbError::InvalidAccessor(format!("bufferView {view_idx} out of bounds")))?;
    let slice = extract_buffer_view(bin, views, view_idx)?;
    let elem_size = 12usize;
    let stride = view.byte_stride.unwrap_or(elem_size);
    if stride < elem_size {
        return Err(GlbError::InvalidAccessor(format!(
            "bufferView {view_idx} stride {stride} smaller than VEC3 size {elem_size}"
        )));
    }
    validate_accessor_span(
        "POSITION",
        acc_idx,
        acc.count,
        acc.byte_offset,
        stride,
        elem_size,
        slice.len(),
    )?;

    let mut out = Vec::with_capacity(acc.count);
    for i in 0..acc.count {
        let start = acc.byte_offset + i * stride;
        let x = f32::from_le_bytes([
            slice[start],
            slice[start + 1],
            slice[start + 2],
            slice[start + 3],
        ]);
        let y = f32::from_le_bytes([
            slice[start + 4],
            slice[start + 5],
            slice[start + 6],
            slice[start + 7],
        ]);
        let z = f32::from_le_bytes([
            slice[start + 8],
            slice[start + 9],
            slice[start + 10],
            slice[start + 11],
        ]);
        out.push([x, y, z]);
    }
    Ok(out)
}

fn read_indices_accessor(
    accessors: &[GltfAccessor],
    views: &[GltfBufferView],
    bin: &[u8],
    acc_idx: usize,
) -> Result<Vec<usize>, GlbError> {
    let acc = accessors.get(acc_idx).ok_or_else(|| {
        GlbError::InvalidAccessor(format!("indices accessor {acc_idx} out of bounds"))
    })?;
    if acc.accessor_type != "SCALAR" {
        return Err(GlbError::InvalidAccessor(format!(
            "indices accessor {acc_idx} must be SCALAR (got {})",
            acc.accessor_type
        )));
    }
    let elem_size = match acc.component_type {
        COMPONENT_UNSIGNED_BYTE => 1usize,
        COMPONENT_UNSIGNED_SHORT => 2usize,
        COMPONENT_UNSIGNED_INT => 4usize,
        other => {
            return Err(GlbError::InvalidAccessor(format!(
                "indices accessor {acc_idx} unsupported componentType {other}"
            )));
        }
    };
    let Some(view_idx) = acc.buffer_view else {
        if acc.count > MAX_VIRTUAL_ACCESSOR_ELEMENTS {
            return Err(GlbError::InvalidAccessor(format!(
                "indices accessor {acc_idx} without bufferView has excessive count {}",
                acc.count
            )));
        }
        return Ok(vec![0; acc.count]);
    };
    let view = views
        .get(view_idx)
        .ok_or_else(|| GlbError::InvalidAccessor(format!("bufferView {view_idx} out of bounds")))?;
    let slice = extract_buffer_view(bin, views, view_idx)?;
    let stride = view.byte_stride.unwrap_or(elem_size);
    if stride < elem_size {
        return Err(GlbError::InvalidAccessor(format!(
            "indices bufferView {view_idx} stride {stride} < {elem_size}"
        )));
    }
    validate_accessor_span(
        "indices",
        acc_idx,
        acc.count,
        acc.byte_offset,
        stride,
        elem_size,
        slice.len(),
    )?;

    let mut out = Vec::with_capacity(acc.count);
    for i in 0..acc.count {
        let start = acc.byte_offset + i * stride;
        let val = match acc.component_type {
            COMPONENT_UNSIGNED_BYTE => slice[start] as usize,
            COMPONENT_UNSIGNED_SHORT => {
                u16::from_le_bytes([slice[start], slice[start + 1]]) as usize
            }
            COMPONENT_UNSIGNED_INT => u32::from_le_bytes([
                slice[start],
                slice[start + 1],
                slice[start + 2],
                slice[start + 3],
            ]) as usize,
            _ => unreachable!(),
        };
        out.push(val);
    }
    Ok(out)
}

fn read_animation_input_max(
    accessors: &[GltfAccessor],
    views: &[GltfBufferView],
    bin: &[u8],
    acc_idx: usize,
) -> Result<f32, GlbError> {
    let acc = accessors.get(acc_idx).ok_or_else(|| {
        GlbError::InvalidAccessor(format!("animation input accessor {acc_idx} out of bounds"))
    })?;
    if let Some(max_vals) = &acc.max
        && let Some(&first) = max_vals.first()
        && first.is_finite()
    {
        return Ok(first.max(0.0));
    }
    if acc.component_type != COMPONENT_FLOAT || acc.accessor_type != "SCALAR" {
        return Ok(0.0);
    }
    let Some(view_idx) = acc.buffer_view else {
        return Ok(0.0);
    };
    let view = views
        .get(view_idx)
        .ok_or_else(|| GlbError::InvalidAccessor(format!("bufferView {view_idx} out of bounds")))?;
    let slice = extract_buffer_view(bin, views, view_idx)?;
    let stride = view.byte_stride.unwrap_or(4);
    if stride < 4 {
        return Err(GlbError::InvalidAccessor(format!(
            "animation input bufferView {view_idx} stride {stride} < 4"
        )));
    }
    validate_accessor_span(
        "animation input",
        acc_idx,
        acc.count,
        acc.byte_offset,
        stride,
        4,
        slice.len(),
    )?;

    let mut max_t = 0.0_f32;
    for i in 0..acc.count {
        let start = acc.byte_offset + i * stride;
        let t = f32::from_le_bytes([
            slice[start],
            slice[start + 1],
            slice[start + 2],
            slice[start + 3],
        ]);
        if t.is_finite() && t > max_t {
            max_t = t;
        }
    }
    Ok(max_t)
}

fn extract_triangles(mode: u32, indices: &[usize]) -> Vec<[usize; 3]> {
    match mode {
        MODE_TRIANGLES => indices.as_chunks::<3>().0.to_vec(),
        MODE_TRIANGLE_STRIP => {
            if indices.len() < 3 {
                return Vec::new();
            }
            (0..indices.len() - 2)
                .map(|i| {
                    if i % 2 == 0 {
                        [indices[i], indices[i + 1], indices[i + 2]]
                    } else {
                        [indices[i + 1], indices[i], indices[i + 2]]
                    }
                })
                .collect()
        }
        MODE_TRIANGLE_FAN => {
            if indices.len() < 3 {
                return Vec::new();
            }
            (1..indices.len() - 1)
                .map(|i| [indices[0], indices[i], indices[i + 1]])
                .collect()
        }
        _ => Vec::new(),
    }
}

fn collect_root_nodes(gltf: &GltfRoot) -> Vec<usize> {
    if !gltf.scenes.is_empty() {
        let scene_idx = gltf.scene.unwrap_or(0);
        if let Some(scene) = gltf.scenes.get(scene_idx) {
            return scene.nodes.clone();
        }
    }
    let mut is_child = vec![false; gltf.nodes.len()];
    for node in &gltf.nodes {
        for &child in &node.children {
            if let Some(slot) = is_child.get_mut(child) {
                *slot = true;
            }
        }
    }
    is_child
        .iter()
        .enumerate()
        .filter_map(|(idx, &child)| (!child).then_some(idx))
        .collect()
}

fn traverse_node(
    nodes: &[GltfNode],
    node_idx: usize,
    parent_world: [f64; 16],
    depth: usize,
    stack_visited: &mut BTreeSet<usize>,
    mesh_instances: &mut Vec<(usize, [f64; 16])>,
    rotated_mesh_nodes: &mut Vec<String>,
) {
    if depth >= MAX_NODE_TRAVERSAL_DEPTH || !stack_visited.insert(node_idx) {
        return;
    }
    let Some(node) = nodes.get(node_idx) else {
        stack_visited.remove(&node_idx);
        return;
    };

    let local = node_local_matrix(node);
    let world = mat4_mul(&parent_world, &local);

    if let Some(mesh_idx) = node.mesh {
        mesh_instances.push((mesh_idx, world));
        if node_has_rotation(node) {
            rotated_mesh_nodes.push(
                node.name
                    .clone()
                    .unwrap_or_else(|| format!("node_{node_idx}")),
            );
        }
    }

    for &child in &node.children {
        traverse_node(
            nodes,
            child,
            world,
            depth + 1,
            stack_visited,
            mesh_instances,
            rotated_mesh_nodes,
        );
    }

    stack_visited.remove(&node_idx);
}

const MAT4_IDENTITY: [f64; 16] = [
    1.0, 0.0, 0.0, 0.0, //
    0.0, 1.0, 0.0, 0.0, //
    0.0, 0.0, 1.0, 0.0, //
    0.0, 0.0, 0.0, 1.0, //
];

fn node_local_matrix(node: &GltfNode) -> [f64; 16] {
    if let Some(m) = node.matrix {
        return m;
    }
    let t = node.translation.unwrap_or([0.0, 0.0, 0.0]);
    let q = node.rotation.unwrap_or([0.0, 0.0, 0.0, 1.0]);
    let s = node.scale.unwrap_or([1.0, 1.0, 1.0]);
    mat4_from_trs(t, q, s)
}

fn node_has_rotation(node: &GltfNode) -> bool {
    if let Some(q) = node.rotation
        && (q[0].abs() > 1e-6 || q[1].abs() > 1e-6 || q[2].abs() > 1e-6)
    {
        return true;
    }
    if let Some(m) = node.matrix {
        for col in 0..3 {
            let ax = [m[col * 4], m[col * 4 + 1], m[col * 4 + 2]];
            let len = (ax[0] * ax[0] + ax[1] * ax[1] + ax[2] * ax[2]).sqrt();
            let norm = if len > 1e-12 { len } else { 1.0 };
            for (row, &val) in ax.iter().enumerate() {
                let expected = if row == col { 1.0 } else { 0.0 };
                if (val / norm - expected).abs() > 1e-6 {
                    return true;
                }
            }
        }
    }
    false
}

fn mat4_from_trs(t: [f64; 3], q: [f64; 4], s: [f64; 3]) -> [f64; 16] {
    let qlen = (q[0] * q[0] + q[1] * q[1] + q[2] * q[2] + q[3] * q[3]).sqrt();
    let (x, y, z, w) = if qlen > 1e-12 {
        (q[0] / qlen, q[1] / qlen, q[2] / qlen, q[3] / qlen)
    } else {
        (0.0, 0.0, 0.0, 1.0)
    };

    let xx = x * x;
    let yy = y * y;
    let zz = z * z;
    let xy = x * y;
    let xz = x * z;
    let yz = y * z;
    let wx = w * x;
    let wy = w * y;
    let wz = w * z;

    [
        (1.0 - 2.0 * (yy + zz)) * s[0],
        (2.0 * (xy + wz)) * s[0],
        (2.0 * (xz - wy)) * s[0],
        0.0,
        (2.0 * (xy - wz)) * s[1],
        (1.0 - 2.0 * (xx + zz)) * s[1],
        (2.0 * (yz + wx)) * s[1],
        0.0,
        (2.0 * (xz + wy)) * s[2],
        (2.0 * (yz - wx)) * s[2],
        (1.0 - 2.0 * (xx + yy)) * s[2],
        0.0,
        t[0],
        t[1],
        t[2],
        1.0,
    ]
}

fn mat4_mul(a: &[f64; 16], b: &[f64; 16]) -> [f64; 16] {
    let mut out = [0.0_f64; 16];
    for col in 0..4 {
        for row in 0..4 {
            out[col * 4 + row] = a[row] * b[col * 4]
                + a[4 + row] * b[col * 4 + 1]
                + a[8 + row] * b[col * 4 + 2]
                + a[12 + row] * b[col * 4 + 3];
        }
    }
    out
}

fn mat4_transform_point(m: &[f64; 16], p: [f64; 3]) -> [f64; 3] {
    [
        m[0] * p[0] + m[4] * p[1] + m[8] * p[2] + m[12],
        m[1] * p[0] + m[5] * p[1] + m[9] * p[2] + m[13],
        m[2] * p[0] + m[6] * p[1] + m[10] * p[2] + m[14],
    ]
}

fn inspect_image_bytes(data: &[u8]) -> (String, Option<[u32; 2]>, Vec<String>) {
    // PNG
    if data.len() >= 24 && &data[0..8] == b"\x89PNG\r\n\x1a\n" {
        let w = u32::from_be_bytes([data[16], data[17], data[18], data[19]]);
        let h = u32::from_be_bytes([data[20], data[21], data[22], data[23]]);
        let mut tags = Vec::new();
        let mut offset = 8usize;
        while offset + 8 <= data.len() {
            let chunk_len = u32::from_be_bytes([
                data[offset],
                data[offset + 1],
                data[offset + 2],
                data[offset + 3],
            ]) as usize;
            let kind = &data[offset + 4..offset + 8];
            if matches!(kind, b"tEXt" | b"iTXt" | b"zTXt" | b"eXIf" | b"caBX")
                && let Ok(s) = std::str::from_utf8(kind)
            {
                tags.push(s.to_string());
            }
            let Some(next) = offset
                .checked_add(12)
                .and_then(|v| v.checked_add(chunk_len))
            else {
                break;
            };
            offset = next;
        }
        return ("image/png".to_string(), Some([w, h]), tags);
    }

    // JPEG
    if data.len() >= 4 && data[0] == 0xFF && data[1] == 0xD8 {
        let mut dims = None;
        let mut tags = Vec::new();
        let mut offset = 2usize;
        while offset + 4 <= data.len() && data[offset] == 0xFF {
            let marker = data[offset + 1];
            if marker == 0xD9 || marker == 0xDA {
                break;
            }
            let seg_len = u16::from_be_bytes([data[offset + 2], data[offset + 3]]) as usize;
            if seg_len < 2 || offset + 2 + seg_len > data.len() {
                break;
            }
            let body = &data[offset + 4..offset + 2 + seg_len];
            match marker {
                0xE1 => {
                    if body.starts_with(b"http://ns.adobe.com") {
                        tags.push("XMP".to_string());
                    } else {
                        tags.push("EXIF".to_string());
                    }
                }
                0xEB => tags.push("C2PA".to_string()),
                0xFE => tags.push("comment".to_string()),
                0xC0..=0xC2 if body.len() >= 5 => {
                    let h = u16::from_be_bytes([body[1], body[2]]) as u32;
                    let w = u16::from_be_bytes([body[3], body[4]]) as u32;
                    dims = Some([w, h]);
                }
                _ => {}
            }
            offset += 2 + seg_len;
        }
        return ("image/jpeg".to_string(), dims, tags);
    }

    // WebP
    if data.len() >= 16 && &data[0..4] == b"RIFF" && &data[8..12] == b"WEBP" {
        let dims = parse_webp_dimensions(data);
        return ("image/webp".to_string(), dims, Vec::new());
    }

    ("application/octet-stream".to_string(), None, Vec::new())
}

fn parse_webp_dimensions(data: &[u8]) -> Option<[u32; 2]> {
    if data.len() < 30 {
        return None;
    }
    match &data[12..16] {
        b"VP8X" => {
            let w = 1 + u32::from_le_bytes([data[24], data[25], data[26], 0]);
            let h = 1 + u32::from_le_bytes([data[27], data[28], data[29], 0]);
            Some([w, h])
        }
        b"VP8L" if data[20] == 0x2F => {
            let bits = u32::from_le_bytes([data[21], data[22], data[23], data[24]]);
            let w = (bits & 0x3FFF) + 1;
            let h = ((bits >> 14) & 0x3FFF) + 1;
            Some([w, h])
        }
        b"VP8 " => {
            let w = (u16::from_le_bytes([data[26], data[27]]) & 0x3FFF) as u32;
            let h = (u16::from_le_bytes([data[28], data[29]]) & 0x3FFF) as u32;
            Some([w, h])
        }
        _ => None,
    }
}

fn detect_marker_label(text: &str) -> Option<&'static str> {
    let lower = format!(" {}", text.to_ascii_lowercase());
    if lower.contains("meshy") {
        Some("meshy")
    } else if lower.contains("blender") {
        Some("blender")
    } else if lower.contains("c2pa") || lower.contains("trainedalgorithmic") {
        Some("c2pa")
    } else if lower.contains(" ai") || lower.contains("ai-") || lower.contains("generated") {
        Some("ai_generated")
    } else {
        None
    }
}

fn has_marked_extras(val: &serde_json::Value) -> bool {
    match val {
        serde_json::Value::Object(map) => {
            if let Some(extras) = map.get("extras")
                && detect_marker_label(&extras.to_string()).is_some()
            {
                return true;
            }
            map.values().any(has_marked_extras)
        }
        serde_json::Value::Array(items) => items.iter().any(has_marked_extras),
        _ => false,
    }
}

/// Union-find data structure for connected-component shell counting.
#[derive(Debug, Default)]
struct DisjointSet {
    parent: Vec<usize>,
    rank: Vec<u8>,
}

impl DisjointSet {
    fn new() -> Self {
        Self::default()
    }

    fn push(&mut self) -> usize {
        let id = self.parent.len();
        self.parent.push(id);
        self.rank.push(0);
        id
    }

    fn find(&mut self, mut x: usize) -> usize {
        while self.parent[x] != x {
            let grand = self.parent[self.parent[x]];
            self.parent[x] = grand;
            x = grand;
        }
        x
    }

    fn union(&mut self, a: usize, b: usize) {
        let ra = self.find(a);
        let rb = self.find(b);
        if ra == rb {
            return;
        }
        if self.rank[ra] < self.rank[rb] {
            self.parent[ra] = rb;
        } else if self.rank[ra] > self.rank[rb] {
            self.parent[rb] = ra;
        } else {
            self.parent[rb] = ra;
            self.rank[ra] = self.rank[ra].saturating_add(1);
        }
    }
}

/// Formats a human-readable `khovax`-inspired inspection report.
pub fn format_inspection_report(report: &GlbInspectionReport) -> String {
    let mut out = String::new();
    let title = report.file_name.as_deref().unwrap_or("<memory>.glb");
    out.push_str(&format!(
        "FILE      {title} ({:.2} MB, {} bytes)\n",
        report.file_size_bytes as f64 / 1_000_000.0,
        report.file_size_bytes
    ));
    out.push_str(&format!("SHA256    {}\n", report.sha256));
    out.push_str(&format!(
        "ASSET     glTF {}, generator: {}\n",
        report.gltf_version,
        report.generator.as_deref().unwrap_or("none")
    ));
    out.push_str(&format!(
        "MARKERS   {}\n",
        if report.generator_markers.is_empty() {
            "none".to_string()
        } else {
            report.generator_markers.join(", ")
        }
    ));
    out.push_str(&format!(
        "SCENE     {} scene(s), {} node(s), rotated mesh nodes: {}\n",
        report.scene_count,
        report.node_count,
        if report.rotated_mesh_nodes.is_empty() {
            "none".to_string()
        } else {
            report.rotated_mesh_nodes.join(", ")
        }
    ));
    out.push_str(&format!(
        "MESH      {} mesh(es), {} primitive(s), {} triangles, {} vertices, {} shell(s), normals: {}, UVs: {}\n",
        report.mesh_count,
        report.primitive_count,
        report.triangle_count,
        report.vertex_count,
        report.connected_shells,
        if report.has_normals { "yes" } else { "no" },
        if report.has_uvs { "yes" } else { "no" },
    ));
    if let Some(b) = &report.bounds {
        out.push_str(&format!(
            "BOUNDS    x {:.3}..{:.3}, y {:.3}..{:.3}, z {:.3}..{:.3} ({:.3}W x {:.3}H x {:.3}D)\n",
            b.min_xyz[0],
            b.max_xyz[0],
            b.min_xyz[1],
            b.max_xyz[1],
            b.min_xyz[2],
            b.max_xyz[2],
            b.width,
            b.height,
            b.depth
        ));
        out.push_str(&format!(
            "GROUND    min_y {:.4}, footprint radius {:.4}\n",
            b.ground_clearance, b.footprint_radius
        ));
    } else {
        out.push_str("BOUNDS    none (empty or non-finite mesh)\n");
    }

    if report.materials.is_empty() {
        out.push_str("MATERIALS none\n");
    } else {
        out.push_str(&format!("MATERIALS {}\n", report.materials.len()));
        for mat in &report.materials {
            let name = mat.name.as_deref().unwrap_or("<unnamed>");
            out.push_str(&format!(
                "  [{}] {} | alpha={} doubleSided={} baseColor=[{:.2},{:.2},{:.2},{:.2}] lum={:.3} baseTex={} refs={}\n",
                mat.index,
                name,
                mat.alpha_mode,
                mat.double_sided,
                mat.base_color_factor[0],
                mat.base_color_factor[1],
                mat.base_color_factor[2],
                mat.base_color_factor[3],
                mat.albedo_luminance,
                mat.has_base_color_texture,
                mat.referenced_by_primitives,
            ));
        }
    }

    if report.textures.is_empty() {
        out.push_str("TEXTURES  none\n");
    } else {
        out.push_str(&format!("TEXTURES  {}\n", report.textures.len()));
        for tex in &report.textures {
            let dim_str = tex
                .dimensions
                .map_or_else(|| "?".to_string(), |[w, h]| format!("{w}x{h}"));
            out.push_str(&format!(
                "  [{}] {} {} ({} bytes)\n",
                tex.index, tex.mime_type, dim_str, tex.byte_size
            ));
        }
    }

    out.push_str(&format!(
        "RIG       {} skin(s), {} joint(s)\n",
        report.skin_count, report.joint_count
    ));
    if report.animations.is_empty() {
        out.push_str("CLIPS     none\n");
    } else {
        let summary: Vec<String> = report
            .animations
            .iter()
            .map(|a| {
                format!(
                    "{} ({:.2}s, {}ch)",
                    a.name, a.duration_seconds, a.channel_count
                )
            })
            .collect();
        out.push_str(&format!("CLIPS     {}\n", summary.join(", ")));
    }

    out
}
