//! Async Staging & Atomic Tick-Barrier Hot-Load Manager (Architecture Section 7.C).
//!
//! Newly approved slices are validated, SHA-256 checked against `slices_lock.toml`,
//! capability-scoped into a [`WasiCapabilityScope`], and compiled/instantiated off
//! the main simulation thread. Ready swaps are pushed into a thread-safe
//! [`SliceStageQueue`] and drained atomically at the exact boundary between
//! Tick `N` and Tick `N + 1` inside `Simulation::sim_tick()`.

use std::collections::VecDeque;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;

use chromaturm_slice_sdk::{ElementRegistration, Slice};

use crate::permissions::{LockedSliceEntry, SliceManifest, is_valid_slice_id};
use crate::slice_loader::{DiscoveredSlice, SliceKind, sha256_hex};
use crate::wasm_host::{CapabilityDeniedError, HostError, SliceRuntimeHost, WasiCapabilityScope};

/// Error produced while validating or staging a slice off the main tick thread.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HotReloadError {
    InvalidSliceId(String),
    SliceIdMismatch {
        manifest_id: String,
        lock_id: String,
    },
    SliceDisabled(String),
    Sha256Mismatch {
        slice_id: String,
        expected: String,
        found: String,
    },
    CapabilityDenied(CapabilityDeniedError),
    Host(HostError),
    Io {
        path: PathBuf,
        message: String,
    },
}

impl fmt::Display for HotReloadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidSliceId(id) => write!(
                f,
                "invalid slice id '{id}': must be non-empty ASCII [a-zA-Z0-9_-]"
            ),
            Self::SliceIdMismatch {
                manifest_id,
                lock_id,
            } => write!(
                f,
                "slice id mismatch between manifest ('{manifest_id}') and lock entry ('{lock_id}')"
            ),
            Self::SliceDisabled(id) => write!(f, "slice '{id}' is disabled in slices_lock.toml"),
            Self::Sha256Mismatch {
                slice_id,
                expected,
                found,
            } => write!(
                f,
                "SHA-256 mismatch for slice '{slice_id}' (expected '{expected}', found '{found}')"
            ),
            Self::CapabilityDenied(err) => write!(f, "{err}"),
            Self::Host(err) => write!(f, "{err}"),
            Self::Io { path, message } => {
                write!(f, "I/O error staging '{}': {message}", path.display())
            }
        }
    }
}

impl std::error::Error for HotReloadError {}

impl From<CapabilityDeniedError> for HotReloadError {
    fn from(value: CapabilityDeniedError) -> Self {
        Self::CapabilityDenied(value)
    }
}

impl From<HostError> for HotReloadError {
    fn from(value: HostError) -> Self {
        Self::Host(value)
    }
}

/// One validated slice lifecycle transition ready to apply at the next tick barrier.
#[derive(Debug)]
pub enum StagedSliceOp {
    /// Mount or atomically hot-replace an executable slice with its enforced capability scope.
    Mount {
        slice_id: String,
        sha256: String,
        scope: WasiCapabilityScope,
        manifest: Option<Box<SliceManifest>>,
        slice: Box<dyn Slice>,
    },
    /// Mount or hot-replace a data-only slice (zero WASM runtime required).
    MountDataOnly {
        slice_id: String,
        sha256: String,
        elements: Vec<ElementRegistration>,
        naming: chromaturm_slice_sdk::NamingCatalog,
        text_assets: std::collections::BTreeMap<String, String>,
    },
    /// Unmount a removed or disabled slice, preserving non-destructive tombstones.
    Unmount { slice_id: String },
}

impl StagedSliceOp {
    /// Keep element metadata and pool contributions together across hot swaps.
    pub fn data_only(manifest: &SliceManifest, sha256: String) -> Self {
        Self::MountDataOnly {
            slice_id: manifest.id.clone(),
            sha256,
            elements: manifest
                .elements
                .iter()
                .map(|e| e.to_element_registration())
                .collect(),
            naming: manifest.naming_catalog(),
            text_assets: manifest.text_assets.clone(),
        }
    }
}

/// Atomic batch of staged slice operations applied together at one tick barrier.
#[derive(Debug)]
pub struct StagedSliceSwap {
    pub batch_id: u64,
    pub ops: Vec<StagedSliceOp>,
}

/// Diagnostic report recorded when `Simulation::sim_tick()` applies a [`StagedSliceSwap`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppliedSwapReport {
    pub batch_id: u64,
    pub tick: u64,
    pub mounted: Vec<String>,
    pub unmounted: Vec<String>,
    pub errors: Vec<String>,
}

/// Validates a slice against its persisted [`LockedSliceEntry`] and constructs its
/// enforced [`WasiCapabilityScope`].
pub fn validate_slice_for_staging(
    manifest: &SliceManifest,
    sha256: &str,
    lock_entry: &LockedSliceEntry,
    isolated_root: &Path,
) -> Result<WasiCapabilityScope, HotReloadError> {
    if !is_valid_slice_id(&manifest.id) {
        return Err(HotReloadError::InvalidSliceId(manifest.id.clone()));
    }
    if manifest.id != lock_entry.id {
        return Err(HotReloadError::SliceIdMismatch {
            manifest_id: manifest.id.clone(),
            lock_id: lock_entry.id.clone(),
        });
    }
    if !lock_entry.enabled {
        return Err(HotReloadError::SliceDisabled(manifest.id.clone()));
    }
    if lock_entry.sha256 != sha256 {
        return Err(HotReloadError::Sha256Mismatch {
            slice_id: manifest.id.clone(),
            expected: lock_entry.sha256.clone(),
            found: sha256.to_string(),
        });
    }

    let isolated_dir = isolated_root.join(&manifest.id);
    let scope = WasiCapabilityScope::validate_manifest_request(
        manifest,
        isolated_dir,
        &lock_entry.approved_capabilities,
    )?;
    Ok(scope)
}

/// Validates, compiles, and instantiates a [`DiscoveredSlice`] into a [`StagedSliceOp`]
/// ready for atomic tick-barrier mounting.
pub fn prepare_discovered_slice_op(
    discovered: &DiscoveredSlice,
    lock_entry: &LockedSliceEntry,
    isolated_root: &Path,
    host: &dyn SliceRuntimeHost,
) -> Result<StagedSliceOp, HotReloadError> {
    let scope = validate_slice_for_staging(
        &discovered.manifest,
        &discovered.sha256,
        lock_entry,
        isolated_root,
    )?;

    match discovered.kind {
        SliceKind::DataOnly => Ok(StagedSliceOp::data_only(
            &discovered.manifest,
            discovered.sha256.clone(),
        )),
        SliceKind::Wasm => {
            let wasm_path = discovered
                .wasm_path
                .as_ref()
                .ok_or_else(|| HotReloadError::Io {
                    path: discovered.root_dir.join("slice.wasm"),
                    message: "discovered WASM slice is missing wasm_path".to_string(),
                })?;
            let wasm_bytes = fs::read(wasm_path).map_err(|err| HotReloadError::Io {
                path: wasm_path.clone(),
                message: err.to_string(),
            })?;
            // Re-hash the exact bytes read from disk to eliminate TOCTOU tampering
            // between `discover_slices()` and compilation.
            let actual_sha256 = sha256_hex(&wasm_bytes);
            if actual_sha256 != lock_entry.sha256 {
                return Err(HotReloadError::Sha256Mismatch {
                    slice_id: discovered.manifest.id.clone(),
                    expected: lock_entry.sha256.clone(),
                    found: actual_sha256,
                });
            }
            let artifact =
                host.compile_slice(&discovered.manifest, Some(&wasm_bytes), &actual_sha256)?;
            let slice = host.instantiate_slice(&artifact, scope.clone())?;
            Ok(StagedSliceOp::Mount {
                slice_id: discovered.manifest.id.clone(),
                sha256: actual_sha256,
                manifest: Some(Box::new(discovered.manifest.clone())),
                scope,
                slice,
            })
        }
    }
}

/// Thread-safe background staging queue drained atomically at the tick barrier
/// inside `Simulation::sim_tick()`.
///
/// Cloning `SliceStageQueue` shares the same underlying queue handle, allowing
/// background worker threads to prepare and push swaps while the simulation runs.
#[derive(Debug, Clone)]
pub struct SliceStageQueue {
    inner: Arc<Mutex<VecDeque<StagedSliceSwap>>>,
    next_batch_id: Arc<AtomicU64>,
}

impl Default for SliceStageQueue {
    fn default() -> Self {
        Self::new()
    }
}

impl SliceStageQueue {
    pub fn new() -> Self {
        Self {
            inner: Arc::new(Mutex::new(VecDeque::new())),
            next_batch_id: Arc::new(AtomicU64::new(1)),
        }
    }

    /// Pushes an already-prepared batch of [`StagedSliceOp`]s and returns its `batch_id`.
    pub fn stage_swap(&self, ops: Vec<StagedSliceOp>) -> u64 {
        let batch_id = self.next_batch_id.fetch_add(1, Ordering::Relaxed);
        if let Ok(mut guard) = self.inner.lock() {
            guard.push_back(StagedSliceSwap { batch_id, ops });
        }
        batch_id
    }

    /// Enqueues an unmount operation to execute at the next tick barrier.
    pub fn stage_unmount(&self, slice_id: impl Into<String>) -> u64 {
        self.stage_swap(vec![StagedSliceOp::Unmount {
            slice_id: slice_id.into(),
        }])
    }

    /// Synchronously validates, compiles, instantiates, and stages a [`DiscoveredSlice`].
    pub fn stage_discovered_sync(
        &self,
        discovered: &DiscoveredSlice,
        lock_entry: &LockedSliceEntry,
        isolated_root: &Path,
        host: &dyn SliceRuntimeHost,
    ) -> Result<u64, HotReloadError> {
        let op = prepare_discovered_slice_op(discovered, lock_entry, isolated_root, host)?;
        Ok(self.stage_swap(vec![op]))
    }

    /// Validates, compiles, and instantiates a [`DiscoveredSlice`] on a background worker thread,
    /// pushing the ready [`StagedSliceSwap`] into this queue when complete.
    pub fn stage_discovered_async(
        &self,
        discovered: DiscoveredSlice,
        lock_entry: LockedSliceEntry,
        isolated_root: PathBuf,
        host: Arc<dyn SliceRuntimeHost>,
    ) -> thread::JoinHandle<Result<u64, HotReloadError>> {
        let queue = self.clone();
        thread::spawn(move || {
            let op = prepare_discovered_slice_op(
                &discovered,
                &lock_entry,
                &isolated_root,
                host.as_ref(),
            )?;
            Ok(queue.stage_swap(vec![op]))
        })
    }

    /// Validates a slice manifest/lockfile and invokes `factory` on a background thread,
    /// staging the resulting [`Slice`] for atomic tick-barrier mounting.
    pub fn stage_mount_async<F>(
        &self,
        manifest: SliceManifest,
        sha256: String,
        lock_entry: LockedSliceEntry,
        isolated_root: PathBuf,
        factory: F,
    ) -> thread::JoinHandle<Result<u64, HotReloadError>>
    where
        F: FnOnce(&WasiCapabilityScope) -> Result<Box<dyn Slice>, HostError> + Send + 'static,
    {
        let queue = self.clone();
        thread::spawn(move || {
            let scope =
                validate_slice_for_staging(&manifest, &sha256, &lock_entry, &isolated_root)?;
            let slice = factory(&scope)?;
            let batch_id = queue.stage_swap(vec![StagedSliceOp::Mount {
                slice_id: manifest.id.clone(),
                manifest: Some(Box::new(manifest)),
                sha256,
                scope,
                slice,
            }]);
            Ok(batch_id)
        })
    }

    /// Drains all ready [`StagedSliceSwap`]s in FIFO order at the exact tick barrier.
    pub fn drain_ready(&self) -> Vec<StagedSliceSwap> {
        let Ok(mut guard) = self.inner.lock() else {
            return Vec::new();
        };
        guard.drain(..).collect()
    }

    pub fn pending_count(&self) -> usize {
        self.inner.lock().map(|g| g.len()).unwrap_or(0)
    }

    pub fn is_empty(&self) -> bool {
        self.pending_count() == 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::permissions::Capability;
    use std::collections::BTreeSet;

    #[test]
    fn validate_slice_for_staging_checks_enabled_sha256_and_capabilities() {
        let manifest = SliceManifest {
            id: "slice-net".into(),
            version: "0.1.0".into(),
            description: String::new(),
            wasm_entry: Some("slice.wasm".into()),
            capabilities: vec![
                Capability::FsIsolated,
                Capability::NetworkDomains(vec!["api.local:443".into()]),
            ],
            elements: Vec::new(),
            naming_pools: Default::default(),
            projection_only: false,
            text_assets: Default::default(),
        };

        let mut approved = BTreeSet::new();
        approved.insert(Capability::FsIsolated);

        let disabled = LockedSliceEntry {
            id: "slice-net".into(),
            version: "0.1.0".into(),
            sha256: "abc".into(),
            enabled: false,
            approved_capabilities: approved.clone(),
        };
        assert_eq!(
            validate_slice_for_staging(&manifest, "abc", &disabled, Path::new("/tmp/iso")),
            Err(HotReloadError::SliceDisabled("slice-net".into()))
        );

        let bad_sha = LockedSliceEntry {
            enabled: true,
            ..disabled.clone()
        };
        assert!(matches!(
            validate_slice_for_staging(&manifest, "different", &bad_sha, Path::new("/tmp/iso")),
            Err(HotReloadError::Sha256Mismatch { .. })
        ));

        // Missing network capability approval -> CapabilityDenied.
        assert!(matches!(
            validate_slice_for_staging(&manifest, "abc", &bad_sha, Path::new("/tmp/iso")),
            Err(HotReloadError::CapabilityDenied(_))
        ));

        // With capability approved -> succeeds with scoped WasiCapabilityScope.
        approved.insert(Capability::NetworkDomains(vec!["api.local:443".into()]));
        let ok_lock = LockedSliceEntry {
            approved_capabilities: approved,
            ..bad_sha
        };
        let scope =
            validate_slice_for_staging(&manifest, "abc", &ok_lock, Path::new("/tmp/iso")).unwrap();
        assert!(scope.permits_domain("api.local:443"));
        assert!(!scope.permits_domain("evil.example:443"));
    }

    #[test]
    fn validate_slice_for_staging_rejects_path_traversal_slice_ids() {
        for bad_id in ["/", "../escape", "..", ".", ""] {
            let manifest = SliceManifest {
                id: bad_id.into(),
                version: "0.1.0".into(),
                description: String::new(),
                wasm_entry: Some("slice.wasm".into()),
                capabilities: vec![Capability::FsIsolated],
                elements: Vec::new(),
                naming_pools: Default::default(),
                projection_only: false,
                text_assets: Default::default(),
            };
            let lock = LockedSliceEntry {
                id: bad_id.into(),
                version: "0.1.0".into(),
                sha256: "abc".into(),
                enabled: true,
                approved_capabilities: BTreeSet::new(),
            };
            assert_eq!(
                validate_slice_for_staging(&manifest, "abc", &lock, Path::new("/tmp/iso")),
                Err(HotReloadError::InvalidSliceId(bad_id.into()))
            );
        }
    }
}
