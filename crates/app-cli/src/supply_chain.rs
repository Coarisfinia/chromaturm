//! Offline supply-chain hardening checks (`chromaturm-cli check-supply-chain`).
//!
//! Verifies SHA-pinned GitHub Actions, read-only top-level workflow permissions,
//! 7-day Cargo & Renovate release-age cooldowns, `deny.toml`, `supply-chain/`
//! `cargo-vet` configs, and workspace `Cargo.toml` dependency hygiene.

use std::fs;
use std::path::{Component, Path, PathBuf};

use crate::determinism::{GuardrailReport, Violation, normalize_rel_path};

/// Minimum required release-date cooldown in seconds (7 days).
pub const MIN_COOLDOWN_SECS: u64 = 7 * 24 * 60 * 60;

fn push_err(v: &mut Vec<Violation>, file: &str, line: usize, rule: &str, msg: String) {
    v.push(Violation {
        file: file.to_string(),
        line,
        rule: rule.to_string(),
        message: msg,
    });
}

fn read_toml(
    root: &Path,
    rel: &str,
    miss: &str,
    bad: &str,
    scanned: &mut usize,
    v: &mut Vec<Violation>,
) -> Option<toml::Value> {
    *scanned += 1;
    let Ok(raw) = fs::read_to_string(root.join(rel)) else {
        push_err(v, rel, 0, miss, format!("missing {rel}"));
        return None;
    };
    toml::from_str(&raw)
        .map_err(|e| push_err(v, rel, 0, bad, format!("invalid {rel}: {e}")))
        .ok()
}

/// Runs all offline supply-chain hardening checks against `workspace_root`.
pub fn check_supply_chain(workspace_root: &Path) -> Result<GuardrailReport, String> {
    let mut v = Vec::new();
    let mut scanned = 0usize;

    check_workflows(workspace_root, &mut scanned, &mut v)?;
    check_cargo_cooldown(workspace_root, &mut scanned, &mut v);
    check_deny_toml(workspace_root, &mut scanned, &mut v);
    check_renovate_config(workspace_root, &mut scanned, &mut v);
    for rel in ["supply-chain/config.toml", "supply-chain/audits.toml"] {
        let _ = read_toml(
            workspace_root,
            rel,
            "missing_cargo_vet_config",
            "invalid_cargo_vet_config",
            &mut scanned,
            &mut v,
        );
    }
    check_cargo_manifests(workspace_root, &mut scanned, &mut v)?;

    Ok(GuardrailReport {
        name: "check-supply-chain".to_string(),
        passed: v.is_empty(),
        files_scanned: scanned,
        violations: v,
    })
}

fn check_workflows(root: &Path, scanned: &mut usize, v: &mut Vec<Violation>) -> Result<(), String> {
    let wf_dir = root.join(".github").join("workflows");
    if !wf_dir.is_dir() {
        push_err(
            v,
            ".github/workflows",
            0,
            "missing_workflows",
            "missing .github/workflows/".into(),
        );
        return Ok(());
    }
    let mut files: Vec<PathBuf> = fs::read_dir(&wf_dir)
        .map_err(|e| format!("failed to read '{}': {e}", wf_dir.display()))?
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| {
            p.is_file() && matches!(p.extension().and_then(|e| e.to_str()), Some("yml" | "yaml"))
        })
        .collect();
    files.sort();
    if files.is_empty() {
        push_err(
            v,
            ".github/workflows",
            0,
            "missing_workflows",
            "no workflow YAML files found".into(),
        );
        return Ok(());
    }
    for path in files {
        *scanned += 1;
        let rel = normalize_rel_path(root, &path);
        let content = fs::read_to_string(&path)
            .map_err(|e| format!("failed to read '{}': {e}", path.display()))?;
        scan_workflow_yaml(&rel, &content, v);
    }
    Ok(())
}

/// Scans a GitHub Actions workflow YAML file for SHA-pinned `uses:` and read-only `permissions:`.
pub fn scan_workflow_yaml(rel: &str, content: &str, v: &mut Vec<Violation>) {
    let (mut in_perms, mut saw_perms, mut has_contents_read) = (false, false, false);

    for (idx, raw) in content.lines().enumerate() {
        let ln = idx + 1;
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let indent = raw
            .bytes()
            .take_while(|b| *b == b' ' || *b == b'\t')
            .count();

        if indent == 0 {
            in_perms = false;
            if let Some(rest) = trimmed.strip_prefix("permissions:") {
                saw_perms = true;
                let val = strip_comment(rest).trim();
                if val.is_empty() {
                    in_perms = true;
                } else if val == "write-all" {
                    push_err(
                        v,
                        rel,
                        ln,
                        "unsafe_workflow_permissions",
                        "permissions: write-all is forbidden".into(),
                    );
                } else if val != "read-all" {
                    push_err(
                        v,
                        rel,
                        ln,
                        "unsafe_workflow_permissions",
                        format!("unexpected permissions '{val}'"),
                    );
                }
            }
        } else if in_perms
            && let Some((scope, perm)) = strip_comment(trimmed).trim().split_once(':')
        {
            let (scope, perm) = (scope.trim(), perm.trim());
            if scope == "contents" && perm == "read" {
                has_contents_read = true;
            } else if perm == "write" {
                push_err(
                    v,
                    rel,
                    ln,
                    "unsafe_workflow_permissions",
                    format!("{scope}: write is forbidden"),
                );
            }
        }

        let uses = trimmed
            .strip_prefix("- uses:")
            .or_else(|| trimmed.strip_prefix("uses:"));
        if let Some(rhs) = uses {
            let spec = strip_comment(rhs)
                .trim()
                .trim_matches('"')
                .trim_matches('\'');
            if !spec.starts_with("./")
                && !spec.rsplit_once('@').is_some_and(|(_, r)| is_full_sha(r))
            {
                push_err(
                    v,
                    rel,
                    ln,
                    "unpinned_github_action",
                    format!("'{spec}' must pin a 40-hex SHA"),
                );
            }
        }
    }

    if !saw_perms || !has_contents_read {
        push_err(
            v,
            rel,
            0,
            "missing_readonly_permissions",
            "declare top-level permissions: contents: read".into(),
        );
    }
}

fn check_cargo_cooldown(root: &Path, scanned: &mut usize, v: &mut Vec<Violation>) {
    let rel = ".cargo/config.toml";
    let Some(doc) = read_toml(
        root,
        rel,
        "missing_cargo_cooldown",
        "invalid_cargo_config",
        scanned,
        v,
    ) else {
        return;
    };
    let age = doc
        .get("registry")
        .and_then(toml::Value::as_table)
        .and_then(|t| t.get("global-min-publish-age"));
    let secs = match age {
        Some(toml::Value::String(s)) => parse_duration_seconds(s),
        Some(toml::Value::Integer(n)) if *n >= 0 => Some(*n as u64),
        _ => None,
    };
    match secs {
        Some(s) if s >= MIN_COOLDOWN_SECS => {}
        Some(s) => push_err(
            v,
            rel,
            0,
            "insufficient_cargo_cooldown",
            format!("cooldown {s}s < {MIN_COOLDOWN_SECS}s"),
        ),
        None => push_err(
            v,
            rel,
            0,
            "missing_cargo_cooldown",
            "missing [registry].global-min-publish-age".into(),
        ),
    }
}

fn check_deny_toml(root: &Path, scanned: &mut usize, v: &mut Vec<Violation>) {
    let rel = "deny.toml";
    let Some(doc) = read_toml(
        root,
        rel,
        "missing_deny_toml",
        "invalid_deny_toml",
        scanned,
        v,
    ) else {
        return;
    };
    for sec in ["advisories", "bans", "sources", "licenses"] {
        if doc.get(sec).and_then(toml::Value::as_table).is_none() {
            push_err(
                v,
                rel,
                0,
                "incomplete_deny_toml",
                format!("missing [{sec}] section"),
            );
        }
    }
}

fn check_renovate_config(root: &Path, scanned: &mut usize, v: &mut Vec<Violation>) {
    let rel = ".github/renovate.json";
    *scanned += 1;
    let Ok(raw) = fs::read_to_string(root.join(rel)) else {
        push_err(
            v,
            rel,
            0,
            "missing_renovate_config",
            "missing .github/renovate.json".into(),
        );
        return;
    };
    let doc: serde_json::Value = match serde_json::from_str(&raw) {
        Ok(val) => val,
        Err(e) => {
            push_err(
                v,
                rel,
                0,
                "invalid_renovate_config",
                format!("invalid JSON: {e}"),
            );
            return;
        }
    };
    let ok = doc
        .get("minimumReleaseAge")
        .and_then(serde_json::Value::as_str)
        .and_then(parse_duration_seconds)
        .is_some_and(|s| s >= MIN_COOLDOWN_SECS);
    if !ok {
        push_err(
            v,
            rel,
            0,
            "missing_renovate_cooldown",
            "minimumReleaseAge must be >= 7 days".into(),
        );
    }
}

fn check_cargo_manifests(
    root: &Path,
    scanned: &mut usize,
    v: &mut Vec<Violation>,
) -> Result<(), String> {
    let mut manifests = Vec::new();
    let root_toml = root.join("Cargo.toml");
    if root_toml.is_file() {
        manifests.push(root_toml);
    }
    let crates_dir = root.join("crates");
    if crates_dir.is_dir() {
        let mut sub: Vec<PathBuf> = fs::read_dir(&crates_dir)
            .map_err(|e| format!("failed to read '{}': {e}", crates_dir.display()))?
            .filter_map(Result::ok)
            .map(|e| e.path().join("Cargo.toml"))
            .filter(|p| p.is_file())
            .collect();
        sub.sort();
        manifests.extend(sub);
    }

    for path in manifests {
        *scanned += 1;
        let rel = normalize_rel_path(root, &path);
        let raw = fs::read_to_string(&path)
            .map_err(|e| format!("failed to read '{}': {e}", path.display()))?;
        let doc: toml::Value = match toml::from_str(&raw) {
            Ok(val) => val,
            Err(e) => {
                push_err(
                    v,
                    &rel,
                    0,
                    "invalid_cargo_toml",
                    format!("invalid Cargo.toml: {e}"),
                );
                continue;
            }
        };
        let dir = path.parent().unwrap_or(root);
        let tables = [
            doc.get("dependencies"),
            doc.get("dev-dependencies"),
            doc.get("build-dependencies"),
            doc.get("workspace").and_then(|w| w.get("dependencies")),
        ];
        for t in tables
            .into_iter()
            .flatten()
            .filter_map(toml::Value::as_table)
        {
            inspect_deps(root, dir, &rel, t, v);
        }
        if let Some(targets) = doc.get("target").and_then(toml::Value::as_table) {
            for tval in targets.values() {
                for key in ["dependencies", "dev-dependencies", "build-dependencies"] {
                    if let Some(t) = tval.get(key).and_then(toml::Value::as_table) {
                        inspect_deps(root, dir, &rel, t, v);
                    }
                }
            }
        }
    }
    Ok(())
}

fn inspect_deps(
    root: &Path,
    dir: &Path,
    rel: &str,
    table: &toml::map::Map<String, toml::Value>,
    v: &mut Vec<Violation>,
) {
    for (name, val) in table {
        match val {
            toml::Value::String(ver) if ver.trim() == "*" => {
                push_err(
                    v,
                    rel,
                    0,
                    "wildcard_dependency",
                    format!("'{name}' uses wildcard \"*\""),
                );
            }
            toml::Value::Table(spec) => {
                if spec
                    .get("version")
                    .and_then(toml::Value::as_str)
                    .is_some_and(|s| s.trim() == "*")
                {
                    push_err(
                        v,
                        rel,
                        0,
                        "wildcard_dependency",
                        format!("'{name}' uses wildcard \"*\""),
                    );
                }
                if let Some(url) = spec.get("git").and_then(toml::Value::as_str) {
                    push_err(
                        v,
                        rel,
                        0,
                        "git_dependency_forbidden",
                        format!("'{name}' uses git '{url}'"),
                    );
                }
                if let Some(p) = spec.get("path").and_then(toml::Value::as_str)
                    && path_escapes_workspace(root, dir, p)
                {
                    push_err(
                        v,
                        rel,
                        0,
                        "external_path_dependency",
                        format!("'{name}' path '{p}' escapes root"),
                    );
                }
            }
            _ => {}
        }
    }
}

fn path_escapes_workspace(root: &Path, manifest_dir: &Path, dep_path: &str) -> bool {
    let p = Path::new(dep_path);
    if p.is_absolute() {
        return !p.starts_with(root);
    }
    let rel = manifest_dir.strip_prefix(root).unwrap_or(Path::new(""));
    let mut depth: isize = 0;
    for comp in rel.components().chain(p.components()) {
        match comp {
            Component::Normal(_) => depth += 1,
            Component::ParentDir => {
                depth -= 1;
                if depth < 0 {
                    return true;
                }
            }
            Component::CurDir => {}
            Component::RootDir | Component::Prefix(_) => return true,
        }
    }
    false
}

fn strip_comment(s: &str) -> &str {
    s.split('#').next().unwrap_or(s)
}

fn is_full_sha(rev: &str) -> bool {
    rev.len() == 40 && rev.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Parses human duration strings like `"7 days"`, `"168 hours"`, `"1 week"`, or `"604800s"`.
pub fn parse_duration_seconds(raw: &str) -> Option<u64> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let idx = trimmed
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(trimmed.len());
    let num: u64 = trimmed[..idx].parse().ok()?;
    let mult = match trimmed[idx..].trim().to_ascii_lowercase().as_str() {
        "" | "s" | "sec" | "secs" | "second" | "seconds" => 1,
        "m" | "min" | "mins" | "minute" | "minutes" => 60,
        "h" | "hr" | "hrs" | "hour" | "hours" => 3600,
        "d" | "day" | "days" => 86_400,
        "w" | "wk" | "wks" | "week" | "weeks" => 7 * 86_400,
        _ => return None,
    };
    num.checked_mul(mult)
}
