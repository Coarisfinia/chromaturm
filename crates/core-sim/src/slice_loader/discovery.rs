use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Component, Path, PathBuf};

use lib_crypto::{Sha256, sha256_file};

use crate::permissions::{SliceManifest, SlicesLock, assess_removed_slice, assess_slice_change};

use super::{DiscoveredSlice, SliceChangeAssessment, SliceKind, SliceLoadError, SliceScanDiff};

/// Scans a `/slices/` directory for `<slice-dir>/manifest.toml` + optional `slice.wasm`
/// and computes real SHA-256 digests for both WASM and data-only slices.
///
/// Returns slices sorted deterministically by `manifest.id`.
pub fn discover_slices(slices_dir: &Path) -> Result<Vec<DiscoveredSlice>, SliceLoadError> {
    discover(slices_dir, None)
}

/// Resolve workspace manifests against Cargo's component output without copying
/// binaries into the source tree. Packaged installations use discover_slices.
pub fn discover_workspace(
    crates: &Path,
    components: &Path,
) -> Result<Vec<DiscoveredSlice>, SliceLoadError> {
    discover(crates, Some(components))
}

fn discover(
    slices_dir: &Path,
    components: Option<&Path>,
) -> Result<Vec<DiscoveredSlice>, SliceLoadError> {
    let read_dir = match fs::read_dir(slices_dir) {
        Ok(rd) => rd,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(source) => {
            return Err(SliceLoadError::Io {
                path: slices_dir.to_path_buf(),
                source,
            });
        }
    };

    let mut subdirs: Vec<PathBuf> = Vec::new();
    for entry in read_dir {
        let entry = entry.map_err(|source| SliceLoadError::Io {
            path: slices_dir.to_path_buf(),
            source,
        })?;
        let path = entry.path();
        let file_name = entry.file_name();
        if file_name.to_string_lossy().starts_with('.')
            || (components.is_some() && !file_name.to_string_lossy().starts_with("slice-"))
        {
            continue;
        }
        if path.is_dir() {
            subdirs.push(path);
        }
    }
    subdirs.sort();

    let mut discovered = Vec::with_capacity(subdirs.len());
    let mut seen_ids: BTreeMap<String, PathBuf> = BTreeMap::new();

    for slice_dir in subdirs {
        let manifest_path = slice_dir.join("manifest.toml");
        if !manifest_path.is_file() {
            continue;
        }
        let manifest_bytes = fs::read(&manifest_path).map_err(|source| SliceLoadError::Io {
            path: manifest_path.clone(),
            source,
        })?;
        let manifest_str = String::from_utf8(manifest_bytes.clone()).map_err(|err| {
            SliceLoadError::ManifestParse {
                path: manifest_path.clone(),
                message: format!("manifest.toml is not valid UTF-8: {err}"),
            }
        })?;
        let mut manifest = SliceManifest::parse_toml(&manifest_str).map_err(|message| {
            SliceLoadError::ManifestParse {
                path: manifest_path.clone(),
                message,
            }
        })?;

        if let Some(first_dir) = seen_ids.insert(manifest.id.clone(), slice_dir.clone()) {
            return Err(SliceLoadError::DuplicateSliceId {
                slice_id: manifest.id,
                first_dir,
                second_dir: slice_dir,
            });
        }

        let asset_files = collect_sorted_assets(&slice_dir.join("assets"))?;
        for rel in &asset_files {
            if rel.extension().is_some_and(|ext| ext == "toml") {
                let path = slice_dir.join("assets").join(rel);
                let text = fs::read_to_string(&path)
                    .map_err(|source| SliceLoadError::Io { path, source })?;
                manifest.text_assets.insert(
                    rel.to_string_lossy()
                        .replace(std::path::MAIN_SEPARATOR, "/"),
                    text,
                );
            }
        }

        let (kind, wasm_path, sha256) = if let Some(wasm_rel) = &manifest.wasm_entry {
            validate_safe_relative_path(&manifest.id, wasm_rel)?;
            let candidate = match components {
                None => slice_dir.join(wasm_rel),
                Some(dir) => dir.join(format!(
                    "{}.wasm",
                    slice_dir
                        .file_name()
                        .unwrap()
                        .to_string_lossy()
                        .replace('-', "_")
                )),
            };
            if !candidate.is_file() {
                return Err(SliceLoadError::MissingWasmBinary {
                    slice_id: manifest.id,
                    expected_path: candidate,
                });
            }
            let digest = sha256_file(&candidate).map_err(|source| SliceLoadError::Io {
                path: candidate.clone(),
                source,
            })?;
            (SliceKind::Wasm, Some(candidate), digest)
        } else {
            let implicit_wasm = slice_dir.join("slice.wasm");
            if implicit_wasm.is_file() {
                let digest = sha256_file(&implicit_wasm).map_err(|source| SliceLoadError::Io {
                    path: implicit_wasm.clone(),
                    source,
                })?;
                (SliceKind::Wasm, Some(implicit_wasm), digest)
            } else {
                let digest = hash_data_only_slice(&slice_dir, &manifest_bytes, &asset_files)?;
                (SliceKind::DataOnly, None, digest)
            }
        };

        discovered.push(DiscoveredSlice {
            root_dir: slice_dir,
            manifest_path,
            manifest,
            kind,
            wasm_path,
            asset_files,
            sha256,
        });
    }

    discovered.sort_by(|a, b| a.manifest.id.cmp(&b.manifest.id));
    Ok(discovered)
}

/// Loads `slices_lock.toml` from disk, returning an empty [`SlicesLock`] if the file does not exist.
pub fn load_slices_lock(path: &Path) -> Result<SlicesLock, SliceLoadError> {
    let raw = match fs::read_to_string(path) {
        Ok(s) => s,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(SlicesLock::new()),
        Err(source) => {
            return Err(SliceLoadError::Io {
                path: path.to_path_buf(),
                source,
            });
        }
    };
    SlicesLock::parse_toml(&raw).map_err(|message| SliceLoadError::LockParse {
        path: path.to_path_buf(),
        message,
    })
}

/// Writes `slices_lock.toml` deterministically to disk, creating parent directories if needed.
pub fn save_slices_lock(path: &Path, lock: &SlicesLock) -> Result<(), SliceLoadError> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent).map_err(|source| SliceLoadError::Io {
            path: parent.to_path_buf(),
            source,
        })?;
    }
    let content = lock.to_toml_string();
    fs::write(path, content).map_err(|source| SliceLoadError::Io {
        path: path.to_path_buf(),
        source,
    })
}

/// Diffs discovered on-disk slices against `lock`, emitting a risk-tiered
/// [`SliceChangeAssessment`] for every new, updated, unchanged, and removed slice.
pub fn diff_slices_against_lock(
    discovered: Vec<DiscoveredSlice>,
    lock: &SlicesLock,
) -> SliceScanDiff {
    let mut assessments = Vec::with_capacity(discovered.len() + lock.entries.len());
    let mut present_ids = BTreeSet::new();

    for slice in discovered {
        let id = slice.manifest.id.clone();
        present_ids.insert(id.clone());
        let prior = lock.get(&id).cloned();
        let risk = assess_slice_change(&slice.manifest, &slice.sha256, prior.as_ref());
        assessments.push(SliceChangeAssessment {
            slice_id: id,
            discovered: Some(slice),
            prior,
            risk,
        });
    }

    for (id, prior) in &lock.entries {
        if !present_ids.contains(id) {
            let risk = assess_removed_slice(prior);
            assessments.push(SliceChangeAssessment {
                slice_id: id.clone(),
                discovered: None,
                prior: Some(prior.clone()),
                risk,
            });
        }
    }

    assessments.sort_by(|a, b| a.slice_id.cmp(&b.slice_id));
    SliceScanDiff { assessments }
}

/// Convenience pipeline: loads `slices_lock.toml`, scans `/slices/`, and computes the diff.
pub fn scan_and_diff_slices(
    slices_dir: &Path,
    lock_path: &Path,
) -> Result<(SlicesLock, SliceScanDiff), SliceLoadError> {
    let lock = load_slices_lock(lock_path)?;
    let discovered = discover_slices(slices_dir)?;
    let diff = diff_slices_against_lock(discovered, &lock);
    Ok((lock, diff))
}

fn validate_safe_relative_path(slice_id: &str, rel: &str) -> Result<(), SliceLoadError> {
    let path = Path::new(rel);
    if path.is_absolute() {
        return Err(SliceLoadError::InvalidRelativePath {
            slice_id: slice_id.to_string(),
            entry: rel.to_string(),
        });
    }
    for comp in path.components() {
        if matches!(
            comp,
            Component::ParentDir | Component::RootDir | Component::Prefix(_)
        ) {
            return Err(SliceLoadError::InvalidRelativePath {
                slice_id: slice_id.to_string(),
                entry: rel.to_string(),
            });
        }
    }
    Ok(())
}

fn collect_sorted_assets(assets_root: &Path) -> Result<Vec<PathBuf>, SliceLoadError> {
    if !assets_root.is_dir() {
        return Ok(Vec::new());
    }
    let mut files = Vec::new();
    collect_files_recursive(assets_root, assets_root, &mut files)?;
    files.sort();
    Ok(files)
}

fn collect_files_recursive(
    root: &Path,
    current: &Path,
    out: &mut Vec<PathBuf>,
) -> Result<(), SliceLoadError> {
    let mut entries: Vec<PathBuf> = fs::read_dir(current)
        .map_err(|source| SliceLoadError::Io {
            path: current.to_path_buf(),
            source,
        })?
        .map(|res| {
            res.map(|e| e.path()).map_err(|source| SliceLoadError::Io {
                path: current.to_path_buf(),
                source,
            })
        })
        .collect::<Result<_, _>>()?;
    entries.sort();

    for path in entries {
        if path.is_dir() {
            collect_files_recursive(root, &path, out)?;
        } else if path.is_file() {
            let rel = path.strip_prefix(root).unwrap_or(&path).to_path_buf();
            out.push(rel);
        }
    }
    Ok(())
}

/// Computes a canonical, deterministic SHA-256 digest over a data-only slice's
/// `manifest.toml` and sorted `assets/` tree.
fn hash_data_only_slice(
    slice_dir: &Path,
    manifest_bytes: &[u8],
    sorted_assets: &[PathBuf],
) -> Result<String, SliceLoadError> {
    let mut hasher = Sha256::new();
    hasher.update(b"chromaturm-data-slice-v1\0");
    hasher.update(b"manifest.toml\0");
    hasher.update(&(manifest_bytes.len() as u64).to_le_bytes());
    hasher.update(manifest_bytes);

    let assets_root = slice_dir.join("assets");
    for rel in sorted_assets {
        let canonical_rel = normalize_slash_path(rel);
        let full = assets_root.join(rel);
        let metadata = fs::metadata(&full).map_err(|source| SliceLoadError::Io {
            path: full.clone(),
            source,
        })?;

        hasher.update(b"asset\0");
        hasher.update(&(canonical_rel.len() as u64).to_le_bytes());
        hasher.update(canonical_rel.as_bytes());
        hasher.update(&metadata.len().to_le_bytes());

        let mut file = File::open(&full).map_err(|source| SliceLoadError::Io {
            path: full.clone(),
            source,
        })?;
        let mut buf = [0u8; 16 * 1024];
        loop {
            let n = file.read(&mut buf).map_err(|source| SliceLoadError::Io {
                path: full.clone(),
                source,
            })?;
            if n == 0 {
                break;
            }
            hasher.update(&buf[..n]);
        }
    }

    Ok(hasher.finalize_hex())
}

fn normalize_slash_path(path: &Path) -> String {
    let parts: Vec<String> = path
        .components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect();
    parts.join("/")
}
