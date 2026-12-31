//! Automated Zero-Exception Hard Dependency Boundary Enforcement Tests
//! (`AGENTS.md` + Architecture Review Finding 3).
//!
//! Parses the root `[workspace.dependencies]` (resolving `package = "..."` aliases)
//! and every `crates/*/Cargo.toml` in the workspace, enforcing the strict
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
//!    is permitted for headless integration tests; `core-shell`, other `slice-*`, and `app-*`
//!    remain forbidden in ALL sections.
//! 4. `crates/app-*` (`app-chromaturm`):
//!    Sole thin binary composition root wiring `core-sim` + `core-shell` + `lib-*` +
//!    WASI catalog, and hosting the single canonical E2E test.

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
    /// Target Cargo package name (resolved via member `package = "..."` or workspace alias).
    package_name: String,
    /// True if declared with `workspace = true` (or `alias.workspace = true`).
    from_workspace: bool,
    /// True if the member Cargo.toml explicitly overrode `package = "..."`.
    has_explicit_package: bool,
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

fn extract_inline_field(rhs: &str, field: &str) -> Option<String> {
    let trimmed = rhs.trim();
    let inner = trimmed.strip_prefix('{')?.strip_suffix('}')?;
    for part in inner.split(',') {
        if let Some((k, v)) = part.split_once('=')
            && k.trim() == field
        {
            return Some(v.trim().to_string());
        }
    }
    None
}

fn extract_inline_package_override(rhs: &str) -> Option<String> {
    extract_inline_field(rhs, "package").and_then(|v| unquote_toml_string(&v))
}

fn inline_has_workspace_true(rhs: &str) -> bool {
    extract_inline_field(rhs, "workspace").is_some_and(|v| v == "true")
}

/// Parses `[workspace.dependencies]` from root `Cargo.toml`, returning a map of
/// `dependency_alias -> real_package_name` (resolving `package = "..."` overrides).
fn parse_workspace_dependency_aliases(raw: &str) -> BTreeMap<String, String> {
    #[derive(PartialEq, Eq)]
    enum WsSection {
        Other,
        Deps,
        DepSub(String),
    }

    let mut aliases: BTreeMap<String, String> = BTreeMap::new();
    let mut section = WsSection::Other;

    for raw_line in raw.lines() {
        let line = strip_toml_comment(raw_line).trim();
        if line.is_empty() {
            continue;
        }
        if let Some(header) = line.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            let h = header.trim();
            if h == "workspace.dependencies" {
                section = WsSection::Deps;
            } else if let Some(alias) = h.strip_prefix("workspace.dependencies.") {
                let alias_clean =
                    unquote_toml_string(alias).unwrap_or_else(|| alias.trim().to_string());
                aliases
                    .entry(alias_clean.clone())
                    .or_insert_with(|| alias_clean.clone());
                section = WsSection::DepSub(alias_clean);
            } else {
                section = WsSection::Other;
            }
            continue;
        }

        let Some((lhs, rhs)) = line.split_once('=') else {
            continue;
        };
        let key = lhs.trim();
        let val = rhs.trim();

        match &section {
            WsSection::Deps => {
                if let Some((alias, subkey)) = key.split_once('.') {
                    let alias =
                        unquote_toml_string(alias).unwrap_or_else(|| alias.trim().to_string());
                    if subkey.trim() == "package"
                        && let Some(real_pkg) = unquote_toml_string(val)
                    {
                        aliases.insert(alias, real_pkg);
                    } else {
                        aliases.entry(alias.clone()).or_insert(alias);
                    }
                } else {
                    let alias = unquote_toml_string(key).unwrap_or_else(|| key.to_string());
                    let real_pkg =
                        extract_inline_package_override(val).unwrap_or_else(|| alias.clone());
                    aliases.insert(alias, real_pkg);
                }
            }
            WsSection::DepSub(alias) => {
                if key == "package"
                    && let Some(real_pkg) = unquote_toml_string(val)
                {
                    aliases.insert(alias.clone(), real_pkg);
                }
            }
            WsSection::Other => {}
        }
    }

    aliases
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
    let mut pending_subtable: Option<(DepKind, String, bool, bool)> = None;

    let flush_subtable = |pending: &mut Option<(DepKind, String, bool, bool)>,
                          deps: &mut Vec<DeclaredDep>| {
        if let Some((kind, name, from_workspace, has_explicit_package)) = pending.take() {
            deps.push(DeclaredDep {
                package_name: name,
                from_workspace,
                has_explicit_package,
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
                pending_subtable = Some((kind, alias.clone(), false, false));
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
                    let sub = subkey.trim();
                    let is_ws = sub == "workspace" && val == "true";
                    let (resolved, has_pkg) = if sub == "package" {
                        (unquote_toml_string(val).unwrap_or(alias), true)
                    } else {
                        (alias, false)
                    };
                    if let Some(existing) = deps
                        .iter_mut()
                        .find(|d| d.kind == *kind && d.package_name == resolved)
                    {
                        existing.from_workspace |= is_ws;
                        existing.has_explicit_package |= has_pkg;
                    } else {
                        deps.push(DeclaredDep {
                            package_name: resolved,
                            from_workspace: is_ws,
                            has_explicit_package: has_pkg,
                            kind: *kind,
                        });
                    }
                } else {
                    let alias = unquote_toml_string(key).unwrap_or_else(|| key.to_string());
                    let override_pkg = extract_inline_package_override(val);
                    let from_workspace = inline_has_workspace_true(val);
                    let has_explicit_package = override_pkg.is_some();
                    let resolved = override_pkg.unwrap_or(alias);
                    deps.push(DeclaredDep {
                        package_name: resolved,
                        from_workspace,
                        has_explicit_package,
                        kind: *kind,
                    });
                }
            }
            ActiveSection::DepSubTable { .. } => {
                if let Some((_, ref mut name, ref mut from_ws, ref mut has_pkg)) = pending_subtable
                {
                    if key == "package"
                        && let Some(override_name) = unquote_toml_string(val)
                    {
                        *name = override_name;
                        *has_pkg = true;
                    } else if key == "workspace" && val == "true" {
                        *from_ws = true;
                    }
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

fn check_workspace_boundaries(
    crates: &[CrateManifestInfo],
    workspace_aliases: &BTreeMap<String, String>,
) -> Vec<String> {
    let mut by_pkg_name: BTreeMap<&str, &CrateManifestInfo> = BTreeMap::new();
    for c in crates {
        by_pkg_name.insert(c.package_name.as_str(), c);
    }

    let mut violations = Vec::new();

    for crate_info in crates {
        for dep in &crate_info.deps {
            let resolved_pkg: &str = if dep.from_workspace && !dep.has_explicit_package {
                workspace_aliases
                    .get(&dep.package_name)
                    .map_or(dep.package_name.as_str(), String::as_str)
            } else {
                dep.package_name.as_str()
            };

            if resolved_pkg.starts_with("slice-")
                && (crate_info.layer == CrateLayer::Core
                    || (crate_info.dir_name == "app-chromaturm" && dep.kind != DepKind::Dev))
            {
                violations.push(format!(
                    "BOUNDARY VIOLATION in crates/{} {}: forbidden dependency on {resolved_pkg}",
                    crate_info.dir_name,
                    dep.kind.section_label()
                ));
                continue;
            }
            let Some(target) = by_pkg_name.get(resolved_pkg) else {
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
                CrateLayer::App
                    if crate_info.dir_name == "app-chromaturm"
                        && target.layer == CrateLayer::Slice
                        && dep.kind != DepKind::Dev =>
                {
                    Some("application must load components dynamically")
                }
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
    let root_manifest = fs::read_to_string(root.join("Cargo.toml"))
        .expect("root Cargo.toml must exist at workspace root");
    let workspace_aliases = parse_workspace_dependency_aliases(&root_manifest);
    let crates = discover_workspace_crates(&root);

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

    let violations = check_workspace_boundaries(&crates, &workspace_aliases);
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
fn boundary_checker_resolves_workspace_package_aliases_and_rejects_every_forbidden_layer_edge() {
    let ws_toml = r#"
[workspace.dependencies]
sneaky_rain = { package = "slice-acid-rain", path = "crates/slice-acid-rain" }
sneaky_app.package = "app-chromaturm"
[workspace.dependencies.sneaky_shell]
package = "chromaturm-shell"
path = "crates/core-shell"
"#;
    let aliases = parse_workspace_dependency_aliases(ws_toml);
    assert_eq!(
        aliases.get("sneaky_rain").map(String::as_str),
        Some("slice-acid-rain")
    );
    assert_eq!(
        aliases.get("sneaky_app").map(String::as_str),
        Some("app-chromaturm")
    );
    assert_eq!(
        aliases.get("sneaky_shell").map(String::as_str),
        Some("chromaturm-shell")
    );

    let lib_a = parse_cargo_toml(
        "lib-a",
        r#"
[package]
name = "lib-a"
[dependencies]
chromaturm-core.workspace = true
sneaky_rain.workspace = true
sneaky_app = { workspace = true }
"#,
    )
    .unwrap();
    let core_sim = parse_cargo_toml(
        "core-sim",
        r#"
[package]
name = "chromaturm-core"
[dependencies]
sneaky_shell.workspace = true
[dev-dependencies]
sneaky_rain.workspace = true
[build-dependencies]
sneaky_app.workspace = true
"#,
    )
    .unwrap();
    let core_shell = parse_cargo_toml(
        "core-shell",
        r#"
[package]
name = "chromaturm-shell"
[dependencies]
chromaturm-core.workspace = true
lib-a.workspace = true
[dev-dependencies]
sneaky_rain.workspace = true
[build-dependencies]
app-chromaturm = { path = "../app-chromaturm" }
"#,
    )
    .unwrap();
    let slice_a = parse_cargo_toml(
        "slice-acid-rain",
        r#"
[package]
name = "slice-acid-rain"
[dependencies]
lib-a.workspace = true
chromaturm-core.workspace = true
slice-needs.workspace = true
[dev-dependencies]
chromaturm-core.workspace = true
sneaky_shell.workspace = true
[build-dependencies]
chromaturm-core.workspace = true
sneaky_app.workspace = true
"#,
    )
    .unwrap();
    let slice_b = parse_cargo_toml(
        "slice-needs",
        r#"
[package]
name = "slice-needs"
[dev-dependencies]
chromaturm-core.workspace = true
"#,
    )
    .unwrap();
    let app = parse_cargo_toml(
        "app-chromaturm",
        r#"
[package]
name = "app-chromaturm"
[dependencies]
lib-a.workspace = true
chromaturm-core.workspace = true
chromaturm-shell.workspace = true
slice-acid-rain.workspace = true
"#,
    )
    .unwrap();

    let violations = check_workspace_boundaries(
        &[lib_a, core_sim, core_shell, slice_a, slice_b, app],
        &aliases,
    );

    // Expected 14 exact violations (valid edges like core-shell -> core-sim, slice -> core-sim [dev],
    // app -> core, slice/core -> lib-a must NOT trigger violations):
    // lib-a: core-sim, slice-acid-rain, app-chromaturm (3)
    // core-sim: core-shell, slice-acid-rain [dev], app-chromaturm [build] (3)
    // core-shell: slice-acid-rain [dev], app-chromaturm [build] (2)
    // slice-acid-rain: core-sim [normal], slice-needs [normal], core-shell [dev], core-sim [build], app-chromaturm [build] (5)
    assert_eq!(
        violations.len(),
        14,
        "got violations:\n{}",
        violations.join("\n")
    );
    assert!(
        violations
            .iter()
            .any(|v| v.contains("crates/lib-a") && v.contains("chromaturm-core"))
    );
    assert!(
        violations
            .iter()
            .any(|v| v.contains("crates/lib-a") && v.contains("slice-acid-rain"))
    );
    assert!(
        violations
            .iter()
            .any(|v| v.contains("crates/lib-a") && v.contains("app-chromaturm"))
    );
    assert!(
        violations
            .iter()
            .any(|v| v.contains("crates/core-sim") && v.contains("chromaturm-shell"))
    );
    assert!(
        violations
            .iter()
            .any(|v| v.contains("crates/core-sim") && v.contains("slice-acid-rain"))
    );
    assert!(
        violations
            .iter()
            .any(|v| v.contains("crates/core-sim") && v.contains("app-chromaturm"))
    );
    assert!(
        violations
            .iter()
            .any(|v| v.contains("crates/core-shell") && v.contains("slice-acid-rain"))
    );
    assert!(
        violations
            .iter()
            .any(|v| v.contains("crates/core-shell") && v.contains("app-chromaturm"))
    );
    assert!(
        violations
            .iter()
            .any(|v| v.contains("crates/slice-acid-rain")
                && v.contains("[dependencies]")
                && v.contains("chromaturm-core"))
    );
    assert!(
        violations
            .iter()
            .any(|v| v.contains("crates/slice-acid-rain")
                && v.contains("[dependencies]")
                && v.contains("slice-needs"))
    );
    assert!(
        violations
            .iter()
            .any(|v| v.contains("crates/slice-acid-rain")
                && v.contains("[dev-dependencies]")
                && v.contains("chromaturm-shell"))
    );
    assert!(
        violations
            .iter()
            .any(|v| v.contains("crates/slice-acid-rain")
                && v.contains("[build-dependencies]")
                && v.contains("chromaturm-core"))
    );
    assert!(
        violations
            .iter()
            .any(|v| v.contains("crates/slice-acid-rain")
                && v.contains("[build-dependencies]")
                && v.contains("app-chromaturm"))
    );
    // Valid dev-dep slice-needs -> core-sim must NOT appear as offending sources.
    assert!(
        !violations
            .iter()
            .any(|v| v.contains("in crates/slice-needs"))
    );
    assert!(
        violations
            .iter()
            .any(|v| v.contains("in crates/app-chromaturm") && v.contains("slice-acid-rain"))
    );
}
