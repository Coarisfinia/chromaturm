//! Static pure-Rust determinism & lint-suppression scanner (`check-determinism`).
//!
//! Scans `crates/core-sim/src/**/*.rs`, `crates/slice-*/src/**/*.rs`, and
//! `crates/lib-*/src/**/*.rs` (excluding `*_tests.rs` and `tests.rs`) for:
//! - Banned nondeterministic collections (`HashMap`, `HashSet`)
//! - Banned wall-clock / OS entropy APIs (`SystemTime::now`, `rand::thread_rng`, `OsRng`, `fastrand`)
//! - Banned `std::time::Instant` / `Instant::now` outside allowlisted `core-sim` profiling/autosave files
//! - `#[allow(...)]` attributes without an adjacent `// allow-reason:` comment

use std::fs;
use std::path::{Path, PathBuf};

use serde::Serialize;

/// Allowlisted `core-sim` relative paths permitted to measure wall-clock elapsed time
/// exclusively for non-simulation telemetry, autosave metrics, or Wasmtime execution timing.
const INSTANT_ALLOWLIST: &[&str] = &[
    "crates/core-sim/src/simulation/tick.rs",
    "crates/core-sim/src/save/autosave.rs",
    "crates/core-sim/src/wasm_host/engine.rs",
];

/// A single guardrail violation with file path, 1-based line number, rule ID, and message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Violation {
    pub file: String,
    pub line: usize,
    pub rule: String,
    pub message: String,
}

/// Summary report for a workspace guardrail scan.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct GuardrailReport {
    pub name: String,
    pub passed: bool,
    pub files_scanned: usize,
    pub violations: Vec<Violation>,
}

/// Runs the static determinism scan across `core-sim`, `slice-*`, and `lib-*`.
pub fn check_determinism(workspace_root: &Path) -> Result<GuardrailReport, String> {
    let files = collect_determinism_files(workspace_root)?;
    let mut violations = Vec::new();

    for path in &files {
        let rel = normalize_rel_path(workspace_root, path);
        let source = fs::read_to_string(path)
            .map_err(|e| format!("failed to read '{}': {e}", path.display()))?;
        scan_determinism_source(&rel, &source, &mut violations);
    }

    Ok(GuardrailReport {
        name: "check-determinism".to_string(),
        passed: violations.is_empty(),
        files_scanned: files.len(),
        violations,
    })
}

/// Scans a single Rust source string for determinism and `#[allow(...)]` violations.
pub fn scan_determinism_source(rel_path: &str, source: &str, out: &mut Vec<Violation>) {
    let raw_lines: Vec<&str> = source.lines().collect();
    let code_lines = strip_comments_and_strings(source);
    let instant_allowed = INSTANT_ALLOWLIST.contains(&rel_path);

    let mut in_cfg_test = false;
    let mut cfg_test_brace_depth: i32 = 0;

    for (idx, code_line) in code_lines.iter().enumerate() {
        let line_no = idx + 1;
        let trimmed = code_line.trim();

        // Skip inline `#[cfg(test)] mod ... { ... }` blocks if present.
        if !in_cfg_test && trimmed.starts_with("#[cfg(test)]") {
            let next_trimmed = code_lines.get(idx + 1).map_or("", |l| l.trim());
            if next_trimmed.starts_with("mod ") && next_trimmed.contains('{') {
                in_cfg_test = true;
                cfg_test_brace_depth = 0;
                continue;
            }
        }
        if in_cfg_test {
            for ch in code_line.chars() {
                if ch == '{' {
                    cfg_test_brace_depth += 1;
                } else if ch == '}' {
                    cfg_test_brace_depth -= 1;
                    if cfg_test_brace_depth <= 0 {
                        in_cfg_test = false;
                    }
                }
            }
            continue;
        }

        if contains_ident(code_line, "HashMap") {
            out.push(Violation {
                file: rel_path.to_string(),
                line: line_no,
                rule: "no_hashmap".to_string(),
                message: "HashMap is banned in deterministic crates; use BTreeMap".to_string(),
            });
        }
        if contains_ident(code_line, "HashSet") {
            out.push(Violation {
                file: rel_path.to_string(),
                line: line_no,
                rule: "no_hashset".to_string(),
                message: "HashSet is banned in deterministic crates; use BTreeSet".to_string(),
            });
        }
        if code_line.contains("SystemTime::now") {
            out.push(Violation {
                file: rel_path.to_string(),
                line: line_no,
                rule: "no_system_time".to_string(),
                message: "SystemTime::now is banned in deterministic crates".to_string(),
            });
        }
        if code_line.contains("rand::thread_rng") || contains_ident(code_line, "thread_rng") {
            out.push(Violation {
                file: rel_path.to_string(),
                line: line_no,
                rule: "no_thread_rng".to_string(),
                message: "rand::thread_rng is banned; use deterministic seeded PRNG".to_string(),
            });
        }
        if contains_ident(code_line, "OsRng") {
            out.push(Violation {
                file: rel_path.to_string(),
                line: line_no,
                rule: "no_os_rng".to_string(),
                message: "OsRng is banned in deterministic crates".to_string(),
            });
        }
        if contains_ident(code_line, "fastrand") {
            out.push(Violation {
                file: rel_path.to_string(),
                line: line_no,
                rule: "no_fastrand".to_string(),
                message: "fastrand is banned in deterministic crates".to_string(),
            });
        }
        if !instant_allowed
            && (code_line.contains("std::time::Instant") || contains_ident(code_line, "Instant"))
        {
            out.push(Violation {
                file: rel_path.to_string(),
                line: line_no,
                rule: "no_instant".to_string(),
                message: "std::time::Instant is banned outside allowlisted core-sim profiling/autosave files".to_string(),
            });
        }
        if code_line.contains("#[allow(") && !has_adjacent_allow_reason(&raw_lines, idx) {
            out.push(Violation {
                file: rel_path.to_string(),
                line: line_no,
                rule: "allow_requires_reason".to_string(),
                message: "#[allow(...)] requires an adjacent `// allow-reason:` comment"
                    .to_string(),
            });
        }
    }
}

fn has_adjacent_allow_reason(raw_lines: &[&str], attr_idx: usize) -> bool {
    if raw_lines
        .get(attr_idx)
        .is_some_and(|l| l.contains("// allow-reason:"))
    {
        return true;
    }
    let mut cur = attr_idx;
    while cur > 0 {
        cur -= 1;
        let trimmed = raw_lines[cur].trim();
        if trimmed.contains("// allow-reason:") {
            return true;
        }
        if trimmed.starts_with("//") || trimmed.starts_with("#[") {
            continue;
        }
        break;
    }
    false
}

/// Checks if `ident` appears as a whole Rust identifier in `line`.
pub(crate) fn contains_ident(line: &str, ident: &str) -> bool {
    let bytes = line.as_bytes();
    let needle = ident.as_bytes();
    if needle.is_empty() || bytes.len() < needle.len() {
        return false;
    }
    let mut start = 0;
    while let Some(pos) = line[start..].find(ident) {
        let abs = start + pos;
        let end = abs + needle.len();
        let left_ok = abs == 0 || !is_ident_char(bytes[abs - 1]);
        let right_ok = end == bytes.len() || !is_ident_char(bytes[end]);
        if left_ok && right_ok {
            return true;
        }
        start = abs + 1;
    }
    false
}

fn is_ident_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// Replaces comments and string/char literals with spaces while preserving line count.
pub(crate) fn strip_comments_and_strings(source: &str) -> Vec<String> {
    let bytes = source.as_bytes();
    let len = bytes.len();
    let mut out = String::with_capacity(len);
    let mut i = 0;
    let mut block_comment_depth: usize = 0;

    while i < len {
        if block_comment_depth > 0 {
            if i + 1 < len && bytes[i] == b'/' && bytes[i + 1] == b'*' {
                block_comment_depth += 1;
                out.push_str("  ");
                i += 2;
            } else if i + 1 < len && bytes[i] == b'*' && bytes[i + 1] == b'/' {
                block_comment_depth -= 1;
                out.push_str("  ");
                i += 2;
            } else if bytes[i] == b'\n' {
                out.push('\n');
                i += 1;
            } else {
                out.push(' ');
                i += 1;
            }
            continue;
        }

        // Line comment
        if i + 1 < len && bytes[i] == b'/' && bytes[i + 1] == b'/' {
            while i < len && bytes[i] != b'\n' {
                out.push(' ');
                i += 1;
            }
            continue;
        }

        // Block comment start
        if i + 1 < len && bytes[i] == b'/' && bytes[i + 1] == b'*' {
            block_comment_depth = 1;
            out.push_str("  ");
            i += 2;
            continue;
        }

        // Raw string literal r#"..."# or br#"..."#
        if (bytes[i] == b'r' || (bytes[i] == b'b' && i + 1 < len && bytes[i + 1] == b'r'))
            && let Some(end_idx) = match_raw_string_end(bytes, i)
        {
            for &b in &bytes[i..end_idx] {
                out.push(if b == b'\n' { '\n' } else { ' ' });
            }
            i = end_idx;
            continue;
        }

        // Normal string literal
        if bytes[i] == b'"' {
            out.push(' ');
            i += 1;
            while i < len {
                if bytes[i] == b'\\' && i + 1 < len {
                    out.push_str("  ");
                    i += 2;
                } else if bytes[i] == b'"' {
                    out.push(' ');
                    i += 1;
                    break;
                } else if bytes[i] == b'\n' {
                    out.push('\n');
                    i += 1;
                } else {
                    out.push(' ');
                    i += 1;
                }
            }
            continue;
        }

        // Advance one UTF-8 char
        let ch = source[i..].chars().next().expect("valid UTF-8");
        out.push(ch);
        i += ch.len_utf8();
    }

    out.lines().map(ToOwned::to_owned).collect()
}

pub(crate) fn match_raw_string_end(bytes: &[u8], start: usize) -> Option<usize> {
    let mut j = start;
    if bytes[j] == b'b' {
        j += 1;
    }
    if j >= bytes.len() || bytes[j] != b'r' {
        return None;
    }
    j += 1;
    let mut hashes = 0usize;
    while j < bytes.len() && bytes[j] == b'#' {
        hashes += 1;
        j += 1;
    }
    if j >= bytes.len() || bytes[j] != b'"' {
        return None;
    }
    j += 1;
    while j < bytes.len() {
        if bytes[j] == b'"' {
            let mut close_hashes = 0usize;
            while close_hashes < hashes
                && j + 1 + close_hashes < bytes.len()
                && bytes[j + 1 + close_hashes] == b'#'
            {
                close_hashes += 1;
            }
            if close_hashes == hashes {
                return Some(j + 1 + hashes);
            }
        }
        j += 1;
    }
    Some(bytes.len())
}

fn collect_determinism_files(workspace_root: &Path) -> Result<Vec<PathBuf>, String> {
    let crates_dir = workspace_root.join("crates");
    let entries = fs::read_dir(&crates_dir).map_err(|e| {
        format!(
            "failed to read crates directory '{}': {e}",
            crates_dir.display()
        )
    })?;

    let mut out = Vec::new();
    for entry in entries.filter_map(Result::ok) {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if name == "core-sim" || name.starts_with("slice-") || name.starts_with("lib-") {
            let src_dir = path.join("src");
            if src_dir.is_dir() {
                collect_rs_files_recursive(&src_dir, &mut out)?;
            }
        }
    }
    out.sort();
    Ok(out)
}

pub(crate) fn collect_rs_files_recursive(dir: &Path, out: &mut Vec<PathBuf>) -> Result<(), String> {
    let entries = fs::read_dir(dir)
        .map_err(|e| format!("failed to read directory '{}': {e}", dir.display()))?;
    for entry in entries.filter_map(Result::ok) {
        let path = entry.path();
        if path.is_dir() {
            collect_rs_files_recursive(&path, out)?;
        } else if path.is_file() && is_prod_rs_file(&path) {
            out.push(path);
        }
    }
    Ok(())
}

pub(crate) fn is_prod_rs_file(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    name.ends_with(".rs") && name != "tests.rs" && !name.ends_with("_tests.rs")
}

pub(crate) fn normalize_rel_path(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
}
