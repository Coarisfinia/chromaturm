//! Workspace-wide CI guardrails: `check-assets` and `check-all` umbrella runner.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::checks::{CheckConfig, run_all_checks};
use crate::commands::{AssetsCatalog, VALID_PROVENANCES, is_ai_generator_marker};
use crate::determinism::{GuardrailReport, Violation, check_determinism, normalize_rel_path};
use crate::file_allowlist::check_files;
use crate::glb::inspect_glb_file;
use crate::supply_chain::check_supply_chain;
use crate::ui_hygiene::check_ui_hygiene;

/// Aggregated result of `chromaturm-cli check-all`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CheckAllReport {
    pub passed: bool,
    pub suites: Vec<GuardrailReport>,
}

/// Scans every `crates/slice-*/assets/` directory, verifying `assets.toml` catalog integrity,
/// SHA-256 + file size matches, provenance & license cross-checks, and all GLB quality gates.
pub fn check_assets(workspace_root: &Path) -> Result<GuardrailReport, String> {
    let crates_dir = workspace_root.join("crates");
    let entries = fs::read_dir(&crates_dir).map_err(|e| {
        format!(
            "failed to read crates directory '{}': {e}",
            crates_dir.display()
        )
    })?;

    let mut slice_dirs: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| {
            p.is_dir()
                && p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.starts_with("slice-"))
        })
        .collect();
    slice_dirs.sort();

    let mut violations = Vec::new();
    let mut files_scanned = 0usize;

    for slice_dir in slice_dirs {
        let assets_dir = slice_dir.join("assets");
        if !assets_dir.is_dir() {
            continue;
        }
        let mut glb_files: Vec<PathBuf> = fs::read_dir(&assets_dir)
            .map_err(|e| format!("failed to read '{}': {e}", assets_dir.display()))?
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| p.is_file() && p.extension().and_then(|e| e.to_str()) == Some("glb"))
            .collect();
        glb_files.sort();

        let catalog_path = assets_dir.join("assets.toml");
        if glb_files.is_empty() && !catalog_path.exists() {
            continue;
        }

        let rel_catalog = normalize_rel_path(workspace_root, &catalog_path);
        if !catalog_path.exists() {
            violations.push(Violation {
                file: rel_catalog,
                line: 0,
                rule: "missing_catalog".to_string(),
                message: format!(
                    "found {} .glb file(s) without an assets.toml catalog",
                    glb_files.len()
                ),
            });
            continue;
        }

        let raw_toml = fs::read_to_string(&catalog_path)
            .map_err(|e| format!("failed to read '{}': {e}", catalog_path.display()))?;
        let catalog: AssetsCatalog = match toml::from_str(&raw_toml) {
            Ok(c) => c,
            Err(e) => {
                violations.push(Violation {
                    file: rel_catalog,
                    line: 0,
                    rule: "invalid_catalog".to_string(),
                    message: format!("failed to parse assets.toml: {e}"),
                });
                continue;
            }
        };

        let listed_files: BTreeSet<String> = catalog
            .assets
            .values()
            .map(|entry| entry.file.clone())
            .collect();

        // 1. Every .glb on disk must be listed in assets.toml.
        for glb_path in &glb_files {
            let fname = glb_path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or_default();
            if !listed_files.contains(fname) {
                violations.push(Violation {
                    file: normalize_rel_path(workspace_root, glb_path),
                    line: 0,
                    rule: "unlisted_glb".to_string(),
                    message: format!("'{fname}' exists on disk but is not listed in assets.toml"),
                });
            }
        }

        // 2. Every entry in assets.toml must exist, match sha256/size, pass GLB gates, and have valid provenance.
        for (asset_key, entry) in &catalog.assets {
            let glb_path = assets_dir.join(&entry.file);
            let rel_glb = normalize_rel_path(workspace_root, &glb_path);
            files_scanned += 1;

            if !glb_path.is_file() {
                violations.push(Violation {
                    file: rel_catalog.clone(),
                    line: 0,
                    rule: "missing_glb".to_string(),
                    message: format!(
                        "catalog entry '{asset_key}' references missing file '{}'",
                        entry.file
                    ),
                });
                continue;
            }

            if !VALID_PROVENANCES.contains(&entry.provenance.as_str()) {
                violations.push(Violation {
                    file: rel_catalog.clone(),
                    line: 0,
                    rule: "invalid_provenance".to_string(),
                    message: format!(
                        "entry '{asset_key}' has invalid provenance '{}' (expected one of: {})",
                        entry.provenance,
                        VALID_PROVENANCES.join(", ")
                    ),
                });
            }
            if entry.license.trim().is_empty() {
                violations.push(Violation {
                    file: rel_catalog.clone(),
                    line: 0,
                    rule: "missing_license".to_string(),
                    message: format!("entry '{asset_key}' is missing a non-empty license field"),
                });
            }

            let report = match inspect_glb_file(&glb_path) {
                Ok(r) => r,
                Err(e) => {
                    violations.push(Violation {
                        file: rel_glb,
                        line: 0,
                        rule: "glb_inspect_error".to_string(),
                        message: format!("failed to inspect GLB: {e}"),
                    });
                    continue;
                }
            };

            if report.sha256 != entry.sha256 {
                violations.push(Violation {
                    file: rel_glb.clone(),
                    line: 0,
                    rule: "sha256_mismatch".to_string(),
                    message: format!(
                        "entry '{asset_key}' sha256 mismatch: catalog={}, disk={}",
                        entry.sha256, report.sha256
                    ),
                });
            }
            if report.file_size_bytes != entry.file_size_bytes {
                violations.push(Violation {
                    file: rel_glb.clone(),
                    line: 0,
                    rule: "file_size_mismatch".to_string(),
                    message: format!(
                        "entry '{asset_key}' file_size_bytes mismatch: catalog={}, disk={}",
                        entry.file_size_bytes, report.file_size_bytes
                    ),
                });
            }

            let has_ai_marker = report
                .generator_markers
                .iter()
                .any(|m| is_ai_generator_marker(m));
            if has_ai_marker && entry.provenance == "human" {
                violations.push(Violation {
                    file: rel_glb.clone(),
                    line: 0,
                    rule: "provenance_mismatch".to_string(),
                    message: format!(
                        "entry '{asset_key}' is marked provenance='human' but GLB has AI marker(s): {}",
                        report.generator_markers.join(", ")
                    ),
                });
            }

            let suite = run_all_checks(&report, &CheckConfig::default());
            for check in suite.checks.into_iter().filter(|c| !c.passed) {
                violations.push(Violation {
                    file: rel_glb.clone(),
                    line: 0,
                    rule: format!("glb_gate:{}", check.name),
                    message: check.message,
                });
            }
        }
    }

    Ok(GuardrailReport {
        name: "check-assets".to_string(),
        passed: violations.is_empty(),
        files_scanned,
        violations,
    })
}

/// Runs `check-assets`, `check-determinism`, `check-ui-hygiene`, `check-supply-chain`, and `check-files` together.
pub fn run_check_all(workspace_root: &Path) -> Result<CheckAllReport, String> {
    let suites = vec![
        check_assets(workspace_root)?,
        check_determinism(workspace_root)?,
        check_ui_hygiene(workspace_root)?,
        crate::i18n::check_i18n(workspace_root)?,
        crate::slice_lists::check_no_slice_lists(workspace_root)?,
        check_supply_chain(workspace_root)?,
        check_files(workspace_root)?,
    ];
    let passed = suites.iter().all(|s| s.passed);
    Ok(CheckAllReport { passed, suites })
}

/// Formats a single [`GuardrailReport`] for human-readable terminal output.
pub fn format_guardrail_report(report: &GuardrailReport) -> String {
    let mut out = String::new();
    let badge = if report.passed { "PASS" } else { "FAIL" };
    out.push_str(&format!(
        "[{badge}] {:<20} ({} file(s) scanned, {} violation(s))\n",
        report.name,
        report.files_scanned,
        report.violations.len()
    ));
    for v in &report.violations {
        if v.line > 0 {
            out.push_str(&format!(
                "  - {}:{} [{}] {}\n",
                v.file, v.line, v.rule, v.message
            ));
        } else {
            out.push_str(&format!("  - {} [{}] {}\n", v.file, v.rule, v.message));
        }
    }
    out
}

/// Formats a [`CheckAllReport`] for human-readable terminal output.
pub fn format_check_all(report: &CheckAllReport) -> String {
    let mut out = String::new();
    for suite in &report.suites {
        out.push_str(&format_guardrail_report(suite));
    }
    out.push_str(&format!(
        "VERDICT: {}\n",
        if report.passed { "PASS" } else { "FAIL" }
    ));
    out
}
