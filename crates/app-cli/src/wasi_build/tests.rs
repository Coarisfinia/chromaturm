use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use super::{
    WasiBuildOptions, discover_slices, execute_build, parse_args, resolve_cargo_target_dir_from,
};

static TEST_COUNTER: AtomicU64 = AtomicU64::new(0);

fn temp_dir(prefix: &str) -> PathBuf {
    let n = TEST_COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "chromaturm_wasi_build_{prefix}_{}_{n}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create temp test dir");
    dir
}

fn s(vals: &[&str]) -> Vec<String> {
    vals.iter().map(|v| (*v).to_string()).collect()
}

#[test]
fn parse_args_handles_defaults_and_all_flags() {
    let defaults = parse_args(&[]).unwrap().expect("options");
    assert_eq!(defaults.workspace_root, PathBuf::from("."));
    assert_eq!(defaults.out_dir, None);
    assert_eq!(defaults.effective_out_dir(), PathBuf::from("./dist"));
    assert!(defaults.release);
    assert_eq!(defaults.profile_name(), "release");
    assert!(!defaults.offline);
    assert!(!defaults.dry_run);

    let parsed = parse_args(&s(&[
        "--workspace-root",
        "/ws",
        "--out",
        "/out",
        "--debug",
        "--offline",
        "--dry-run",
    ]))
    .unwrap()
    .expect("options");
    assert_eq!(parsed.workspace_root, PathBuf::from("/ws"));
    assert_eq!(parsed.effective_out_dir(), PathBuf::from("/out"));
    assert!(!parsed.release);
    assert_eq!(parsed.profile_name(), "debug");
    assert!(parsed.offline);
    assert!(parsed.dry_run);

    // --release overrides --debug
    let rel = parse_args(&s(&["--debug", "--release"]))
        .unwrap()
        .expect("options");
    assert!(rel.release);

    // -h / --help returns Ok(None)
    assert_eq!(parse_args(&s(&["-h"])).unwrap(), None);
    assert_eq!(parse_args(&s(&["--help"])).unwrap(), None);

    // Errors on missing values and unknown flags
    assert!(parse_args(&s(&["--out"])).is_err());
    assert!(parse_args(&s(&["--workspace-root"])).is_err());
    assert!(parse_args(&s(&["--bogus"])).is_err());
}

#[test]
fn dry_run_plans_wasm_and_data_only_slices_without_touching_disk() {
    let root = temp_dir("dry_run");
    let slice_a = root.join("crates/slice-alpha");
    let slice_b = root.join("crates/slice-beta-data");
    fs::create_dir_all(slice_a.join("assets")).unwrap();
    fs::create_dir_all(&slice_b).unwrap();

    fs::write(
        slice_a.join("Cargo.toml"),
        "[package]\nname = \"slice-alpha\"\n",
    )
    .unwrap();
    fs::write(
        slice_a.join("manifest.toml"),
        "id = \"alpha_core\"\nwasm = \"slice.wasm\"\n",
    )
    .unwrap();
    fs::write(slice_a.join("assets/readme.txt"), "asset").unwrap();

    fs::write(
        slice_b.join("Cargo.toml"),
        "[package]\nname = \"slice-beta-data\"\n",
    )
    .unwrap();
    fs::write(slice_b.join("manifest.toml"), "id = \"beta-data\"\n").unwrap();

    let out_dir = root.join("custom-out");
    let opts = WasiBuildOptions {
        workspace_root: root.clone(),
        out_dir: Some(out_dir.clone()),
        release: false,
        offline: true,
        dry_run: true,
    };

    let lines = execute_build(&opts).expect("dry-run succeeds");
    assert!(!out_dir.exists(), "dry-run must not touch output dir");

    let joined = lines.join("\n");
    assert!(joined.contains("Staging 2 Chromaturm slices for wasm32-wasip3 (debug)"));
    assert!(
        joined.contains("--package slice-alpha --bin slice_alpha --target wasm32-wasip3 --offline")
    );
    assert!(!joined.contains("--release"));
    assert!(joined.contains("stage "));
    assert!(joined.contains("alpha_core/{manifest.toml, slice.wasm}"));
    assert!(joined.contains("assets -> "));
    assert!(joined.contains("data-only slice -> stage "));
    assert!(joined.contains("beta-data/manifest.toml"));

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn discover_slices_rejects_invalid_id_and_unsafe_wasm_path() {
    let root = temp_dir("invalid_manifest");
    let slice_bad = root.join("crates/slice-bad");
    fs::create_dir_all(&slice_bad).unwrap();
    fs::write(slice_bad.join("Cargo.toml"), "").unwrap();

    // Bad slice id
    fs::write(slice_bad.join("manifest.toml"), "id = \"../escape\"\n").unwrap();
    let err = discover_slices(&root).unwrap_err();
    assert!(err.contains("invalid id"), "unexpected error: {err}");

    // Unsafe wasm path: traversal, backslash, and manifest.toml collision
    for bad_wasm in ["../escape.wasm", "sub\\slice.wasm", "manifest.toml"] {
        fs::write(
            slice_bad.join("manifest.toml"),
            format!("id = \"good_id\"\nwasm = '{bad_wasm}'\n"),
        )
        .unwrap();
        let err = discover_slices(&root).unwrap_err();
        assert!(
            err.contains("unsafe wasm path"),
            "expected unsafe wasm path for '{bad_wasm}', got: {err}"
        );
    }

    // Duplicate slice id across two crates
    let slice_dup = root.join("crates/slice-dup");
    fs::create_dir_all(&slice_dup).unwrap();
    fs::write(slice_dup.join("Cargo.toml"), "").unwrap();
    fs::write(slice_bad.join("manifest.toml"), "id = \"dup_id\"\n").unwrap();
    fs::write(slice_dup.join("manifest.toml"), "id = \"dup_id\"\n").unwrap();
    let err = discover_slices(&root).unwrap_err();
    assert!(
        err.contains("duplicate slice id"),
        "unexpected error: {err}"
    );

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn resolve_cargo_target_dir_honors_env_override() {
    let ws = Path::new("/workspace");
    assert_eq!(
        resolve_cargo_target_dir_from(ws, None),
        PathBuf::from("/workspace/target")
    );
    assert_eq!(
        resolve_cargo_target_dir_from(ws, Some(OsStr::new(""))),
        PathBuf::from("/workspace/target")
    );
    assert_eq!(
        resolve_cargo_target_dir_from(ws, Some(OsStr::new("/shared/target"))),
        PathBuf::from("/shared/target")
    );
    assert_eq!(
        resolve_cargo_target_dir_from(ws, Some(OsStr::new("rel/target"))),
        PathBuf::from("rel/target")
    );
}

#[test]
fn live_staging_data_only_slice_copies_nested_assets_without_rustup() {
    let root = temp_dir("data_only_live");
    let slice = root.join("crates/slice-assets");
    fs::create_dir_all(slice.join("assets/nested")).unwrap();
    fs::write(
        slice.join("Cargo.toml"),
        "[package]\nname = \"slice-assets\"\n",
    )
    .unwrap();
    fs::write(slice.join("manifest.toml"), "id = \"assets_only\"\n").unwrap();
    fs::write(slice.join("assets/nested/info.txt"), "hello").unwrap();

    let out_dir = root.join("dist-out");
    let opts = WasiBuildOptions {
        workspace_root: root.clone(),
        out_dir: Some(out_dir.clone()),
        release: true,
        offline: false,
        dry_run: false,
    };

    let lines = execute_build(&opts).expect("data-only live staging succeeds");
    assert!(lines.iter().any(|l| l.contains("(data-only)")));
    assert!(out_dir.join("slices/assets_only/manifest.toml").is_file());
    assert_eq!(
        fs::read_to_string(out_dir.join("slices/assets_only/assets/nested/info.txt")).unwrap(),
        "hello"
    );

    let _ = fs::remove_dir_all(&root);
}

#[cfg(unix)]
#[test]
fn discover_and_stage_reject_symlinked_assets() {
    use std::os::unix::fs::symlink;

    let root = temp_dir("symlink_assets");
    let outside = root.join("outside");
    fs::create_dir_all(&outside).unwrap();
    fs::write(outside.join("secret.txt"), "nope").unwrap();

    let slice = root.join("crates/slice-sym");
    fs::create_dir_all(&slice).unwrap();
    fs::write(slice.join("Cargo.toml"), "").unwrap();
    fs::write(slice.join("manifest.toml"), "id = \"sym_slice\"\n").unwrap();
    symlink(&outside, slice.join("assets")).unwrap();

    let err = discover_slices(&root).unwrap_err();
    assert!(
        err.contains("symlinked assets directory"),
        "unexpected error: {err}"
    );

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn dry_run_against_real_workspace_succeeds() {
    let ws_root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("workspace root");

    let opts = WasiBuildOptions {
        workspace_root: ws_root.to_path_buf(),
        out_dir: None,
        release: true,
        offline: false,
        dry_run: true,
    };
    let lines = execute_build(&opts).expect("real workspace dry-run");
    assert!(lines.len() >= 3);
    assert!(lines[0].contains("wasm32-wasip3 (release)"));
}
