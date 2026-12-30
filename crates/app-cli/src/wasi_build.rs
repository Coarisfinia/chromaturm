//! Pure-Rust WASI 0.3 slice builder and packager (`chromaturm-cli build-slices-wasi`).
//!
//! Discovers every `crates/slice-*` crate with `Cargo.toml` and `manifest.toml`,
//! builds `wasm32-wasip3` components when `wasm` is configured, and stages:
//!
//!   <out>/slices/<slice-id>/
//!     ├── manifest.toml
//!     ├── <wasm>           (when `wasm` is set in `manifest.toml`)
//!     └── assets/          (copied recursively when present)

use std::env;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, ExitCode};

use lib_crypto::sha256_file;
use serde::Deserialize;

const WASI_TARGET: &str = "wasm32-wasip3";

/// CLI options for `chromaturm-cli build-slices-wasi`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WasiBuildOptions {
    pub workspace_root: PathBuf,
    pub out_dir: Option<PathBuf>,
    pub release: bool,
    pub offline: bool,
    pub dry_run: bool,
}

impl Default for WasiBuildOptions {
    fn default() -> Self {
        Self {
            workspace_root: PathBuf::from("."),
            out_dir: None,
            release: true,
            offline: false,
            dry_run: false,
        }
    }
}

impl WasiBuildOptions {
    /// Returns the effective staging output directory (`<out>` or `<workspace_root>/dist`).
    pub fn effective_out_dir(&self) -> PathBuf {
        self.out_dir
            .clone()
            .unwrap_or_else(|| self.workspace_root.join("dist"))
    }

    /// Returns the Cargo profile directory name (`"release"` or `"debug"`).
    pub fn profile_name(&self) -> &'static str {
        if self.release { "release" } else { "debug" }
    }
}

/// Discovered slice crate ready to build and/or stage.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SliceBuildTarget {
    pub crate_dir_name: String,
    pub crate_snake: String,
    pub slice_dir: PathBuf,
    pub manifest_path: PathBuf,
    pub slice_id: String,
    pub wasm_entry: Option<String>,
    pub has_assets: bool,
}

#[derive(Debug, Deserialize)]
struct SliceManifestHeader {
    id: Option<String>,
    wasm: Option<String>,
}

fn io_err(action: &str, path: &Path, err: std::io::Error) -> String {
    format!("failed to {action} '{}': {err}", path.display())
}

fn copy_file(src: &Path, dst: &Path) -> Result<(), String> {
    fs::copy(src, dst).map(|_| ()).map_err(|e| {
        format!(
            "failed to copy '{}' to '{}': {e}",
            src.display(),
            dst.display()
        )
    })
}

fn print_help() {
    eprintln!(
        "Usage: chromaturm-cli build-slices-wasi [options]

Builds `crates/slice-*` crates for `{WASI_TARGET}` and stages `<out>/slices/<slice-id>/`.

Options:
  --out <dir>             Staging output directory (default: <workspace-root>/dist)
  --release               Build with release profile (default)
  --debug                 Build with debug profile
  --offline               Pass --offline to cargo build
  --dry-run               Print plan without touching disk or requiring rustup
  --workspace-root <dir>  Workspace root directory (default: .)
  -h, --help              Show this help message"
    );
}

/// Parses CLI arguments for `build-slices-wasi`.
/// Returns `Ok(None)` when `-h` / `--help` was requested.
pub fn parse_args(args: &[String]) -> Result<Option<WasiBuildOptions>, String> {
    let mut opts = WasiBuildOptions::default();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--out" => {
                let Some(val) = args.get(i + 1) else {
                    return Err("--out requires a directory argument".to_string());
                };
                opts.out_dir = Some(PathBuf::from(val));
                i += 1;
            }
            "--workspace-root" => {
                let Some(val) = args.get(i + 1) else {
                    return Err("--workspace-root requires a directory argument".to_string());
                };
                opts.workspace_root = PathBuf::from(val);
                i += 1;
            }
            "--release" => opts.release = true,
            "--debug" => opts.release = false,
            "--offline" => opts.offline = true,
            "--dry-run" => opts.dry_run = true,
            "-h" | "--help" => return Ok(None),
            other => return Err(format!("unknown option '{other}' for build-slices-wasi")),
        }
        i += 1;
    }
    Ok(Some(opts))
}

/// CLI entrypoint for `chromaturm-cli build-slices-wasi`.
pub fn run_cli(args: &[String]) -> ExitCode {
    let opts = match parse_args(args) {
        Ok(Some(opts)) => opts,
        Ok(None) => {
            print_help();
            return ExitCode::SUCCESS;
        }
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::from(2);
        }
    };

    match execute_build(&opts) {
        Ok(lines) => {
            for line in lines {
                println!("{line}");
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::from(1)
        }
    }
}

/// Deterministically discovers all `crates/slice-*` crates containing `Cargo.toml` and `manifest.toml`.
pub fn discover_slices(workspace_root: &Path) -> Result<Vec<SliceBuildTarget>, String> {
    let crates_dir = workspace_root.join("crates");
    let entries =
        fs::read_dir(&crates_dir).map_err(|e| io_err("read crates dir", &crates_dir, e))?;

    let mut dirs: Vec<(String, PathBuf)> = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|e| io_err("read entry in", &crates_dir, e))?;
        let path = entry.path();
        let Some(name) = entry.file_name().to_str().map(ToOwned::to_owned) else {
            continue;
        };
        if name.starts_with("slice-")
            && path.is_dir()
            && path.join("Cargo.toml").is_file()
            && path.join("manifest.toml").is_file()
        {
            dirs.push((name, path));
        }
    }
    dirs.sort_by(|a, b| a.0.cmp(&b.0));

    if dirs.is_empty() {
        return Err(format!(
            "no crates/slice-* packages found under {}",
            workspace_root.display()
        ));
    }

    let mut targets = Vec::with_capacity(dirs.len());
    for (crate_dir_name, slice_dir) in dirs {
        let manifest_path = slice_dir.join("manifest.toml");
        let raw =
            fs::read_to_string(&manifest_path).map_err(|e| io_err("read", &manifest_path, e))?;
        let parsed: SliceManifestHeader = toml::from_str(&raw)
            .map_err(|e| format!("failed to parse '{}': {e}", manifest_path.display()))?;

        let slice_id = parsed
            .id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| format!("{} is missing required field 'id'", manifest_path.display()))?
            .to_string();

        if !is_valid_slice_id(&slice_id) {
            return Err(format!(
                "{} has invalid id '{slice_id}' (must match ^[a-zA-Z0-9_-]+$)",
                manifest_path.display()
            ));
        }

        let wasm_entry = parsed
            .wasm
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned);
        if let Some(ref wasm) = wasm_entry {
            validate_safe_rel_path(wasm, &manifest_path)?;
        }

        let crate_snake = crate_dir_name.replace('-', "_");
        let has_assets = slice_dir.join("assets").is_dir();
        targets.push(SliceBuildTarget {
            crate_dir_name,
            crate_snake,
            slice_dir,
            manifest_path,
            slice_id,
            wasm_entry,
            has_assets,
        });
    }
    Ok(targets)
}

/// Executes the WASI 0.3 slice build and staging workflow (or returns the dry-run plan).
pub fn execute_build(opts: &WasiBuildOptions) -> Result<Vec<String>, String> {
    let slices = discover_slices(&opts.workspace_root)?;
    let out_dir = opts.effective_out_dir();
    let staged_root = out_dir.join("slices");
    let profile = opts.profile_name();

    if !opts.dry_run {
        verify_rustup_target(&out_dir)?;
    }

    let mut log = Vec::new();
    log.push(format!(
        "Staging {} Chromaturm slices for {} ({}) -> {}",
        slices.len(),
        WASI_TARGET,
        profile,
        staged_root.display()
    ));

    if opts.dry_run {
        for slice in &slices {
            append_dry_run_plan(opts, &staged_root, slice, &mut log);
        }
        log.push(format!(
            "Done. Runtime slice directory ready at: {}",
            staged_root.display()
        ));
        return Ok(log);
    }

    fs::create_dir_all(&staged_root).map_err(|e| io_err("create", &staged_root, e))?;

    let target_dir = resolve_cargo_target_dir(&opts.workspace_root);
    let workspace_manifest = opts.workspace_root.join("Cargo.toml");

    for slice in &slices {
        let stage_dir = staged_root.join(&slice.slice_id);
        if stage_dir.exists() {
            fs::remove_dir_all(&stage_dir)
                .map_err(|e| io_err("clean staging dir", &stage_dir, e))?;
        }
        fs::create_dir_all(&stage_dir).map_err(|e| io_err("create", &stage_dir, e))?;
        copy_file(&slice.manifest_path, &stage_dir.join("manifest.toml"))?;

        if let Some(ref wasm_entry) = slice.wasm_entry {
            log.push(format!(
                "  [build] {} -> {} ({})",
                slice.crate_dir_name, WASI_TARGET, profile
            ));
            run_cargo_build(&workspace_manifest, slice, opts)?;

            let built_wasm = target_dir
                .join(WASI_TARGET)
                .join(profile)
                .join(format!("{}.wasm", slice.crate_snake));
            if !built_wasm.is_file() {
                return Err(format!(
                    "expected built artifact '{}' not found\nnote: ensure '{}/Cargo.toml' defines [[bin]] name = \"{}\" for WASI 0.3 component builds",
                    built_wasm.display(),
                    slice.crate_dir_name,
                    slice.crate_snake
                ));
            }

            let staged_wasm = stage_dir.join(wasm_entry);
            if let Some(parent) = staged_wasm.parent() {
                fs::create_dir_all(parent).map_err(|e| io_err("create", parent, e))?;
            }
            copy_file(&built_wasm, &staged_wasm)?;

            let digest = sha256_file(&staged_wasm).map_err(|e| io_err("hash", &staged_wasm, e))?;
            let size_bytes = fs::metadata(&staged_wasm)
                .map_err(|e| io_err("stat", &staged_wasm, e))?
                .len();
            log.push(format!(
                "  [staged] {} ({} {} bytes sha256={})",
                slice.slice_id, wasm_entry, size_bytes, digest
            ));
        } else {
            log.push(format!("  [staged] {} (data-only)", slice.slice_id));
        }

        if slice.has_assets {
            copy_dir_recursive(&slice.slice_dir.join("assets"), &stage_dir.join("assets"))?;
            log.push(format!("  [assets] copied {}/assets/", slice.slice_id));
        }
    }

    log.push(format!(
        "Done. Runtime slice directory ready at: {}",
        staged_root.display()
    ));
    Ok(log)
}

fn append_dry_run_plan(
    opts: &WasiBuildOptions,
    staged_root: &Path,
    slice: &SliceBuildTarget,
    log: &mut Vec<String>,
) {
    let stage_dir = staged_root.join(&slice.slice_id);
    if let Some(ref wasm_entry) = slice.wasm_entry {
        let mut cmd = format!(
            "cargo build --manifest-path {} --package {} --bin {} --target {}",
            opts.workspace_root.join("Cargo.toml").display(),
            slice.crate_dir_name,
            slice.crate_snake,
            WASI_TARGET
        );
        if opts.release {
            cmd.push_str(" --release");
        }
        if opts.offline {
            cmd.push_str(" --offline");
        }
        log.push(format!("  [dry-run] {cmd}"));
        log.push(format!(
            "  [dry-run] stage {}/{{manifest.toml, {}}}",
            stage_dir.display(),
            wasm_entry
        ));
    } else {
        log.push(format!(
            "  [dry-run] data-only slice -> stage {}/manifest.toml",
            stage_dir.display()
        ));
    }
    if slice.has_assets {
        log.push(format!(
            "  [dry-run] copy {}/assets -> {}/assets",
            slice.slice_dir.display(),
            stage_dir.display()
        ));
    }
}

fn verify_rustup_target(out_dir: &Path) -> Result<(), String> {
    let output = Command::new("rustup")
        .args(["target", "list", "--installed"])
        .output()
        .map_err(|e| format!("rustup is required to verify target '{WASI_TARGET}': {e}"))?;

    if !output.status.success() {
        return Err(format!(
            "rustup target list --installed failed with status {}",
            output.status
        ));
    }

    let installed = String::from_utf8_lossy(&output.stdout);
    if !installed.lines().any(|line| line.trim() == WASI_TARGET) {
        return Err(format!(
            "Rust target '{WASI_TARGET}' is not installed.\n\nActivate WASI 0.3 slice builds once online with:\n  rustup target add {WASI_TARGET}\n  cargo run -p app-cli -- build-slices-wasi --out \"{}\"",
            out_dir.display()
        ));
    }
    Ok(())
}

fn run_cargo_build(
    workspace_manifest: &Path,
    slice: &SliceBuildTarget,
    opts: &WasiBuildOptions,
) -> Result<(), String> {
    let mut cmd = Command::new("cargo");
    cmd.args(["build", "--manifest-path"])
        .arg(workspace_manifest)
        .args([
            "--package",
            &slice.crate_dir_name,
            "--bin",
            &slice.crate_snake,
            "--target",
            WASI_TARGET,
        ]);
    if opts.release {
        cmd.arg("--release");
    }
    if opts.offline {
        cmd.arg("--offline");
    }

    let status = cmd.status().map_err(|e| {
        format!(
            "failed to invoke cargo build for '{}': {e}",
            slice.crate_dir_name
        )
    })?;
    if !status.success() {
        return Err(format!(
            "cargo build for '{}' exited with status {status}",
            slice.crate_dir_name
        ));
    }
    Ok(())
}

/// Resolves the Cargo target directory, honoring `CARGO_TARGET_DIR` when set and non-empty.
pub fn resolve_cargo_target_dir(workspace_root: &Path) -> PathBuf {
    match env::var_os("CARGO_TARGET_DIR") {
        Some(val) if !val.is_empty() => PathBuf::from(val),
        _ => workspace_root.join("target"),
    }
}

fn is_valid_slice_id(id: &str) -> bool {
    !id.is_empty()
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

fn validate_safe_rel_path(rel: &str, manifest_path: &Path) -> Result<(), String> {
    let p = Path::new(rel);
    if p.is_absolute() || p.components().any(|c| !matches!(c, Component::Normal(_))) {
        return Err(format!(
            "{} has unsafe wasm path '{}' (must be a clean relative path)",
            manifest_path.display(),
            rel
        ));
    }
    Ok(())
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> Result<(), String> {
    fs::create_dir_all(dst).map_err(|e| io_err("create", dst, e))?;
    let mut entries = Vec::new();
    for entry in fs::read_dir(src).map_err(|e| io_err("read", src, e))? {
        entries.push(entry.map_err(|e| io_err("read entry in", src, e))?);
    }
    entries.sort_by_key(|e| e.file_name());

    for entry in entries {
        let path = entry.path();
        let ft = entry.file_type().map_err(|e| io_err("inspect", &path, e))?;
        let target = dst.join(entry.file_name());
        if ft.is_dir() {
            copy_dir_recursive(&path, &target)?;
        } else if ft.is_file() {
            copy_file(&path, &target)?;
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "wasi_build_tests.rs"]
mod tests;
