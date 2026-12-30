//! Deterministic, copy-on-write [`SaveGameSnapshot`] data structures and atomic file helpers.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use chromaturm_slice_sdk::{ChunkCoord, CoreEvent, EntityId, Snapshot};

use crate::entity::EntityRecord;
use crate::fallback::EntityTombstone;
use crate::simulation::ReservationLease;
use crate::voxel::VoxelChunk;

use super::codec::{decode_save_bytes, encode_save_bytes, save_sha256_bytes, save_sha256_hex};
use super::{SAVE_FORMAT_VERSION, SaveError};

/// Deterministic snapshot of [`crate::EntityRegistry`], preserving generational slot state
/// and free-list order so entity allocation after restore matches uninterrupted runs.
#[derive(Debug, Clone, PartialEq)]
pub struct EntityRegistrySnapshot {
    pub slot_generations: Vec<u32>,
    pub free_indices: Vec<u32>,
    pub records: BTreeMap<EntityId, EntityRecord>,
}

/// One committed entry from [`crate::InMemoryTypedStore`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TypedStoreEntry {
    pub schema_hash: u64,
    pub payload: Vec<u8>,
}

/// Non-destructive dormant tombstone preserving an entity's original element ID and
/// slice-private serialized blob while its owning slice is unmounted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DormantTombstone {
    pub original_element_id: String,
    pub owner_slice_id: String,
    pub serialized_blob: Vec<u8>,
    pub resolved_fallback: String,
}

impl From<&EntityTombstone> for DormantTombstone {
    fn from(t: &EntityTombstone) -> Self {
        Self {
            original_element_id: t.original_element_id.clone(),
            owner_slice_id: t.owner_slice_id.clone(),
            serialized_blob: t.serialized_blob.clone(),
            resolved_fallback: t.resolved_fallback.clone(),
        }
    }
}

impl From<&DormantTombstone> for EntityTombstone {
    fn from(t: &DormantTombstone) -> Self {
        Self {
            original_element_id: t.original_element_id.clone(),
            owner_slice_id: t.owner_slice_id.clone(),
            serialized_blob: t.serialized_blob.clone(),
            resolved_fallback: t.resolved_fallback.clone(),
        }
    }
}

/// Complete, deterministically ordered, copy-on-write snapshot of a [`crate::Simulation`].
///
/// Capturing this snapshot on the simulation thread clones `Arc<VoxelChunk>` references
/// rather than deep-copying `32x32x32` voxel arrays, allowing `<1 ms` handoff to
/// [`super::AsyncAutosaveWorker`].
#[derive(Debug, Clone, PartialEq)]
pub struct SaveGameSnapshot {
    pub format_version: u32,
    pub tick: u64,
    pub config_tick_hz: u32,
    pub entities: EntityRegistrySnapshot,
    pub reservations: BTreeMap<EntityId, ReservationLease>,
    pub voxel_chunks: BTreeMap<ChunkCoord, Arc<VoxelChunk>>,
    pub typed_store: BTreeMap<(String, u64), TypedStoreEntry>,
    pub slice_snapshots: BTreeMap<String, Snapshot>,
    pub dormant_tombstones: BTreeMap<EntityId, Vec<DormantTombstone>>,
    pub dormant_slice_snapshots: BTreeMap<String, Snapshot>,
    pub pending_events: Vec<CoreEvent>,
}

impl SaveGameSnapshot {
    /// Encodes this snapshot into the canonical `CHROMATURM_SAVE_V1` binary envelope
    /// with an embedded FIPS 180-4 SHA-256 integrity digest.
    pub fn encode(&self) -> Vec<u8> {
        encode_save_bytes(self)
    }

    /// Decodes and validates a `CHROMATURM_SAVE_V1` binary envelope (magic, version, SHA-256).
    pub fn decode(bytes: &[u8]) -> Result<Self, SaveError> {
        decode_save_bytes(bytes)
    }

    /// Computes the canonical 32-byte SHA-256 digest of the encoded save envelope payload.
    pub fn sha256_bytes(&self) -> [u8; 32] {
        save_sha256_bytes(self)
    }

    /// Computes the canonical 64-char lowercase hex SHA-256 digest of this snapshot.
    pub fn sha256_hex(&self) -> String {
        save_sha256_hex(self)
    }

    /// Atomically encodes and writes this snapshot to `path` via `<path>.tmp` -> `rename`.
    /// Returns `(bytes_written, sha256_digest)`.
    pub fn save_to_file(&self, path: &Path) -> Result<(usize, [u8; 32]), SaveError> {
        if self.format_version != SAVE_FORMAT_VERSION {
            return Err(SaveError::UnsupportedVersion {
                found: self.format_version,
                expected: SAVE_FORMAT_VERSION,
            });
        }
        let encoded = self.encode();
        let mut digest = [0u8; 32];
        digest.copy_from_slice(&encoded[26..58]);
        write_atomic_bytes(path, &encoded)?;
        Ok((encoded.len(), digest))
    }

    /// Reads and validates a `CHROMATURM_SAVE_V1` file from disk.
    pub fn load_from_file(path: &Path) -> Result<Self, SaveError> {
        let bytes =
            fs::read(path).map_err(|e| SaveError::Io(format!("{}: {e}", path.display())))?;
        Self::decode(&bytes)
    }
}

/// Computes the sibling temporary path (`<path>.tmp`) used for atomic write-and-rename.
pub(crate) fn temp_path_for(path: &Path) -> PathBuf {
    let mut os = path.as_os_str().to_os_string();
    os.push(".tmp");
    PathBuf::from(os)
}

/// Atomically writes `bytes` to `path` by writing + syncing a sibling `.tmp` file and renaming.
pub(crate) fn write_atomic_bytes(path: &Path, bytes: &[u8]) -> Result<(), SaveError> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)
            .map_err(|e| SaveError::Io(format!("create_dir_all {}: {e}", parent.display())))?;
    }

    let tmp_path = temp_path_for(path);
    let write_res = (|| -> std::io::Result<()> {
        let mut file = File::create(&tmp_path)?;
        file.write_all(bytes)?;
        file.flush()?;
        file.sync_all()?;
        Ok(())
    })();

    if let Err(err) = write_res {
        let _ = fs::remove_file(&tmp_path);
        return Err(SaveError::Io(format!(
            "write {}: {err}",
            tmp_path.display()
        )));
    }

    if let Err(err) = fs::rename(&tmp_path, path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(SaveError::Io(format!(
            "rename {} -> {}: {err}",
            tmp_path.display(),
            path.display()
        )));
    }

    Ok(())
}
