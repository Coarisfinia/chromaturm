use std::collections::BTreeSet;

use super::MAX_NODE_TRAVERSAL_DEPTH;
use super::schema::{GltfNode, GltfRoot};

pub(super) fn collect_root_nodes(gltf: &GltfRoot) -> Vec<usize> {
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

pub(super) fn traverse_node(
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

pub(super) const MAT4_IDENTITY: [f64; 16] = [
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

pub(super) fn node_has_rotation(node: &GltfNode) -> bool {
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

pub(super) fn mat4_transform_point(m: &[f64; 16], p: [f64; 3]) -> [f64; 3] {
    [
        m[0] * p[0] + m[4] * p[1] + m[8] * p[2] + m[12],
        m[1] * p[0] + m[5] * p[1] + m[9] * p[2] + m[13],
        m[2] * p[0] + m[6] * p[1] + m[10] * p[2] + m[14],
    ]
}

pub(super) fn inspect_image_bytes(data: &[u8]) -> (String, Option<[u32; 2]>, Vec<String>) {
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

pub(super) fn detect_marker_label(text: &str) -> Option<&'static str> {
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

pub(super) fn has_marked_extras(val: &serde_json::Value) -> bool {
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
pub(super) struct DisjointSet {
    parent: Vec<usize>,
    rank: Vec<u8>,
}

impl DisjointSet {
    pub(super) fn new() -> Self {
        Self::default()
    }

    pub(super) fn push(&mut self) -> usize {
        let id = self.parent.len();
        self.parent.push(id);
        self.rank.push(0);
        id
    }

    pub(super) fn find(&mut self, mut x: usize) -> usize {
        while self.parent[x] != x {
            let grand = self.parent[self.parent[x]];
            self.parent[x] = grand;
            x = grand;
        }
        x
    }

    pub(super) fn union(&mut self, a: usize, b: usize) {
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
