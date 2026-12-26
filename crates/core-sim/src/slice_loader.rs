//! Real zero-dependency SHA-256 hashing, on-disk `/slices/` discovery (WASM and
//! data-only slices), `slices_lock.toml` disk I/O, and risk-tiered diffing
//! (Architecture Sections 6, 7.B, 8).

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Component, Path, PathBuf};

pub use lib_crypto::{Sha256, sha256_bytes, sha256_file, sha256_hex};

use crate::permissions::{
    Capability, LockedSliceEntry, RiskAssessment, SliceChangeKind, SliceManifest, SlicesLock,
    assess_removed_slice, assess_slice_change,
};

// ============================================================================
// On-disk `/slices/` discovery & `slices_lock.toml` diffing
// ============================================================================

/// Kind of slice discovered on disk (Architecture Section 6).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SliceKind {
    /// Executable WASI 0.3 component slice (`manifest.toml` + `slice.wasm` + optional `assets/`).
    Wasm,
    /// Pure content slice (`manifest.toml` + optional `assets/`, zero executable code).
    DataOnly,
}

/// Metadata and verified digest for one slice discovered under `/slices/`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoveredSlice {
    pub root_dir: PathBuf,
    pub manifest_path: PathBuf,
    pub manifest: SliceManifest,
    pub kind: SliceKind,
    pub wasm_path: Option<PathBuf>,
    /// Deterministic sorted relative paths (under `assets/`) of bundled asset files.
    pub asset_files: Vec<PathBuf>,
    /// Real SHA-256 digest: hash of `slice.wasm` for WASM slices, or canonical
    /// `manifest.toml` + sorted `assets/` digest for data-only slices.
    pub sha256: String,
}

/// Error returned while scanning `/slices/` or loading/saving `slices_lock.toml`.
#[derive(Debug)]
pub enum SliceLoadError {
    Io {
        path: PathBuf,
        source: io::Error,
    },
    ManifestParse {
        path: PathBuf,
        message: String,
    },
    LockParse {
        path: PathBuf,
        message: String,
    },
    MissingWasmBinary {
        slice_id: String,
        expected_path: PathBuf,
    },
    InvalidRelativePath {
        slice_id: String,
        entry: String,
    },
    DuplicateSliceId {
        slice_id: String,
        first_dir: PathBuf,
        second_dir: PathBuf,
    },
}

impl fmt::Display for SliceLoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io { path, source } => write!(f, "I/O error at '{}': {source}", path.display()),
            Self::ManifestParse { path, message } => {
                write!(
                    f,
                    "failed to parse manifest '{}': {message}",
                    path.display()
                )
            }
            Self::LockParse { path, message } => {
                write!(
                    f,
                    "failed to parse slices lockfile '{}': {message}",
                    path.display()
                )
            }
            Self::MissingWasmBinary {
                slice_id,
                expected_path,
            } => write!(
                f,
                "slice '{slice_id}' declares a WASM binary but '{}' was not found",
                expected_path.display()
            ),
            Self::InvalidRelativePath { slice_id, entry } => write!(
                f,
                "slice '{slice_id}' declares unsafe path '{entry}' (must stay inside slice directory)"
            ),
            Self::DuplicateSliceId {
                slice_id,
                first_dir,
                second_dir,
            } => write!(
                f,
                "duplicate slice id '{slice_id}' found in '{}' and '{}'",
                first_dir.display(),
                second_dir.display()
            ),
        }
    }
}

impl std::error::Error for SliceLoadError {}

/// Risk-tiered assessment for a single discovered or removed slice.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SliceChangeAssessment {
    pub slice_id: String,
    pub discovered: Option<DiscoveredSlice>,
    pub prior: Option<LockedSliceEntry>,
    pub risk: RiskAssessment,
}

impl SliceChangeAssessment {
    pub fn is_removed(&self) -> bool {
        self.risk.change_kind == SliceChangeKind::Removed
    }

    pub fn is_unchanged(&self) -> bool {
        self.risk.change_kind == SliceChangeKind::Unchanged
    }
}

/// Complete diff between the on-disk `/slices/` directory and `slices_lock.toml`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SliceScanDiff {
    pub assessments: Vec<SliceChangeAssessment>,
}

impl SliceScanDiff {
    /// Returns `true` if any slice is new, updated, or removed compared to `slices_lock.toml`.
    pub fn has_changes(&self) -> bool {
        self.assessments.iter().any(|a| !a.is_unchanged())
    }

    pub fn get(&self, slice_id: &str) -> Option<&SliceChangeAssessment> {
        self.assessments.iter().find(|a| a.slice_id == slice_id)
    }

    pub fn by_kind(&self, kind: SliceChangeKind) -> Vec<&SliceChangeAssessment> {
        self.assessments
            .iter()
            .filter(|a| a.risk.change_kind == kind)
            .collect()
    }

    /// Builds the updated [`SlicesLock`] after the user confirms the Slice Changes Modal.
    ///
    /// `decisions` maps `slice_id -> enabled`. Any discovered slice not explicitly present
    /// in `decisions` falls back to its risk-tiered `toggle_default.initial_checked()`.
    /// Removed slices are omitted from the new lockfile (their entities remain safely
    /// tombstoned in save data until restored or explicitly purged).
    pub fn build_updated_lock(&self, decisions: &BTreeMap<String, bool>) -> SlicesLock {
        let mut lock = SlicesLock::new();
        for assessment in &self.assessments {
            let Some(discovered) = &assessment.discovered else {
                continue;
            };
            let enabled = decisions
                .get(&assessment.slice_id)
                .copied()
                .unwrap_or_else(|| assessment.risk.toggle_default.initial_checked());

            let approved_capabilities: BTreeSet<Capability> = if enabled {
                let mut caps = discovered.manifest.elevated_capabilities();
                caps.insert(Capability::FsIsolated);
                caps
            } else if let Some(prior) = &assessment.prior {
                prior.approved_capabilities.clone()
            } else {
                let mut caps = BTreeSet::new();
                caps.insert(Capability::FsIsolated);
                caps
            };

            lock.upsert(LockedSliceEntry {
                id: discovered.manifest.id.clone(),
                version: discovered.manifest.version.clone(),
                sha256: discovered.sha256.clone(),
                enabled,
                approved_capabilities,
            });
        }
        lock
    }
}

/// Scans a `/slices/` directory for `<slice-dir>/manifest.toml` + optional `slice.wasm`
/// and computes real SHA-256 digests for both WASM and data-only slices.
///
/// Returns slices sorted deterministically by `manifest.id`.
pub fn discover_slices(slices_dir: &Path) -> Result<Vec<DiscoveredSlice>, SliceLoadError> {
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
        if file_name.to_string_lossy().starts_with('.') {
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
        let manifest = SliceManifest::parse_toml(&manifest_str).map_err(|message| {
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

        let (kind, wasm_path, sha256) = if let Some(wasm_rel) = &manifest.wasm_entry {
            validate_safe_relative_path(&manifest.id, wasm_rel)?;
            let candidate = slice_dir.join(wasm_rel);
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::permissions::ToggleDefault;
    use std::sync::atomic::{AtomicU64, Ordering};

    fn unique_temp_dir(label: &str) -> PathBuf {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "chromaturm_slice_loader_test_{}_{}_{}",
            std::process::id(),
            n,
            label
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn sha256_matches_nist_fips_180_4_test_vectors() {
        // Vector 1: empty string ""
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );

        // Vector 2: "abc"
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );

        // Vector 3: 448-bit message (exercises block padding boundary at 56 bytes)
        assert_eq!(
            sha256_hex(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );

        // Vector 4: 896-bit message (two blocks)
        assert_eq!(
            sha256_hex(
                b"abcdefghbcdefghicdefghijdefghijkefghijklfghijklmghijklmnhijklmnoijklmnopjklmnopqklmnopqrlmnopqrsmnopqrstnopqrstu"
            ),
            "cf5b16a778af8380036ce59e7b0492370b249b11e8f07a51afac45037afee9d1"
        );

        // Vector 5: 1,000,000 repetitions of 'a' (streaming multi-chunk update)
        let mut hasher = Sha256::new();
        let chunk = [b'a'; 1000];
        for _ in 0..1000 {
            hasher.update(&chunk);
        }
        assert_eq!(
            hasher.finalize_hex(),
            "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0"
        );
    }

    #[test]
    fn discovers_wasm_and_data_only_slices_and_diffs_against_lockfile() {
        let root = unique_temp_dir("discover_and_diff");
        let slices_dir = root.join("slices");
        let lock_path = root.join("slices_lock.toml");

        // 1. WASM slice (safe, zero extra permissions)
        let wasm_slice = slices_dir.join("slice-neon-rain");
        fs::create_dir_all(&wasm_slice).unwrap();
        fs::write(
            wasm_slice.join("manifest.toml"),
            r#"
id = "slice-neon-rain"
version = "0.1.0"
description = "Acid rain weather slice"
wasm = "slice.wasm"
capabilities = ["fs:isolated"]
"#,
        )
        .unwrap();
        let wasm_v1 = b"\0asm\x01\0\0\0v1-bytes";
        fs::write(wasm_slice.join("slice.wasm"), wasm_v1).unwrap();

        // 2. Data-only slice (manifest + assets, no slice.wasm)
        let data_slice = slices_dir.join("slice-ramen-pack");
        fs::create_dir_all(data_slice.join("assets/props")).unwrap();
        fs::write(
            data_slice.join("manifest.toml"),
            r#"
id = "slice-ramen-pack"
version = "1.0.0"
description = "Cyberpunk ramen stall assets"
capabilities = ["fs:isolated"]

[[elements]]
id = "slice_ramen_pack:ramen_stool"
tags = ["seat_1x1"]
fallbacks = ["tag:seat_1x1", "core:prop_static"]
"#,
        )
        .unwrap();
        fs::write(data_slice.join("assets/props/stool.ron"), "(seat: true)").unwrap();

        // Initial scan against non-existent lockfile -> both are NewZeroExtraPermissions (ON).
        let (lock0, diff0) = scan_and_diff_slices(&slices_dir, &lock_path).unwrap();
        assert!(lock0.entries.is_empty());
        assert!(diff0.has_changes());
        assert_eq!(diff0.assessments.len(), 2);

        let rain0 = diff0.get("slice-neon-rain").unwrap();
        assert_eq!(rain0.discovered.as_ref().unwrap().kind, SliceKind::Wasm);
        assert_eq!(
            rain0.discovered.as_ref().unwrap().sha256,
            sha256_hex(wasm_v1)
        );
        assert_eq!(
            rain0.risk.change_kind,
            SliceChangeKind::NewZeroExtraPermissions
        );
        assert_eq!(rain0.risk.toggle_default, ToggleDefault::On);

        let ramen0 = diff0.get("slice-ramen-pack").unwrap();
        assert_eq!(
            ramen0.discovered.as_ref().unwrap().kind,
            SliceKind::DataOnly
        );
        assert_eq!(ramen0.discovered.as_ref().unwrap().asset_files.len(), 1);
        assert_eq!(ramen0.risk.toggle_default, ToggleDefault::On);

        // Save approved lockfile to disk and verify round-trip -> Unchanged.
        let lock1 = diff0.build_updated_lock(&BTreeMap::new());
        save_slices_lock(&lock_path, &lock1).unwrap();
        let (reloaded, diff1) = scan_and_diff_slices(&slices_dir, &lock_path).unwrap();
        assert_eq!(reloaded, lock1);
        assert!(!diff1.has_changes());

        // Mutate WASM binary (same permissions), remove data-only slice, add elevated slice.
        fs::write(wasm_slice.join("slice.wasm"), b"\0asm\x01\0\0\0v2-bytes").unwrap();
        fs::remove_dir_all(&data_slice).unwrap();

        let elevated_slice = slices_dir.join("slice-telemetry");
        fs::create_dir_all(&elevated_slice).unwrap();
        fs::write(
            elevated_slice.join("manifest.toml"),
            r#"
id = "slice-telemetry"
version = "0.2.0"
wasm = "slice.wasm"
capabilities = ["fs:isolated", "network:domains(metrics.local:443)"]
"#,
        )
        .unwrap();
        fs::write(
            elevated_slice.join("slice.wasm"),
            b"\0asm\x01\0\0\0telemetry",
        )
        .unwrap();

        let (_, diff2) = scan_and_diff_slices(&slices_dir, &lock_path).unwrap();
        assert!(diff2.has_changes());
        assert_eq!(
            diff2.get("slice-neon-rain").unwrap().risk.change_kind,
            SliceChangeKind::UpdatedIdenticalPermissions
        );
        assert_eq!(
            diff2.get("slice-neon-rain").unwrap().risk.toggle_default,
            ToggleDefault::PreservePrior(true)
        );
        assert_eq!(
            diff2.get("slice-ramen-pack").unwrap().risk.change_kind,
            SliceChangeKind::Removed
        );
        assert_eq!(
            diff2.get("slice-telemetry").unwrap().risk.change_kind,
            SliceChangeKind::NewWithElevatedCapabilities
        );
        assert_eq!(
            diff2.get("slice-telemetry").unwrap().risk.toggle_default,
            ToggleDefault::Off
        );

        let _ = fs::remove_dir_all(&root);
    }
}
