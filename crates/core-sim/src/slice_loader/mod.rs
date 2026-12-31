//! Real zero-dependency SHA-256 hashing, on-disk `/slices/` discovery (WASM and
//! data-only slices), `slices_lock.toml` disk I/O, and risk-tiered diffing
//! (Architecture Sections 6, 7.B, 8).

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::io;
use std::path::PathBuf;

pub use lib_crypto::{Sha256, sha256_bytes, sha256_file, sha256_hex};

use crate::permissions::{
    Capability, LockedSliceEntry, RiskAssessment, SliceChangeKind, SliceManifest, SlicesLock,
};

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

mod discovery;

pub use discovery::{
    diff_slices_against_lock, discover_slices, discover_workspace, load_slices_lock,
    save_slices_lock, scan_and_diff_slices,
};

#[cfg(test)]
mod tests;
