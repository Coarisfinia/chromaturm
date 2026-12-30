//! Pure-Rust WASI 0.3 slice builder and packager (`chromaturm-cli build-slices-wasi`).
//!
//! Discovers every `crates/slice-*` crate with `Cargo.toml` and `manifest.toml`,
//! builds `wasm32-wasip3` components when `wasm` is configured, and stages
//! `<out>/slices/<slice-id>/{manifest.toml, <wasm>, assets/}`.

mod stage;

use std::collections::BTreeSet;
use std::env;
use std::ffi::OsStr;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::process::ExitCode;

use serde::Deserialize;

pub use stage::execute_build;

pub(crate) const WASI_TARGET: &str = "wasm32-wasip3";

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
    pub fn effective_out_dir(&self) -> PathBuf {
        self.out_dir
            .clone()
            .unwrap_or_else(|| self.workspace_root.join("dist"))
    }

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

pub(crate) fn io_err(action: &str, path: &Path, err: std::io::Error) -> String {
    format!("failed to {action} '{}': {err}", path.display())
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

/// Parses CLI arguments for `build-slices-wasi`. Returns `Ok(None)` for `-h`/`--help`.
pub fn parse_args(args: &[String]) -> Result<Option<WasiBuildOptions>, String> {
    let mut opts = WasiBuildOptions::default();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--out" => {
                let val = args
                    .get(i + 1)
                    .ok_or_else(|| "--out requires a directory argument".to_string())?;
                opts.out_dir = Some(PathBuf::from(val));
                i += 1;
            }
            "--workspace-root" => {
                let val = args
                    .get(i + 1)
                    .ok_or_else(|| "--workspace-root requires a directory argument".to_string())?;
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

    let mut seen_ids = BTreeSet::new();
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
        if !seen_ids.insert(slice_id.clone()) {
            return Err(format!(
                "{} has duplicate slice id '{slice_id}'",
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

        let assets_path = slice_dir.join("assets");
        let has_assets = match fs::symlink_metadata(&assets_path) {
            Ok(meta) if meta.file_type().is_symlink() => {
                return Err(format!(
                    "symlinked assets directory '{}' is not permitted",
                    assets_path.display()
                ));
            }
            Ok(meta) => meta.is_dir(),
            Err(_) => false,
        };

        targets.push(SliceBuildTarget {
            crate_snake: crate_dir_name.replace('-', "_"),
            crate_dir_name,
            slice_dir,
            manifest_path,
            slice_id,
            wasm_entry,
            has_assets,
        });
    }
    Ok(targets)
}

/// Resolves the Cargo target directory, honoring `CARGO_TARGET_DIR` when set and non-empty.
pub fn resolve_cargo_target_dir(workspace_root: &Path) -> PathBuf {
    resolve_cargo_target_dir_from(workspace_root, env::var_os("CARGO_TARGET_DIR").as_deref())
}

pub(crate) fn resolve_cargo_target_dir_from(
    workspace_root: &Path,
    env_override: Option<&OsStr>,
) -> PathBuf {
    match env_override {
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
    if rel == "manifest.toml"
        || rel.contains('\\')
        || p.is_absolute()
        || p.components().any(|c| !matches!(c, Component::Normal(_)))
    {
        return Err(format!(
            "{} has unsafe wasm path '{rel}' (must be a clean relative path other than manifest.toml)",
            manifest_path.display()
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests;
