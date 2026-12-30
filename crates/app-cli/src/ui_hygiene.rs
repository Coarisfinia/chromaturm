//! Static pure-Rust UI hygiene scanner (`check-ui-hygiene`).
//!
//! Scans `crates/slice-*/src/ui*.rs` and `crates/core-shell/src/egui_hud/**/*.rs`
//! (excluding `*_tests.rs` and `tests.rs`) for:
//! - Raw `Color32::from_rgb` / `Color32::from_rgba_*` literals outside `theme.rs`
//! - Raw Unicode emojis in UI string literals
//! - Bloated inline UI labels (>160 characters)

use std::fs;
use std::path::{Path, PathBuf};

use crate::determinism::{
    GuardrailReport, Violation, collect_rs_files_recursive, is_prod_rs_file, match_raw_string_end,
    normalize_rel_path, strip_comments_and_strings,
};

/// Maximum permitted character length for a single inline UI string literal.
pub const MAX_UI_LABEL_CHARS: usize = 160;

/// Runs the UI hygiene scan across `slice-*/src/ui*.rs` and `core-shell/src/egui_hud/**/*.rs`.
pub fn check_ui_hygiene(workspace_root: &Path) -> Result<GuardrailReport, String> {
    let files = collect_ui_files(workspace_root)?;
    let mut violations = Vec::new();

    for path in &files {
        let rel = normalize_rel_path(workspace_root, path);
        let source = fs::read_to_string(path)
            .map_err(|e| format!("failed to read '{}': {e}", path.display()))?;
        scan_ui_source(&rel, &source, &mut violations);
    }

    Ok(GuardrailReport {
        name: "check-ui-hygiene".to_string(),
        passed: violations.is_empty(),
        files_scanned: files.len(),
        violations,
    })
}

/// Scans a single UI source file for raw colors, Unicode emojis, and bloated inline labels.
pub fn scan_ui_source(rel_path: &str, source: &str, out: &mut Vec<Violation>) {
    let is_theme_file = rel_path.ends_with("/theme.rs") || rel_path == "theme.rs";

    // 1. Check code outside comments/strings for raw Color32::from_rgb* calls.
    if !is_theme_file {
        let code_lines = strip_comments_and_strings(source);
        for (idx, line) in code_lines.iter().enumerate() {
            if line.contains("Color32::from_rgb") || line.contains("Color32::from_rgba") {
                out.push(Violation {
                    file: rel_path.to_string(),
                    line: idx + 1,
                    rule: "no_raw_color32".to_string(),
                    message:
                        "raw Color32::from_rgb* is banned outside theme.rs; use theme::* tokens"
                            .to_string(),
                });
            }
        }
    }

    // 2. Extract string literals (outside comments) and check for emojis and >160-char labels.
    for lit in extract_string_literals(source) {
        if let Some(emoji) = lit.value.chars().find(|&c| is_unicode_emoji(c)) {
            out.push(Violation {
                file: rel_path.to_string(),
                line: lit.line,
                rule: "no_unicode_emoji".to_string(),
                message: format!(
                    "raw Unicode emoji U+{:04X} ('{emoji}') is banned in UI string literals",
                    emoji as u32
                ),
            });
        }
        let char_len = lit.value.chars().count();
        if char_len > MAX_UI_LABEL_CHARS {
            out.push(Violation {
                file: rel_path.to_string(),
                line: lit.line,
                rule: "no_bloated_ui_label".to_string(),
                message: format!(
                    "inline UI string literal is {char_len} chars (max {MAX_UI_LABEL_CHARS})"
                ),
            });
        }
    }
}

struct ExtractedLiteral {
    line: usize,
    value: String,
}

fn extract_string_literals(source: &str) -> Vec<ExtractedLiteral> {
    let bytes = source.as_bytes();
    let len = bytes.len();
    let mut literals = Vec::new();
    let mut i = 0;
    let mut line = 1usize;
    let mut block_depth = 0usize;

    while i < len {
        if block_depth > 0 {
            if i + 1 < len && bytes[i] == b'/' && bytes[i + 1] == b'*' {
                block_depth += 1;
                i += 2;
            } else if i + 1 < len && bytes[i] == b'*' && bytes[i + 1] == b'/' {
                block_depth -= 1;
                i += 2;
            } else {
                if bytes[i] == b'\n' {
                    line += 1;
                }
                i += 1;
            }
            continue;
        }

        if i + 1 < len && bytes[i] == b'/' && bytes[i + 1] == b'/' {
            while i < len && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }

        if i + 1 < len && bytes[i] == b'/' && bytes[i + 1] == b'*' {
            block_depth = 1;
            i += 2;
            continue;
        }

        // Raw string literal r#"..."#
        if (bytes[i] == b'r' || (bytes[i] == b'b' && i + 1 < len && bytes[i + 1] == b'r'))
            && let Some(end_idx) = match_raw_string_end(bytes, i)
        {
            let start_line = line;
            let raw_slice = &source[i..end_idx];
            line += raw_slice.bytes().filter(|&b| b == b'\n').count();
            if let Some(first_q) = raw_slice.find('"')
                && let Some(last_q) = raw_slice.rfind('"')
                && last_q > first_q
            {
                literals.push(ExtractedLiteral {
                    line: start_line,
                    value: raw_slice[first_q + 1..last_q].to_string(),
                });
            }
            i = end_idx;
            continue;
        }

        // Normal string literal
        if bytes[i] == b'"' {
            let start_line = line;
            i += 1;
            let mut value = String::new();
            while i < len {
                if bytes[i] == b'\\' && i + 1 < len {
                    let esc = bytes[i + 1];
                    match esc {
                        b'n' => value.push('\n'),
                        b't' => value.push('\t'),
                        b'r' => value.push('\r'),
                        b'"' => value.push('"'),
                        b'\\' => value.push('\\'),
                        _ => value.push(esc as char),
                    }
                    i += 2;
                } else if bytes[i] == b'"' {
                    i += 1;
                    break;
                } else {
                    let ch = source[i..].chars().next().expect("valid UTF-8");
                    if ch == '\n' {
                        line += 1;
                    }
                    value.push(ch);
                    i += ch.len_utf8();
                }
            }
            literals.push(ExtractedLiteral {
                line: start_line,
                value,
            });
            continue;
        }

        let ch = source[i..].chars().next().expect("valid UTF-8");
        if ch == '\n' {
            line += 1;
        }
        i += ch.len_utf8();
    }

    literals
}

/// Returns `true` for Unicode emoji codepoints (excluding Geometric Shapes like `▸`/`▾`).
pub fn is_unicode_emoji(ch: char) -> bool {
    let cp = ch as u32;
    matches!(
        cp,
        0x2600..=0x26FF
            | 0x2700..=0x27BF
            | 0x1F300..=0x1F5FF
            | 0x1F600..=0x1F64F
            | 0x1F680..=0x1F6FF
            | 0x1F900..=0x1F9FF
            | 0x1FA70..=0x1FAFF
            | 0xFE0F
            | 0x20E3
    )
}

fn collect_ui_files(workspace_root: &Path) -> Result<Vec<PathBuf>, String> {
    let mut out = Vec::new();
    let crates_dir = workspace_root.join("crates");
    let entries = fs::read_dir(&crates_dir).map_err(|e| {
        format!(
            "failed to read crates directory '{}': {e}",
            crates_dir.display()
        )
    })?;

    for entry in entries.filter_map(Result::ok) {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if name.starts_with("slice-") {
            let src_dir = path.join("src");
            if src_dir.is_dir() {
                for src_entry in fs::read_dir(&src_dir).into_iter().flatten().flatten() {
                    let p = src_entry.path();
                    let fname = p.file_name().and_then(|n| n.to_str()).unwrap_or_default();
                    if p.is_file() && fname.starts_with("ui") && is_prod_rs_file(&p) {
                        out.push(p);
                    } else if p.is_dir() && fname == "ui" {
                        collect_rs_files_recursive(&p, &mut out)?;
                    }
                }
            }
        }
    }

    let egui_hud_dir = crates_dir.join("core-shell").join("src").join("egui_hud");
    if egui_hud_dir.is_dir() {
        collect_rs_files_recursive(&egui_hud_dir, &mut out)?;
    }

    out.sort();
    Ok(out)
}
