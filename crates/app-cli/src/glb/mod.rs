//! Pure-Rust, zero-`unsafe` GLB 2.0 / glTF binary container parser and asset inspector.

use std::fmt;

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

mod accessors;
mod format;
mod geometry;
mod inspect;
mod schema;

pub use format::format_inspection_report;
pub use inspect::{inspect_glb_bytes, inspect_glb_file};
