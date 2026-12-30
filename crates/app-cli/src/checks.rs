//! Automated zero-slop GLB quality gates ported from `khovax/src/game-models/`.

use serde::{Deserialize, Serialize};

use crate::glb::GlbInspectionReport;

/// Configurable thresholds for GLB quality gates.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CheckConfig {
    pub min_height: f32,
    pub max_height: f32,
    pub min_width: f32,
    pub max_width: f32,
    pub min_depth: f32,
    pub max_depth: f32,
    pub ground_eps: f32,
    pub max_footprint: f32,
    pub max_tris: usize,
    pub max_texture_bytes: usize,
    pub min_albedo_luminance: f32,
    pub require_clips: Vec<String>,
    pub allow_rotated_nodes: bool,
    pub high_poly_single_mat_tris: usize,
}

impl Default for CheckConfig {
    fn default() -> Self {
        Self {
            min_height: 0.05,
            max_height: 4.0,
            min_width: 0.05,
            max_width: 4.0,
            min_depth: 0.05,
            max_depth: 4.0,
            ground_eps: 0.05,
            max_footprint: 2.0,
            max_tris: 20_000,
            max_texture_bytes: 4 * 1024 * 1024,
            min_albedo_luminance: 0.03,
            require_clips: Vec::new(),
            allow_rotated_nodes: false,
            high_poly_single_mat_tris: 2_000,
        }
    }
}

/// Outcome of a single quality gate.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckResult {
    pub name: String,
    pub passed: bool,
    pub message: String,
}

/// Aggregated result of running all quality gates on a GLB asset.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CheckSuiteReport {
    pub passed: bool,
    pub checks: Vec<CheckResult>,
}

/// Runs all zero-slop quality gates against a parsed [`GlbInspectionReport`].
pub fn run_all_checks(report: &GlbInspectionReport, config: &CheckConfig) -> CheckSuiteReport {
    let checks = vec![
        check_bounds_finite(report),
        check_dimensions(report, config),
        check_ground(report, config),
        check_footprint(report, config),
        check_triangle_budget(report, config),
        check_materials(report, config),
        check_clip_set(report, config),
        check_no_unapplied_rotation(report, config),
        check_material_differentiation(report, config),
    ];
    let passed = checks.iter().all(|c| c.passed);
    CheckSuiteReport { passed, checks }
}

/// Gate 1: Rejects empty meshes, zero-triangle meshes, or any NaN/Inf vertex coordinates.
pub fn check_bounds_finite(report: &GlbInspectionReport) -> CheckResult {
    let name = "bounds_finite".to_string();
    if report.vertex_count == 0 || report.triangle_count == 0 {
        return CheckResult {
            name,
            passed: false,
            message: format!(
                "mesh has no renderable geometry ({} vertices, {} triangles)",
                report.vertex_count, report.triangle_count
            ),
        };
    }
    if report.non_finite_vertices > 0 {
        return CheckResult {
            name,
            passed: false,
            message: format!(
                "found {} vertex position(s) with NaN/Inf coordinates",
                report.non_finite_vertices
            ),
        };
    }
    let Some(bounds) = &report.bounds else {
        return CheckResult {
            name,
            passed: false,
            message: "could not compute finite AABB bounds".to_string(),
        };
    };
    let all_finite = bounds.min_xyz.iter().all(|v| v.is_finite())
        && bounds.max_xyz.iter().all(|v| v.is_finite())
        && bounds.width.is_finite()
        && bounds.height.is_finite()
        && bounds.depth.is_finite();
    if !all_finite {
        return CheckResult {
            name,
            passed: false,
            message: "AABB bounds contain non-finite values".to_string(),
        };
    }
    CheckResult {
        name,
        passed: true,
        message: format!(
            "finite bounds ({} verts, {} tris, {} shell(s))",
            report.vertex_count, report.triangle_count, report.connected_shells
        ),
    }
}

/// Gate 2: Enforces configurable min/max width, height, and depth bounds.
pub fn check_dimensions(report: &GlbInspectionReport, config: &CheckConfig) -> CheckResult {
    let name = "dimensions".to_string();
    let Some(b) = &report.bounds else {
        return CheckResult {
            name,
            passed: false,
            message: "no bounds available to validate dimensions".to_string(),
        };
    };

    let mut failures = Vec::new();
    if b.width < config.min_width || b.width > config.max_width {
        failures.push(format!(
            "width {:.3} outside [{:.3}, {:.3}]",
            b.width, config.min_width, config.max_width
        ));
    }
    if b.height < config.min_height || b.height > config.max_height {
        failures.push(format!(
            "height {:.3} outside [{:.3}, {:.3}]",
            b.height, config.min_height, config.max_height
        ));
    }
    if b.depth < config.min_depth || b.depth > config.max_depth {
        failures.push(format!(
            "depth {:.3} outside [{:.3}, {:.3}]",
            b.depth, config.min_depth, config.max_depth
        ));
    }

    if failures.is_empty() {
        CheckResult {
            name,
            passed: true,
            message: format!(
                "{:.3}W x {:.3}H x {:.3}D within limits",
                b.width, b.height, b.depth
            ),
        }
    } else {
        CheckResult {
            name,
            passed: false,
            message: failures.join("; "),
        }
    }
}

/// Gate 3: Ensures `min_y` sits within `ground_eps` of `0.0` so assets don't float or sink.
pub fn check_ground(report: &GlbInspectionReport, config: &CheckConfig) -> CheckResult {
    let name = "ground".to_string();
    let Some(b) = &report.bounds else {
        return CheckResult {
            name,
            passed: false,
            message: "no bounds available to validate ground clearance".to_string(),
        };
    };
    let delta = b.ground_clearance.abs();
    if delta <= config.ground_eps {
        CheckResult {
            name,
            passed: true,
            message: format!(
                "min_y = {:.4} (within +/-{:.4})",
                b.ground_clearance, config.ground_eps
            ),
        }
    } else {
        let relation = if b.ground_clearance > 0.0 {
            "floats above"
        } else {
            "sinks below"
        };
        CheckResult {
            name,
            passed: false,
            message: format!(
                "model {relation} y=0: min_y = {:.4} exceeds tolerance +/-{:.4}",
                b.ground_clearance, config.ground_eps
            ),
        }
    }
}

/// Gate 4: Ensures the horizontal XZ footprint radius fits within the tile budget.
pub fn check_footprint(report: &GlbInspectionReport, config: &CheckConfig) -> CheckResult {
    let name = "footprint".to_string();
    let Some(b) = &report.bounds else {
        return CheckResult {
            name,
            passed: false,
            message: "no bounds available to validate footprint".to_string(),
        };
    };
    if b.footprint_radius <= config.max_footprint {
        CheckResult {
            name,
            passed: true,
            message: format!(
                "footprint radius {:.4} <= {:.4}",
                b.footprint_radius, config.max_footprint
            ),
        }
    } else {
        CheckResult {
            name,
            passed: false,
            message: format!(
                "footprint radius {:.4} exceeds budget {:.4}",
                b.footprint_radius, config.max_footprint
            ),
        }
    }
}

/// Gate 5: Rejects bloated triangle counts above the configured budget.
pub fn check_triangle_budget(report: &GlbInspectionReport, config: &CheckConfig) -> CheckResult {
    let name = "triangle_budget".to_string();
    if report.triangle_count <= config.max_tris {
        CheckResult {
            name,
            passed: true,
            message: format!(
                "{} triangles <= budget {}",
                report.triangle_count, config.max_tris
            ),
        }
    } else {
        CheckResult {
            name,
            passed: false,
            message: format!(
                "{} triangles exceeds budget {}",
                report.triangle_count, config.max_tris
            ),
        }
    }
}

/// Gate 6: Validates material references, rejects unreferenced materials, black-blob albedos,
/// and oversized embedded textures.
pub fn check_materials(report: &GlbInspectionReport, config: &CheckConfig) -> CheckResult {
    let name = "materials".to_string();
    let mut issues = Vec::new();

    if !report.invalid_material_refs.is_empty() {
        issues.push(format!(
            "out-of-bounds material reference(s): {:?}",
            report.invalid_material_refs
        ));
    }

    if report.materials.is_empty() && report.primitive_count > 0 {
        issues.push("mesh defines no materials".to_string());
    }

    for mat in &report.materials {
        let label = mat
            .name
            .as_deref()
            .map_or_else(|| format!("#{}", mat.index), ToOwned::to_owned);
        if mat.referenced_by_primitives == 0 {
            issues.push(format!("material '{label}' is unreferenced"));
        }
        if !mat.has_base_color_texture && mat.albedo_luminance < config.min_albedo_luminance {
            issues.push(format!(
                "material '{label}' has no baseColorTexture and dark albedo luminance {:.3} < {:.3}",
                mat.albedo_luminance, config.min_albedo_luminance
            ));
        }
    }

    for tex in &report.textures {
        if tex.byte_size > config.max_texture_bytes {
            issues.push(format!(
                "texture[{}] ({}) is {} bytes, exceeding max {} bytes",
                tex.index, tex.mime_type, tex.byte_size, config.max_texture_bytes
            ));
        }
    }

    if issues.is_empty() {
        CheckResult {
            name,
            passed: true,
            message: format!(
                "{} material(s), {} embedded texture(s) valid",
                report.materials.len(),
                report.textures.len()
            ),
        }
    } else {
        CheckResult {
            name,
            passed: false,
            message: issues.join("; "),
        }
    }
}

/// Gate 7: Verifies every required animation clip exists and has positive duration.
pub fn check_clip_set(report: &GlbInspectionReport, config: &CheckConfig) -> CheckResult {
    let name = "clip_set".to_string();
    if config.require_clips.is_empty() {
        return CheckResult {
            name,
            passed: true,
            message: format!(
                "no required clips configured ({} clip(s) present)",
                report.animations.len()
            ),
        };
    }

    let mut missing = Vec::new();
    let mut zero_duration = Vec::new();

    for req in &config.require_clips {
        match report.animations.iter().find(|clip| clip.name == *req) {
            None => missing.push(req.clone()),
            Some(clip) if clip.duration_seconds <= 0.0 => zero_duration.push(req.clone()),
            Some(_) => {}
        }
    }

    if missing.is_empty() && zero_duration.is_empty() {
        CheckResult {
            name,
            passed: true,
            message: format!(
                "all {} required clip(s) present with positive duration",
                config.require_clips.len()
            ),
        }
    } else {
        let mut parts = Vec::new();
        if !missing.is_empty() {
            parts.push(format!("missing clip(s): {}", missing.join(", ")));
        }
        if !zero_duration.is_empty() {
            parts.push(format!(
                "zero-duration clip(s): {}",
                zero_duration.join(", ")
            ));
        }
        let available: Vec<&str> = report.animations.iter().map(|c| c.name.as_str()).collect();
        parts.push(format!(
            "available: [{}]",
            if available.is_empty() {
                "none".to_string()
            } else {
                available.join(", ")
            }
        ));
        CheckResult {
            name,
            passed: false,
            message: parts.join("; "),
        }
    }
}

/// Gate 8: Rejects unapplied node rotations on mesh nodes (common export bug).
pub fn check_no_unapplied_rotation(
    report: &GlbInspectionReport,
    config: &CheckConfig,
) -> CheckResult {
    let name = "no_unapplied_rotation".to_string();
    if config.allow_rotated_nodes || report.rotated_mesh_nodes.is_empty() {
        return CheckResult {
            name,
            passed: true,
            message: if report.rotated_mesh_nodes.is_empty() {
                "no rotated mesh nodes".to_string()
            } else {
                format!(
                    "allow_rotated_nodes enabled ({} rotated node(s))",
                    report.rotated_mesh_nodes.len()
                )
            },
        };
    }
    CheckResult {
        name,
        passed: false,
        message: format!(
            "unapplied rotation on mesh node(s): {}",
            report.rotated_mesh_nodes.join(", ")
        ),
    }
}

/// Gate 9: Rejects high-poly (>2,000 tris) single-material blobs with zero metallic/roughness texture.
pub fn check_material_differentiation(
    report: &GlbInspectionReport,
    config: &CheckConfig,
) -> CheckResult {
    let name = "material_differentiation".to_string();
    let has_mr_tex = report
        .materials
        .iter()
        .any(|m| m.has_metallic_roughness_texture);
    if report.triangle_count > config.high_poly_single_mat_tris
        && report.materials.len() <= 1
        && !has_mr_tex
    {
        return CheckResult {
            name,
            passed: false,
            message: format!(
                "high-poly mesh ({} tris > {}) has {} material(s) and zero metallic/roughness texture",
                report.triangle_count,
                config.high_poly_single_mat_tris,
                report.materials.len()
            ),
        };
    }
    CheckResult {
        name,
        passed: true,
        message: format!(
            "{} tris, {} material(s), metallic_roughness_tex={has_mr_tex}",
            report.triangle_count,
            report.materials.len()
        ),
    }
}

/// Formats a human-readable quality gate summary.
pub fn format_check_suite(suite: &CheckSuiteReport) -> String {
    let mut out = String::new();
    for check in &suite.checks {
        let badge = if check.passed { "PASS" } else { "FAIL" };
        out.push_str(&format!("[{badge}] {:<16} {}\n", check.name, check.message));
    }
    out.push_str(&format!(
        "VERDICT: {}\n",
        if suite.passed { "PASS" } else { "FAIL" }
    ));
    out
}
