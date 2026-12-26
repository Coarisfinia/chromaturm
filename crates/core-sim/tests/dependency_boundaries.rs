//! Automated Zero-Exception Hard Dependency Boundary Enforcement Tests
//! (`AGENTS.md` + Architecture Review Finding 3).
//!
//! Parses every `crates/*/Cargo.toml` in the workspace and enforces the strict
//! `lib-*` / `core-*` / `slice-*` / `app-*` layering rules:
//! 1. `crates/lib-*` (`lib-slice-sdk`, `lib-render-desc`, `lib-crypto`):
//!    May NEVER import `core-*`, `slice-*`, or `app-*` (only other `lib-*` if needed).
//! 2. `crates/core-*` (`core-sim`, `core-shell`):
//!    May NEVER import ANY `slice-*` or `app-*` crate (not in `[dependencies]`,
//!    `[build-dependencies]`, or `[dev-dependencies]`), MAY import `lib-*`.
//!    Additionally, `core-sim` may NEVER import `core-shell`.
//! 3. `crates/slice-*`:
//!    May NEVER import `core-*`, `app-*`, or another `slice-*` in `[dependencies]` or
//!    `[build-dependencies]`, MAY import `lib-*`. Dev-dep on `core-sim` (`chromaturm-core`)
//!    is permitted for headless integration tests; `core-shell` and `app-*` remain forbidden.
//! 4. `crates/app-*` (`app-chromaturm`):
//!    Sole thin binary composition root wiring `core-sim` + `core-shell` + `lib-*` +
//!    dev slice catalog, and hosting the single canonical E2E test.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CrateLayer {
    Lib,
    Core,
    Slice,
    App,
}

impl CrateLayer {
    fn from_dir_name(dir_name: &str) -> Result<Self, String> {
        if dir_name.starts_with("lib-") {
            Ok(Self::Lib)
        } else if dir_name.starts_with("core-") {
            Ok(Self::Core)
        } else if dir_name.starts_with("slice-") {
            Ok(Self::Slice)
        } else if dir_name.starts_with("app-") {
            Ok(Self::App)
        } else {
            Err(format!(
                "crate directory 'crates/{dir_name}' violates workspace naming convention \
                 (must start with 'lib-', 'core-', 'slice-', or 'app-')"
            ))
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DepKind {
    Normal,
    Dev,
    Build,
}

impl DepKind {
    const fn section_label(self) -> &'static str {
        match self {
            Self::Normal => "[dependencies]",
            Self::Dev => "[dev-dependencies]",
            Self::Build => "[build-dependencies]",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct DeclaredDep {
    /// Target Cargo package name (resolved via `package = "..."` if renamed, else key name).
    package_name: String,
    kind: DepKind,
}

#[derive(Debug, Clone)]
struct CrateManifestInfo {
    dir_name: String,
    package_name: String,
    layer: CrateLayer,
    deps: Vec<DeclaredDep>,
}

fn workspace_root() -> PathBuf {
    // crates/core-sim -> crates -> workspace root
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("core-sim must live at <workspace>/crates/core-sim")
        .to_path_buf()
}

fn strip_toml_comment(line: &str) -> &str {
    let mut in_double = false;
    let mut in_single = false;
    let mut escaped = false;

    for (idx, ch) in line.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        if in_double {
            if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_double = false;
            }
            continue;
        }
        if in_single {
            if ch == '\'' {
                in_single = false;
            }
            continue;
        }
        match ch {
            '"' => in_double = true,
            '\'' => in_single = true,
            '#' => return &line[..idx],
            _ => {}
        }
    }
    line
}

fn unquote_toml_string(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if let Some(inner) = trimmed.strip_prefix('"').and_then(|s| s.strip_suffix('"')) {
        return Some(inner.to_string());
    }
    if let Some(inner) = trimmed
        .strip_prefix('\'')
        .and_then(|s| s.strip_suffix('\''))
    {
        return Some(inner.to_string());
    }
    None
}

fn extract_inline_package_override(rhs: &str) -> Option<String> {
    let trimmed = rhs.trim();
    let inner = trimmed.strip_prefix('{')?.strip_suffix('}')?;
    for part in inner.split(',') {
        if let Some((k, v)) = part.split_once('=')
            && k.trim() == "package"
        {
            return unquote_toml_string(v);
        }
    }
    None
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum ActiveSection {
    None,
    Package,
    DepTable(DepKind),
    DepSubTable { kind: DepKind, alias: String },
}

fn classify_header(header: &str) -> ActiveSection {
    let h = header.trim();
    if h == "package" {
        return ActiveSection::Package;
    }

    let after_target = if let Some(rest) = h.strip_prefix("target.") {
        if let Some(quoted_rest) = rest.strip_prefix('\'') {
            let Some((_, after_q)) = quoted_rest.split_once('\'') else {
                return ActiveSection::None;
            };
            after_q.strip_prefix('.').unwrap_or("")
        } else if let Some(quoted_rest) = rest.strip_prefix('"') {
            let Some((_, after_q)) = quoted_rest.split_once('"') else {
                return ActiveSection::None;
            };
            after_q.strip_prefix('.').unwrap_or("")
        } else {
            rest.split_once('.').map_or("", |(_, after)| after)
        }
    } else {
        h
    };

    for (prefix, kind) in [
        ("dependencies", DepKind::Normal),
        ("dev-dependencies", DepKind::Dev),
        ("build-dependencies", DepKind::Build),
    ] {
        if after_target == prefix {
            return ActiveSection::DepTable(kind);
        }
        if let Some(alias) = after_target.strip_prefix(&format!("{prefix}.")) {
            let alias_clean =
                unquote_toml_string(alias).unwrap_or_else(|| alias.trim().to_string());
            if !alias_clean.is_empty() {
                return ActiveSection::DepSubTable {
                    kind,
                    alias: alias_clean,
                };
            }
        }
    }

    ActiveSection::None
}

fn parse_cargo_toml(dir_name: &str, raw: &str) -> Result<CrateManifestInfo, String> {
    let layer = CrateLayer::from_dir_name(dir_name)?;
    let mut package_name: Option<String> = None;
    let mut deps: Vec<DeclaredDep> = Vec::new();
    let mut section = ActiveSection::None;
    let mut pending_subtable: Option<(DepKind, String)> = None;

    let flush_subtable = |pending: &mut Option<(DepKind, String)>, deps: &mut Vec<DeclaredDep>| {
        if let Some((kind, name)) = pending.take() {
            deps.push(DeclaredDep {
                package_name: name,
                kind,
            });
        }
    };

    for raw_line in raw.lines() {
        let line = strip_toml_comment(raw_line).trim();
        if line.is_empty() {
            continue;
        }

        if let Some(header) = line.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            if header.starts_with('[') && header.ends_with(']') {
                flush_subtable(&mut pending_subtable, &mut deps);
                section = ActiveSection::None;
                continue;
            }
            flush_subtable(&mut pending_subtable, &mut deps);
            section = classify_header(header);
            if let ActiveSection::DepSubTable { kind, ref alias } = section {
                pending_subtable = Some((kind, alias.clone()));
            }
            continue;
        }

        let Some((lhs, rhs)) = line.split_once('=') else {
            continue;
        };
        let key = lhs.trim();
        let val = rhs.trim();

        match &section {
            ActiveSection::Package => {
                if key == "name" {
                    package_name = unquote_toml_string(val);
                }
            }
            ActiveSection::DepTable(kind) => {
                if let Some((alias, subkey)) = key.split_once('.') {
                    let alias =
                        unquote_toml_string(alias).unwrap_or_else(|| alias.trim().to_string());
                    let resolved = if subkey.trim() == "package" {
                        unquote_toml_string(val).unwrap_or(alias)
                    } else {
                        alias
                    };
                    if !deps
                        .iter()
                        .any(|d| d.kind == *kind && d.package_name == resolved)
                    {
                        deps.push(DeclaredDep {
                            package_name: resolved,
                            kind: *kind,
                        });
                    }
                } else {
                    let alias = unquote_toml_string(key).unwrap_or_else(|| key.to_string());
                    let resolved = extract_inline_package_override(val).unwrap_or(alias);
                    deps.push(DeclaredDep {
                        package_name: resolved,
                        kind: *kind,
                    });
                }
            }
            ActiveSection::DepSubTable { .. } => {
                if key == "package"
                    && let Some(override_name) = unquote_toml_string(val)
                    && let Some((_, ref mut name)) = pending_subtable
                {
                    *name = override_name;
                }
            }
            ActiveSection::None => {}
        }
    }

    flush_subtable(&mut pending_subtable, &mut deps);

    let package_name = package_name.ok_or_else(|| {
        format!("crates/{dir_name}/Cargo.toml is missing [package] name = \"...\"")
    })?;

    Ok(CrateManifestInfo {
        dir_name: dir_name.to_string(),
        package_name,
        layer,
        deps,
    })
}

fn check_workspace_boundaries(crates: &[CrateManifestInfo]) -> Vec<String> {
    let mut by_pkg_name: BTreeMap<&str, &CrateManifestInfo> = BTreeMap::new();
    for c in crates {
        by_pkg_name.insert(c.package_name.as_str(), c);
    }

    let mut violations = Vec::new();

    for crate_info in crates {
        for dep in &crate_info.deps {
            let Some(target) = by_pkg_name.get(dep.package_name.as_str()) else {
                continue;
            };

            let forbidden_reason: Option<&'static str> = match crate_info.layer {
                CrateLayer::Lib => match target.layer {
                    CrateLayer::Lib => None,
                    CrateLayer::Core => {
                        Some("shared `lib-*` crates may NEVER import `core-*` crates")
                    }
                    CrateLayer::Slice => {
                        Some("shared `lib-*` crates may NEVER import `slice-*` crates")
                    }
                    CrateLayer::App => {
                        Some("shared `lib-*` crates may NEVER import `app-*` crates")
                    }
                },
                CrateLayer::Core => match target.layer {
                    CrateLayer::Slice => Some(
                        "`core-*` crates may NEVER import ANY `slice-*` crate (in any dependency section)",
                    ),
                    CrateLayer::App => Some("`core-*` crates may NEVER import `app-*` crates"),
                    CrateLayer::Core
                        if crate_info.dir_name == "core-sim" && target.dir_name == "core-shell" =>
                    {
                        Some("headless `core-sim` may NEVER import `core-shell`")
                    }
                    CrateLayer::Lib | CrateLayer::Core => None,
                },
                CrateLayer::Slice => match target.layer {
                    CrateLayer::Lib => None,
                    CrateLayer::App => Some("`slice-*` crates may NEVER import `app-*` crates"),
                    CrateLayer::Slice => Some(
                        "`slice-*` crates may NEVER directly import another `slice-*` crate; use Tier 4 typed contracts or shared `lib-*` descriptors",
                    ),
                    CrateLayer::Core => {
                        if target.dir_name == "core-sim" && dep.kind == DepKind::Dev {
                            // Headless integration tests in slices may dev-depend on core-sim.
                            None
                        } else if target.dir_name == "core-sim" {
                            Some(
                                "`slice-*` crates may NEVER import `core-sim` in [dependencies] or [build-dependencies] (only [dev-dependencies] is permitted)",
                            )
                        } else {
                            Some(
                                "`slice-*` crates may NEVER import `core-shell` or other `core-*` crates",
                            )
                        }
                    }
                },
                CrateLayer::App => None,
            };

            if let Some(reason) = forbidden_reason {
                violations.push(format!(
                    "BOUNDARY VIOLATION in crates/{} (`{}`) {}: forbidden dependency on `{}` (crates/{}): {}",
                    crate_info.dir_name,
                    crate_info.package_name,
                    dep.kind.section_label(),
                    target.package_name,
                    target.dir_name,
                    reason,
                ));
            }
        }
    }

    violations
}

fn discover_workspace_crates(root: &Path) -> Vec<CrateManifestInfo> {
    let crates_dir = root.join("crates");
    let mut entries: Vec<PathBuf> = fs::read_dir(&crates_dir)
        .unwrap_or_else(|e| panic!("failed to read {}: {e}", crates_dir.display()))
        .filter_map(|e| e.ok().map(|entry| entry.path()))
        .filter(|p| p.is_dir())
        .collect();
    entries.sort();

    let mut parsed = Vec::new();
    for dir in entries {
        let dir_name = dir
            .file_name()
            .and_then(|n| n.to_str())
            .expect("valid UTF-8 crate directory name");
        let manifest_path = dir.join("Cargo.toml");
        if !manifest_path.exists() {
            continue;
        }
        let raw = fs::read_to_string(&manifest_path)
            .unwrap_or_else(|e| panic!("failed to read {}: {e}", manifest_path.display()));
        let info = parse_cargo_toml(dir_name, &raw)
            .unwrap_or_else(|e| panic!("manifest parse error: {e}"));
        parsed.push(info);
    }
    parsed
}

#[test]
fn workspace_enforces_hard_layering_dependency_boundaries() {
    let root = workspace_root();
    let crates = discover_workspace_crates(&root);

    // Confirm all expected architectural layers and core/lib/app crates are present.
    assert!(
        crates.iter().any(|c| c.dir_name == "lib-slice-sdk"),
        "expected `crates/lib-slice-sdk`"
    );
    assert!(
        crates.iter().any(|c| c.dir_name == "lib-render-desc"),
        "expected `crates/lib-render-desc`"
    );
    assert!(
        crates.iter().any(|c| c.dir_name == "lib-crypto"),
        "expected `crates/lib-crypto`"
    );
    assert!(
        crates.iter().any(|c| c.dir_name == "core-sim"),
        "expected `crates/core-sim`"
    );
    assert!(
        crates.iter().any(|c| c.dir_name == "core-shell"),
        "expected `crates/core-shell`"
    );
    assert!(
        crates.iter().any(|c| c.layer == CrateLayer::Slice),
        "expected at least one `crates/slice-*` vertical slice"
    );
    assert!(
        crates.iter().any(|c| c.dir_name == "app-chromaturm"),
        "expected `crates/app-chromaturm` composition root"
    );

    let violations = check_workspace_boundaries(&crates);
    assert!(
        violations.is_empty(),
        "Hard dependency boundary violations detected:\n  - {}",
        violations.join("\n  - ")
    );
}

#[test]
fn workspace_maintains_strictly_one_canonical_e2e_test_in_app_root() {
    let root = workspace_root();
    let crates_dir = root.join("crates");
    let mut e2e_files = Vec::new();

    for entry in fs::read_dir(&crates_dir).expect("read crates/") {
        let path = entry.expect("dir entry").path();
        let tests_dir = path.join("tests");
        if !tests_dir.is_dir() {
            continue;
        }
        for test_entry in fs::read_dir(&tests_dir).expect("read tests/") {
            let test_path = test_entry.expect("test entry").path();
            if let Some(name) = test_path.file_name().and_then(|n| n.to_str())
                && name.contains("e2e")
            {
                e2e_files.push(
                    test_path
                        .strip_prefix(&root)
                        .unwrap_or(&test_path)
                        .to_path_buf(),
                );
            }
        }
    }

    e2e_files.sort();
    assert_eq!(
        e2e_files,
        vec![PathBuf::from(
            "crates/app-chromaturm/tests/e2e_user_journey.rs"
        )],
        "AGENTS.md requires strictly ONE canonical E2E test located at crates/app-chromaturm/tests/e2e_user_journey.rs"
    );
}

#[test]
fn boundary_checker_rejects_every_forbidden_layer_edge() {
    let lib_bad = parse_cargo_toml(
        "lib-bad",
        r#"
[package]
name = "lib-bad"
[dependencies]
chromaturm-core.workspace = true
"#,
    )
    .unwrap();
    let core_sim = parse_cargo_toml(
        "core-sim",
        r#"
[package]
name = "chromaturm-core"
"#,
    )
    .unwrap();
    let core_shell_bad = parse_cargo_toml(
        "core-shell",
        r#"
[package]
name = "chromaturm-shell"
[dev-dependencies]
sneaky = { package = "slice-acid-rain", path = "../slice-acid-rain" }
"#,
    )
    .unwrap();
    let slice_bad = parse_cargo_toml(
        "slice-acid-rain",
        r#"
[package]
name = "slice-acid-rain"
[dependencies]
chromaturm-core.workspace = true
"#,
    )
    .unwrap();

    let violations = check_workspace_boundaries(&[lib_bad, core_sim, core_shell_bad, slice_bad]);
    assert_eq!(violations.len(), 3, "got violations: {violations:?}");
    assert!(
        violations
            .iter()
            .any(|v| v.contains("crates/lib-bad") && v.contains("chromaturm-core"))
    );
    assert!(
        violations
            .iter()
            .any(|v| v.contains("crates/core-shell") && v.contains("slice-acid-rain"))
    );
    assert!(
        violations
            .iter()
            .any(|v| v.contains("crates/slice-acid-rain") && v.contains("chromaturm-core"))
    );
}
