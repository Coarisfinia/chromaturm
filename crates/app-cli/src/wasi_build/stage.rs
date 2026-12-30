//! WASI 0.3 slice compilation, staging, and recursive asset copying.

use std::fs;
use std::path::Path;
use std::process::Command;

use lib_crypto::sha256_file;

use super::{
    SliceBuildTarget, WASI_TARGET, WasiBuildOptions, discover_slices, io_err,
    resolve_cargo_target_dir,
};

fn copy_file(src: &Path, dst: &Path) -> Result<(), String> {
    fs::copy(src, dst).map(|_| ()).map_err(|e| {
        format!(
            "failed to copy '{}' to '{}': {e}",
            src.display(),
            dst.display()
        )
    })
}

/// Executes the WASI 0.3 slice build and staging workflow (or returns the dry-run plan).
pub fn execute_build(opts: &WasiBuildOptions) -> Result<Vec<String>, String> {
    let slices = discover_slices(&opts.workspace_root)?;
    let out_dir = opts.effective_out_dir();
    let staged_root = out_dir.join("slices");
    let profile = opts.profile_name();
    let needs_wasm_build = slices.iter().any(|s| s.wasm_entry.is_some());

    if !opts.dry_run && needs_wasm_build {
        verify_rustup_target(&out_dir)?;
    }

    let mut log = vec![format!(
        "Staging {} Chromaturm slices for {} ({}) -> {}",
        slices.len(),
        WASI_TARGET,
        profile,
        staged_root.display()
    )];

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
        stage_slice(
            &workspace_manifest,
            &target_dir,
            &staged_root,
            slice,
            opts,
            &mut log,
        )?;
    }

    log.push(format!(
        "Done. Runtime slice directory ready at: {}",
        staged_root.display()
    ));
    Ok(log)
}

fn stage_slice(
    workspace_manifest: &Path,
    target_dir: &Path,
    staged_root: &Path,
    slice: &SliceBuildTarget,
    opts: &WasiBuildOptions,
    log: &mut Vec<String>,
) -> Result<(), String> {
    let profile = opts.profile_name();
    let stage_dir = staged_root.join(&slice.slice_id);
    if stage_dir.exists() {
        fs::remove_dir_all(&stage_dir).map_err(|e| io_err("clean staging dir", &stage_dir, e))?;
    }
    fs::create_dir_all(&stage_dir).map_err(|e| io_err("create", &stage_dir, e))?;
    copy_file(&slice.manifest_path, &stage_dir.join("manifest.toml"))?;

    if let Some(ref wasm_entry) = slice.wasm_entry {
        log.push(format!(
            "  [build] {} -> {} ({})",
            slice.crate_dir_name, WASI_TARGET, profile
        ));
        run_cargo_build(workspace_manifest, slice, opts)?;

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
    Ok(())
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
        if ft.is_symlink() {
            return Err(format!(
                "symbolic link '{}' inside assets is not permitted",
                path.display()
            ));
        } else if ft.is_dir() {
            copy_dir_recursive(&path, &target)?;
        } else if ft.is_file() {
            copy_file(&path, &target)?;
        }
    }
    Ok(())
}
