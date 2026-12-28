use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::path::Path;

use super::accessors::{
    extract_buffer_view, extract_triangles, parse_glb_container, read_animation_input_max,
    read_indices_accessor, read_vec3_f32_accessor,
};
use super::geometry::{
    DisjointSet, MAT4_IDENTITY, collect_root_nodes, detect_marker_label, has_marked_extras,
    inspect_image_bytes, mat4_transform_point, traverse_node,
};
use super::schema::GltfRoot;
use super::{
    AabbBounds, AnimationClipReport, GlbError, GlbInspectionReport, MODE_TRIANGLES, MaterialReport,
    TextureReport,
};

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
