//! GitHub Actions workflow YAML scanner for supply-chain and hard-gate checks.
//!
//! Enforces:
//! - SHA-pinned `uses:` actions (40-hex commit SHA)
//! - Top-level read-only `permissions:` (`contents: read`, no `write` / `write-all`)
//! - Zero soft/advisory CI gate bypasses (`|| true`, `|| echo`, `continue-on-error: true`)

use std::fs;
use std::path::{Path, PathBuf};

use crate::determinism::{Violation, normalize_rel_path};

fn push_err(v: &mut Vec<Violation>, file: &str, line: usize, rule: &str, msg: String) {
    v.push(Violation {
        file: file.to_string(),
        line,
        rule: rule.to_string(),
        message: msg,
    });
}

pub(super) fn check_workflows(
    root: &Path,
    scanned: &mut usize,
    v: &mut Vec<Violation>,
) -> Result<(), String> {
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

/// Scans a GitHub Actions workflow YAML file for SHA-pinned `uses:`, read-only `permissions:`,
/// and forbidden soft-gate bypasses (`|| true`, `|| echo`, `continue-on-error: true`).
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

        if let Some(reason) = detect_soft_gate_bypass(trimmed) {
            push_err(v, rel, ln, "soft_gate_bypass", reason.into());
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

fn detect_soft_gate_bypass(trimmed: &str) -> Option<&'static str> {
    let code = strip_comment(trimmed).trim();
    if let Some(rhs) = code
        .strip_prefix("- continue-on-error:")
        .or_else(|| code.strip_prefix("continue-on-error:"))
    {
        let val = rhs.trim().trim_matches('"').trim_matches('\'');
        if val.eq_ignore_ascii_case("true") {
            return Some("continue-on-error: true is forbidden (no soft CI gates)");
        }
    }
    let mut rest = code;
    while let Some((_, after)) = rest.split_once("||") {
        let after = after.trim_start();
        if has_shell_token_prefix(after, "true") {
            return Some("`|| true` bypass is forbidden (no soft CI gates)");
        }
        if has_shell_token_prefix(after, "echo") {
            return Some("`|| echo` bypass is forbidden (no soft CI gates)");
        }
        rest = after;
    }
    None
}

fn has_shell_token_prefix(s: &str, token: &str) -> bool {
    let Some(after) = s.strip_prefix(token) else {
        return false;
    };
    after
        .bytes()
        .next()
        .is_none_or(|b| b.is_ascii_whitespace() || matches!(b, b';' | b'&' | b'|' | b')'))
}

fn strip_comment(s: &str) -> &str {
    s.split('#').next().unwrap_or(s)
}

fn is_full_sha(rev: &str) -> bool {
    rev.len() == 40 && rev.bytes().all(|b| b.is_ascii_hexdigit())
}
