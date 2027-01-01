//! Automated Workspace Hygiene & Slice Layout Enforcement Tests (GitHub Issue #6).
//!
//! Enforces two workspace-wide invariants in the CI `Lint` step:
//! 1. **Canonical Horizontal Slice Layout (`crates/slice-*`):**
//!    - Required: `manifest.toml`, `src/lib.rs`, `src/main.rs`.
//!    - Allowed optional top-level entries directly under `crates/slice-*/src/`:
//!      `sim` (`sim.rs` or `sim/`), `state` (`state.rs` or `state/`),
//!      `content` (`content.rs` or `content/`), `ui` (`ui.rs` or `ui/`),
//!      and unit-test files (`*_tests.rs` or `tests.rs`).
//!    - Empty canonical module directories are rejected (no empty boilerplate).
//! 2. **500-LOC Cap on Non-Test `.rs` Files:**
//!    - Every non-test `.rs` file under `crates/*/src/**/*.rs` (excluding `*_tests.rs`
//!      and `tests.rs`) must be `<= 500` lines so mobile syntax highlighters never break.

use std::fs;
use std::path::{Path, PathBuf};

/// Maximum permitted total line count for any non-test `.rs` source file under `crates/*/src/`.
const MAX_NON_TEST_RS_LINES: usize = 500;

/// Canonical horizontal module names permitted directly inside `crates/slice-*/src/`.
const CANONICAL_SLICE_MODULES: &[&str] = &["sim", "state", "content", "ui"];

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("core-sim must live at <workspace>/crates/core-sim")
        .to_path_buf()
}

fn is_unit_test_rs_file(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    name == "tests.rs" || name.ends_with("_tests.rs")
}

fn is_allowed_slice_src_entry(path: &Path) -> Result<(), String> {
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
        return Err(format!("non-UTF-8 entry in slice src: {}", path.display()));
    };

    if path.is_file() {
        if name == "lib.rs" || name == "main.rs" || is_unit_test_rs_file(path) {
            return Ok(());
        }
        if let Some(stem) = name.strip_suffix(".rs")
            && CANONICAL_SLICE_MODULES.contains(&stem)
        {
            return Ok(());
        }
        return Err(format!(
            "unexpected top-level file `{name}` (allowed: lib.rs, main.rs, sim.rs, state.rs, content.rs, ui.rs, *_tests.rs)"
        ));
    }

    if path.is_dir() {
        if !CANONICAL_SLICE_MODULES.contains(&name) {
            return Err(format!(
                "unexpected top-level directory `{name}/` (allowed canonical modules: sim/, state/, content/, ui/)"
            ));
        }
        let has_rs = fs::read_dir(path)
            .map_err(|e| format!("failed to read {}: {e}", path.display()))?
            .filter_map(Result::ok)
            .any(|e| e.path().extension().and_then(|x| x.to_str()) == Some("rs"));
        if !has_rs {
            return Err(format!(
                "canonical slice directory `{name}/` is empty (omit unused modules instead of adding boilerplate)"
            ));
        }
        return Ok(());
    }

    Err(format!(
        "unexpected non-file/non-dir entry `{name}` in slice src/"
    ))
}

fn check_slice_layout_in_dir(slice_dir: &Path) -> Vec<String> {
    let slice_name = slice_dir
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("<unknown>");
    let mut violations = Vec::new();

    if !slice_dir.join("manifest.toml").is_file() {
        violations.push(format!(
            "crates/{slice_name}: missing required `manifest.toml`"
        ));
    }

    let src_dir = slice_dir.join("src");
    if !src_dir.exists()
        && !slice_dir.join("Cargo.toml").exists()
        && !slice_dir.join("slice.wasm").exists()
        && fs::read_to_string(slice_dir.join("manifest.toml"))
            .ok()
            .and_then(|s| chromaturm_core::SliceManifest::parse_toml(&s).ok())
            .is_some_and(|m| m.wasm_entry.is_none())
    {
        return violations;
    }
    if !src_dir.is_dir() {
        violations.push(format!(
            "crates/{slice_name}: missing required `src/` directory"
        ));
        return violations;
    }
    if !src_dir.join("lib.rs").is_file() {
        violations.push(format!(
            "crates/{slice_name}: missing required `src/lib.rs`"
        ));
    }
    if !src_dir.join("main.rs").is_file() {
        violations.push(format!(
            "crates/{slice_name}: missing required `src/main.rs` (uniform WASI 0.3 entry point)"
        ));
    }

    let mut entries: Vec<PathBuf> = match fs::read_dir(&src_dir) {
        Ok(rd) => rd
            .filter_map(|e| e.ok().map(|entry| entry.path()))
            .collect(),
        Err(e) => {
            violations.push(format!("crates/{slice_name}/src: read error: {e}"));
            return violations;
        }
    };
    entries.sort();

    for entry in entries {
        if let Err(reason) = is_allowed_slice_src_entry(&entry) {
            violations.push(format!("crates/{slice_name}/src: {reason}"));
        }
    }

    violations
}

fn collect_rs_files_recursive(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<PathBuf> = rd
        .filter_map(|e| e.ok().map(|entry| entry.path()))
        .collect();
    entries.sort();

    for path in entries {
        if path.is_dir() {
            collect_rs_files_recursive(&path, out);
        } else if path.extension().and_then(|x| x.to_str()) == Some("rs") {
            out.push(path);
        }
    }
}

fn check_non_test_rs_loc_cap(crates_dir: &Path, max_lines: usize) -> Vec<String> {
    let mut violations = Vec::new();
    let Ok(rd) = fs::read_dir(crates_dir) else {
        return vec![format!("failed to read {}", crates_dir.display())];
    };
    let mut crate_dirs: Vec<PathBuf> = rd
        .filter_map(|e| e.ok().map(|entry| entry.path()))
        .filter(|p| p.is_dir())
        .collect();
    crate_dirs.sort();

    for crate_dir in crate_dirs {
        let src_dir = crate_dir.join("src");
        if !src_dir.is_dir() {
            continue;
        }
        let mut rs_files = Vec::new();
        collect_rs_files_recursive(&src_dir, &mut rs_files);
        for file in rs_files {
            if is_unit_test_rs_file(&file) {
                continue;
            }
            let content = match fs::read_to_string(&file) {
                Ok(c) => c,
                Err(e) => {
                    violations.push(format!("{}: failed to read: {e}", file.display()));
                    continue;
                }
            };
            let line_count = content.lines().count();
            if line_count > max_lines {
                let rel = file.strip_prefix(crates_dir).unwrap_or(&file);
                violations.push(format!(
                    "crates/{}: {line_count} lines exceeds {max_lines}-LOC cap",
                    rel.display()
                ));
            }
        }
    }

    violations
}

#[test]
fn all_vertical_slices_obey_canonical_horizontal_layout() {
    let crates_dir = workspace_root().join("crates");
    let mut slice_dirs: Vec<PathBuf> = fs::read_dir(&crates_dir)
        .expect("read crates/")
        .filter_map(|e| e.ok().map(|entry| entry.path()))
        .filter(|p| {
            p.is_dir()
                && p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.starts_with("slice-"))
        })
        .collect();
    slice_dirs.sort();

    assert!(
        !slice_dirs.is_empty(),
        "expected at least one crates/slice-* crate in workspace"
    );

    let mut violations = Vec::new();
    for dir in &slice_dirs {
        violations.extend(check_slice_layout_in_dir(dir));
    }

    assert!(
        violations.is_empty(),
        "Horizontal slice layout violations detected:\n  - {}",
        violations.join("\n  - ")
    );
}

#[test]
fn all_non_test_rs_files_respect_500_loc_cap() {
    let crates_dir = workspace_root().join("crates");
    let violations = check_non_test_rs_loc_cap(&crates_dir, MAX_NON_TEST_RS_LINES);
    assert!(
        violations.is_empty(),
        "Non-test .rs files exceeding {MAX_NON_TEST_RS_LINES} lines detected:\n  - {}",
        violations.join("\n  - ")
    );
}

#[test]
fn self_test_slice_layout_checker_accepts_valid_and_rejects_violations() {
    let tmp = std::env::temp_dir().join(format!(
        "chromaturm_hygiene_slice_test_{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&tmp);

    // 1. Valid canonical slice
    let good = tmp.join("slice-good");
    fs::create_dir_all(good.join("src/sim")).unwrap();
    fs::write(good.join("manifest.toml"), "id = \"slice-good\"\n").unwrap();
    fs::write(good.join("src/lib.rs"), "// lib\n").unwrap();
    fs::write(good.join("src/main.rs"), "fn main() {}\n").unwrap();
    fs::write(good.join("src/state.rs"), "// state\n").unwrap();
    fs::write(good.join("src/content.rs"), "// content\n").unwrap();
    fs::write(good.join("src/ui.rs"), "// ui\n").unwrap();
    fs::write(good.join("src/good_tests.rs"), "// tests\n").unwrap();
    fs::write(good.join("src/sim/mod.rs"), "// sim\n").unwrap();
    assert!(
        check_slice_layout_in_dir(&good).is_empty(),
        "valid slice should produce zero violations"
    );

    // 2. Invalid slice: missing manifest.toml & main.rs, stray file, stray dir, empty canonical dir
    let bad = tmp.join("slice-bad");
    fs::create_dir_all(bad.join("src/helpers")).unwrap();
    fs::create_dir_all(bad.join("src/ui")).unwrap();
    fs::write(bad.join("src/lib.rs"), "// lib\n").unwrap();
    fs::write(bad.join("src/misc.rs"), "// non-canonical\n").unwrap();

    let violations = check_slice_layout_in_dir(&bad);
    assert!(
        violations.iter().any(|v| v.contains("manifest.toml")),
        "expected missing manifest.toml violation, got: {violations:?}"
    );
    assert!(
        violations.iter().any(|v| v.contains("src/main.rs")),
        "expected missing main.rs violation, got: {violations:?}"
    );
    assert!(
        violations.iter().any(|v| v.contains("misc.rs")),
        "expected unexpected misc.rs violation, got: {violations:?}"
    );
    assert!(
        violations.iter().any(|v| v.contains("helpers/")),
        "expected unexpected helpers/ violation, got: {violations:?}"
    );
    assert!(
        violations.iter().any(|v| v.contains("`ui/` is empty")),
        "expected empty canonical ui/ violation, got: {violations:?}"
    );

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn self_test_loc_cap_checker_enforces_limit_and_exempts_unit_test_files() {
    let tmp = std::env::temp_dir().join(format!(
        "chromaturm_hygiene_loc_test_{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&tmp);

    let src = tmp.join("lib-sample/src");
    fs::create_dir_all(&src).unwrap();
    fs::write(src.join("ok.rs"), "// line\n".repeat(500)).unwrap();
    fs::write(src.join("too_long.rs"), "// line\n".repeat(501)).unwrap();
    fs::write(src.join("ok_tests.rs"), "// test\n".repeat(900)).unwrap();
    fs::write(src.join("tests.rs"), "// test\n".repeat(900)).unwrap();

    let violations = check_non_test_rs_loc_cap(&tmp, 500);
    assert_eq!(
        violations.len(),
        1,
        "expected 1 violation, got: {violations:?}"
    );
    assert!(violations[0].contains("too_long.rs"));
    assert!(violations[0].contains("501 lines"));

    let _ = fs::remove_dir_all(&tmp);
}
