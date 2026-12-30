//! High-level CLI command implementations (`import-asset`, `list-slices`).

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use chromaturm_core::permissions::{Capability, SliceManifest};
use serde::{Deserialize, Serialize};

use crate::checks::{CheckConfig, CheckSuiteReport, run_all_checks};
use crate::glb::{GlbInspectionReport, inspect_glb_file};

/// Strict identifier validation (`[a-zA-Z0-9_-]+`), preventing any path traversal.
pub fn validate_safe_identifier(label: &str, value: &str) -> Result<(), String> {
    if value.is_empty() {
        return Err(format!("{label} must not be empty"));
    }
    if value.len() > 128 {
        return Err(format!("{label} '{value}' exceeds maximum length 128"));
    }
    if !value
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        return Err(format!(
            "invalid {label} '{value}': only ASCII [a-zA-Z0-9_-] characters are allowed"
        ));
    }
    Ok(())
}

/// Root schema of `<slice-dir>/assets/assets.toml`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct AssetsCatalog {
    #[serde(default)]
    pub assets: BTreeMap<String, AssetCatalogEntry>,
}

/// Valid asset provenance categories enforced by `check-assets`.
pub const VALID_PROVENANCES: &[&str] = &["human", "ai-assisted", "ai-generated", "procedural"];

/// Returns `true` if a GLB inspection `generator_markers` entry indicates AI generation.
pub fn is_ai_generator_marker(marker: &str) -> bool {
    let lower = marker.to_ascii_lowercase();
    lower.contains("meshy")
        || lower.contains("c2pa")
        || lower.contains("ai_generated")
        || lower.contains("ai_marker")
        || lower.contains("tripo")
        || lower.contains("rodin")
        || lower.contains("kaedim")
        || lower.contains("luma")
}

/// Per-asset metadata persisted in `assets.toml`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AssetCatalogEntry {
    pub file: String,
    pub sha256: String,
    pub file_size_bytes: usize,
    pub triangles: usize,
    pub vertices: usize,
    pub connected_shells: usize,
    pub width: f32,
    pub height: f32,
    pub depth: f32,
    pub min_y: f32,
    pub footprint_radius: f32,
    #[serde(default)]
    pub clips: Vec<String>,
    #[serde(default)]
    pub provenance: String,
    #[serde(default)]
    pub license: String,
}

/// Parameters for `import-asset`.
#[derive(Debug, Clone)]
pub struct ImportAssetOptions {
    pub source_glb: PathBuf,
    pub slice_id: String,
    pub name: Option<String>,
    pub assets_root: Option<PathBuf>,
    pub skip_checks: bool,
    pub check_config: CheckConfig,
    pub provenance: Option<String>,
    pub license: Option<String>,
}

/// Outcome of a successful `import-asset` invocation.
#[derive(Debug, Clone, Serialize)]
pub struct ImportAssetResult {
    pub slice_id: String,
    pub asset_name: String,
    pub dest_glb: PathBuf,
    pub catalog_path: PathBuf,
    pub sha256: String,
    pub checks: Option<CheckSuiteReport>,
    pub report: GlbInspectionReport,
}

/// Validates and imports a `.glb` file into `<slice-dir>/assets/<name>.glb` and updates `assets.toml`.
pub fn import_asset(opts: &ImportAssetOptions) -> Result<ImportAssetResult, String> {
    validate_safe_identifier("slice-id", &opts.slice_id)?;

    let asset_name = match &opts.name {
        Some(n) => n.clone(),
        None => opts
            .source_glb
            .file_stem()
            .and_then(|s| s.to_str())
            .ok_or_else(|| {
                format!(
                    "could not derive asset name from '{}'",
                    opts.source_glb.display()
                )
            })?
            .to_string(),
    };
    validate_safe_identifier("asset name", &asset_name)?;

    let report = inspect_glb_file(&opts.source_glb).map_err(|e| e.to_string())?;

    let checks = if opts.skip_checks {
        None
    } else {
        let suite = run_all_checks(&report, &opts.check_config);
        if !suite.passed {
            let failed_msgs: Vec<String> = suite
                .checks
                .iter()
                .filter(|c| !c.passed)
                .map(|c| format!("{}: {}", c.name, c.message))
                .collect();
            return Err(format!(
                "GLB quality gates failed:\n  - {}",
                failed_msgs.join("\n  - ")
            ));
        }
        Some(suite)
    };

    let assets_dir = match &opts.assets_root {
        Some(root) => root.join(&opts.slice_id).join("assets"),
        None => PathBuf::from("crates").join(&opts.slice_id).join("assets"),
    };
    fs::create_dir_all(&assets_dir).map_err(|e| {
        format!(
            "failed to create assets directory '{}': {e}",
            assets_dir.display()
        )
    })?;

    let dest_file_name = format!("{asset_name}.glb");
    let dest_glb = assets_dir.join(&dest_file_name);
    let same_existing_file = dest_glb.exists()
        && fs::canonicalize(&opts.source_glb)
            .ok()
            .zip(fs::canonicalize(&dest_glb).ok())
            .is_some_and(|(src, dst)| src == dst);
    if !same_existing_file {
        fs::copy(&opts.source_glb, &dest_glb).map_err(|e| {
            format!(
                "failed to copy '{}' to '{}': {e}",
                opts.source_glb.display(),
                dest_glb.display()
            )
        })?;
    }

    let catalog_path = assets_dir.join("assets.toml");
    let mut catalog = if catalog_path.exists() {
        let raw = fs::read_to_string(&catalog_path).map_err(|e| {
            format!(
                "failed to read existing catalog '{}': {e}",
                catalog_path.display()
            )
        })?;
        toml::from_str::<AssetsCatalog>(&raw).map_err(|e| {
            format!(
                "failed to parse existing catalog '{}': {e}",
                catalog_path.display()
            )
        })?
    } else {
        AssetsCatalog::default()
    };

    let (width, height, depth, min_y, footprint_radius) = match &report.bounds {
        Some(b) => (
            b.width,
            b.height,
            b.depth,
            b.ground_clearance,
            b.footprint_radius,
        ),
        None => (0.0, 0.0, 0.0, 0.0, 0.0),
    };

    let provenance = match &opts.provenance {
        Some(p) => {
            if !VALID_PROVENANCES.contains(&p.as_str()) {
                return Err(format!(
                    "invalid provenance '{p}': expected one of {}",
                    VALID_PROVENANCES.join(", ")
                ));
            }
            p.clone()
        }
        None => {
            if report
                .generator_markers
                .iter()
                .any(|m| is_ai_generator_marker(m))
            {
                "ai-generated".to_string()
            } else {
                "human".to_string()
            }
        }
    };
    let license = opts
        .license
        .clone()
        .unwrap_or_else(|| "CC0-1.0".to_string());

    catalog.assets.insert(
        asset_name.clone(),
        AssetCatalogEntry {
            file: dest_file_name,
            sha256: report.sha256.clone(),
            file_size_bytes: report.file_size_bytes,
            triangles: report.triangle_count,
            vertices: report.vertex_count,
            connected_shells: report.connected_shells,
            width,
            height,
            depth,
            min_y,
            footprint_radius,
            clips: report.animations.iter().map(|a| a.name.clone()).collect(),
            provenance,
            license,
        },
    );

    let serialized = toml::to_string_pretty(&catalog)
        .map_err(|e| format!("failed to serialize assets.toml: {e}"))?;
    fs::write(&catalog_path, serialized)
        .map_err(|e| format!("failed to write catalog '{}': {e}", catalog_path.display()))?;

    Ok(ImportAssetResult {
        slice_id: opts.slice_id.clone(),
        asset_name,
        dest_glb,
        catalog_path,
        sha256: report.sha256.clone(),
        checks,
        report,
    })
}

/// Summary of a discovered `crates/slice-*` manifest in the workspace.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SliceSummary {
    pub dir_name: String,
    pub id: String,
    pub version: String,
    pub description: String,
    pub capabilities: Vec<String>,
    pub element_count: usize,
    pub asset_count: usize,
}

/// Scans `<workspace_root>/crates/slice-*` manifests and returns sorted slice summaries.
pub fn list_slices(workspace_root: &Path) -> Result<Vec<SliceSummary>, String> {
    let crates_dir = workspace_root.join("crates");
    let entries = fs::read_dir(&crates_dir).map_err(|e| {
        format!(
            "failed to read crates directory '{}': {e}",
            crates_dir.display()
        )
    })?;

    let mut slice_dirs: Vec<PathBuf> = entries
        .filter_map(|e| e.ok().map(|entry| entry.path()))
        .filter(|p| {
            p.is_dir()
                && p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|name| name.starts_with("slice-"))
        })
        .collect();
    slice_dirs.sort();

    let mut summaries = Vec::with_capacity(slice_dirs.len());
    for dir in slice_dirs {
        let dir_name = dir
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default()
            .to_string();
        let manifest_path = dir.join("manifest.toml");
        if !manifest_path.exists() {
            continue;
        }
        let raw = fs::read_to_string(&manifest_path)
            .map_err(|e| format!("failed to read manifest '{}': {e}", manifest_path.display()))?;
        let manifest = SliceManifest::parse_toml(&raw).map_err(|e| {
            format!(
                "failed to parse manifest '{}': {e}",
                manifest_path.display()
            )
        })?;

        let capabilities = manifest
            .capabilities
            .iter()
            .map(format_capability)
            .collect();
        let asset_count = count_slice_assets(&dir.join("assets"));

        summaries.push(SliceSummary {
            dir_name,
            id: manifest.id,
            version: manifest.version,
            description: manifest.description,
            capabilities,
            element_count: manifest.elements.len(),
            asset_count,
        });
    }

    Ok(summaries)
}

fn format_capability(cap: &Capability) -> String {
    match cap {
        Capability::FsIsolated => "fs:isolated".to_string(),
        Capability::FsRead(p) => format!("fs:read({p})"),
        Capability::FsWrite(p) => format!("fs:write({p})"),
        Capability::NetworkDomains(domains) => format!("network:domains([{}])", domains.join(",")),
        Capability::NetworkFull => "network:full".to_string(),
        Capability::HostPrivilegedEvents => "host:privileged_events".to_string(),
    }
}

fn count_slice_assets(assets_dir: &Path) -> usize {
    if !assets_dir.is_dir() {
        return 0;
    }
    let catalog_path = assets_dir.join("assets.toml");
    if let Ok(raw) = fs::read_to_string(&catalog_path)
        && let Ok(catalog) = toml::from_str::<AssetsCatalog>(&raw)
    {
        return catalog.assets.len();
    }
    fs::read_dir(assets_dir)
        .ok()
        .map(|entries| {
            entries
                .filter_map(|e| e.ok().map(|entry| entry.path()))
                .filter(|p| p.is_file() && p.extension().and_then(|e| e.to_str()) == Some("glb"))
                .count()
        })
        .unwrap_or(0)
}

/// Formats a human-readable table of workspace slices.
pub fn format_slices_table(slices: &[SliceSummary]) -> String {
    if slices.is_empty() {
        return "No slices found.\n".to_string();
    }
    let mut out = String::new();
    out.push_str(&format!(
        "{:<24} {:<10} {:<8} {:<8} {}\n",
        "SLICE ID", "VERSION", "ELEMS", "ASSETS", "CAPABILITIES"
    ));
    out.push_str(&"-".repeat(76));
    out.push('\n');
    for s in slices {
        let caps = if s.capabilities.is_empty() {
            "none".to_string()
        } else {
            s.capabilities.join(", ")
        };
        out.push_str(&format!(
            "{:<24} {:<10} {:<8} {:<8} {}\n",
            s.id, s.version, s.element_count, s.asset_count, caps
        ));
    }
    out
}
