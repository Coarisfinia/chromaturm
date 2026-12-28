use std::collections::BTreeMap;

use serde::Deserialize;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct GltfRoot {
    #[serde(default)]
    pub(super) asset: GltfAsset,
    pub(super) scene: Option<usize>,
    #[serde(default)]
    pub(super) scenes: Vec<GltfScene>,
    #[serde(default)]
    pub(super) nodes: Vec<GltfNode>,
    #[serde(default)]
    pub(super) meshes: Vec<GltfMesh>,
    #[serde(default)]
    pub(super) materials: Vec<GltfMaterial>,
    #[serde(default)]
    pub(super) images: Vec<GltfImage>,
    #[serde(default)]
    pub(super) buffers: Vec<GltfBuffer>,
    #[serde(default)]
    pub(super) buffer_views: Vec<GltfBufferView>,
    #[serde(default)]
    pub(super) accessors: Vec<GltfAccessor>,
    #[serde(default)]
    pub(super) skins: Vec<GltfSkin>,
    #[serde(default)]
    pub(super) animations: Vec<GltfAnimation>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct GltfAsset {
    #[serde(default)]
    pub(super) version: String,
    pub(super) generator: Option<String>,
    pub(super) copyright: Option<String>,
}

#[derive(Debug, Deserialize)]
pub(super) struct GltfScene {
    #[serde(default)]
    pub(super) nodes: Vec<usize>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct GltfNode {
    pub(super) name: Option<String>,
    #[serde(default)]
    pub(super) children: Vec<usize>,
    pub(super) mesh: Option<usize>,
    pub(super) matrix: Option<[f64; 16]>,
    pub(super) translation: Option<[f64; 3]>,
    pub(super) rotation: Option<[f64; 4]>,
    pub(super) scale: Option<[f64; 3]>,
}

#[derive(Debug, Deserialize)]
pub(super) struct GltfMesh {
    #[serde(default)]
    pub(super) primitives: Vec<GltfPrimitive>,
}

#[derive(Debug, Deserialize)]
pub(super) struct GltfPrimitive {
    #[serde(default)]
    pub(super) attributes: BTreeMap<String, usize>,
    pub(super) indices: Option<usize>,
    pub(super) material: Option<usize>,
    pub(super) mode: Option<u32>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct GltfMaterial {
    pub(super) name: Option<String>,
    pub(super) alpha_mode: Option<String>,
    #[serde(default)]
    pub(super) double_sided: bool,
    pub(super) pbr_metallic_roughness: Option<GltfPbrMetallicRoughness>,
    pub(super) normal_texture: Option<serde_json::Value>,
    pub(super) emissive_texture: Option<serde_json::Value>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct GltfPbrMetallicRoughness {
    pub(super) base_color_factor: Option<[f32; 4]>,
    pub(super) metallic_factor: Option<f32>,
    pub(super) roughness_factor: Option<f32>,
    pub(super) base_color_texture: Option<serde_json::Value>,
    pub(super) metallic_roughness_texture: Option<serde_json::Value>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct GltfImage {
    pub(super) name: Option<String>,
    pub(super) uri: Option<String>,
    pub(super) mime_type: Option<String>,
    pub(super) buffer_view: Option<usize>,
}

#[derive(Debug, Deserialize)]
pub(super) struct GltfBuffer {
    pub(super) uri: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct GltfBufferView {
    #[serde(default)]
    pub(super) byte_offset: usize,
    pub(super) byte_length: usize,
    pub(super) byte_stride: Option<usize>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct GltfAccessor {
    pub(super) buffer_view: Option<usize>,
    #[serde(default)]
    pub(super) byte_offset: usize,
    pub(super) component_type: u32,
    pub(super) count: usize,
    #[serde(rename = "type")]
    pub(super) accessor_type: String,
    #[serde(default)]
    pub(super) max: Option<Vec<f32>>,
}

#[derive(Debug, Deserialize)]
pub(super) struct GltfSkin {
    #[serde(default)]
    pub(super) joints: Vec<usize>,
}

#[derive(Debug, Deserialize)]
pub(super) struct GltfAnimation {
    pub(super) name: Option<String>,
    #[serde(default)]
    pub(super) channels: Vec<serde_json::Value>,
    #[serde(default)]
    pub(super) samplers: Vec<GltfAnimationSampler>,
}

#[derive(Debug, Deserialize)]
pub(super) struct GltfAnimationSampler {
    pub(super) input: usize,
}
