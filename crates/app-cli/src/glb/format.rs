use super::GlbInspectionReport;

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
