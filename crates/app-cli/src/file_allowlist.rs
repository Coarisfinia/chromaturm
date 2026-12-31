//! Strict default-deny repository file allowlist guardrail (`chromaturm-cli check-files`).
//!
//! Walks all files under `workspace_root` deterministically (skipping only `.git`,
//! `target`, and `dist`) and rejects any file not explicitly permitted by exact
//! relative path or allowed extension.

use std::fs;
use std::path::{Path, PathBuf};

use crate::determinism::{GuardrailReport, Violation, normalize_rel_path};

/// Directory names skipped during workspace traversal.
const SKIPPED_DIRS: &[&str] = &[".git", "target", "dist"];

/// Exact normalized relative paths permitted regardless of extension.
pub const ALLOWED_EXACT_PATHS: &[&str] = &[
    "LICENSE",
    "Cargo.lock",
    ".gitignore",
    ".vale.ini",
    ".harper-dictionary.txt",
    ".github/renovate.json",
];

/// Lowercase file extensions (without leading dot) permitted anywhere in the workspace.
pub const ALLOWED_EXTENSIONS: &[&str] = &[
    "rs", "toml", "wit", "wgsl", "md", "yml", "png", "glb", "bin", "txt",
];

/// Runs the strict default-deny file allowlist scan over `workspace_root`.
pub fn check_files(workspace_root: &Path) -> Result<GuardrailReport, String> {
    if !workspace_root.is_dir() {
        return Err(format!(
            "workspace root '{}' is not a directory",
            workspace_root.display()
        ));
    }

    let mut violations = Vec::new();
    let mut files_scanned = 0usize;
    let mut files = Vec::new();
    let mut symlinks = Vec::new();

    walk_workspace(workspace_root, workspace_root, &mut files, &mut symlinks)?;
    files.sort();
    symlinks.sort();

    for path in &symlinks {
        let rel = normalize_rel_path(workspace_root, path);
        files_scanned += 1;
        violations.push(Violation {
            file: rel,
            line: 0,
            rule: "disallowed_symlink".to_string(),
            message: "symbolic links are not permitted in the workspace".to_string(),
        });
    }

    for path in &files {
        let rel = normalize_rel_path(workspace_root, path);
        files_scanned += 1;
        if let Some(violation) = validate_relative_path(&rel) {
            violations.push(violation);
        }
    }

    violations.sort_by(|a, b| a.file.cmp(&b.file).then_with(|| a.rule.cmp(&b.rule)));

    Ok(GuardrailReport {
        name: "check-files".to_string(),
        passed: violations.is_empty(),
        files_scanned,
        violations,
    })
}

/// Validates a normalized forward-slash relative path against the strict allowlist.
/// Returns `None` when allowed, or `Some(Violation)` when disallowed.
pub fn validate_relative_path(rel_path: &str) -> Option<Violation> {
    if ALLOWED_EXACT_PATHS.contains(&rel_path) {
        return None;
    }

    let file_name = rel_path.rsplit('/').next().unwrap_or(rel_path);
    if file_name.starts_with('.') {
        return Some(Violation {
            file: rel_path.to_string(),
            line: 0,
            rule: "disallowed_extensionless_file".to_string(),
            message: format!(
                "dotfile '{file_name}' is banned by the strict allowlist (allowed exact paths: {})",
                ALLOWED_EXACT_PATHS.join(", ")
            ),
        });
    }

    let ext = Path::new(file_name)
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase);

    match ext {
        Some(ref e) if !e.is_empty() && ALLOWED_EXTENSIONS.contains(&e.as_str()) => None,
        Some(ref e) if !e.is_empty() => Some(Violation {
            file: rel_path.to_string(),
            line: 0,
            rule: "disallowed_file_extension".to_string(),
            message: format!(
                "file extension '.{e}' is banned by the strict allowlist (allowed extensions: {}; or exact paths: {})",
                format_allowed_extensions(),
                ALLOWED_EXACT_PATHS.join(", ")
            ),
        }),
        _ => Some(Violation {
            file: rel_path.to_string(),
            line: 0,
            rule: "disallowed_extensionless_file".to_string(),
            message: format!(
                "extensionless or dotfile '{file_name}' is banned by the strict allowlist (allowed exact paths: {})",
                ALLOWED_EXACT_PATHS.join(", ")
            ),
        }),
    }
}

fn format_allowed_extensions() -> String {
    ALLOWED_EXTENSIONS
        .iter()
        .map(|ext| format!(".{ext}"))
        .collect::<Vec<_>>()
        .join(", ")
}

pub(crate) fn walk_workspace(
    root: &Path,
    dir: &Path,
    files: &mut Vec<PathBuf>,
    symlinks: &mut Vec<PathBuf>,
) -> Result<(), String> {
    let entries = fs::read_dir(dir)
        .map_err(|e| format!("failed to read directory '{}': {e}", dir.display()))?;

    let mut children = Vec::new();
    for entry in entries {
        let entry =
            entry.map_err(|e| format!("failed to read entry in '{}': {e}", dir.display()))?;
        children.push(entry);
    }
    children.sort_by_key(|e| e.file_name());

    let is_root = dir == root;
    for entry in children {
        let name = entry.file_name();
        let name_str = name.to_str();
        let ft = entry
            .file_type()
            .map_err(|e| format!("failed to inspect '{}': {e}", entry.path().display()))?;

        if ft.is_dir() {
            if is_root && name_str.is_some_and(|n| SKIPPED_DIRS.contains(&n)) {
                continue;
            }
            walk_workspace(root, &entry.path(), files, symlinks)?;
        } else if ft.is_symlink() {
            symlinks.push(entry.path());
        } else if ft.is_file() {
            // Git worktrees place a `.git` file at the workspace root pointing to the gitdir.
            if is_root && name_str == Some(".git") {
                continue;
            }
            files.push(entry.path());
        }
    }

    Ok(())
}

#[cfg(test)]
#[path = "file_allowlist_tests.rs"]
mod tests;
