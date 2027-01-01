//! Tier 3 Strictly Typed KV-Store implementation with:
//! - Runtime `schema_hash` enforcement
//! - Per-namespace write isolation (`ScopedTypedStore`)
//! - Double-buffered per-tick reads (`begin_tick` / `commit_tick`)
//! - Namespace-owner schema migration (`get_raw_any_schema` / `remove_any_schema`)

use std::collections::BTreeMap;

use chromaturm_slice_sdk::{RawTypedStore, StoreError, TypedKeyHeader, canonical_slice_namespace};

#[derive(Debug, Clone, PartialEq, Eq)]
struct StoredEntry {
    schema_hash: u64,
    payload: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum StagedWrite {
    Set(StoredEntry),
    Remove,
}

/// Deterministic work summary returned by [`InMemoryTypedStore::commit_tick`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct KvCommitStats {
    /// Total staged writes (sets + removes) committed at the tick boundary.
    pub writes: u64,
    /// Total deterministic serialized bytes committed (namespace + key id + schema hash + payload).
    pub bytes_written: u64,
}

/// Deterministic in-memory implementation of [`chromaturm_slice_sdk::TypedStore`].
///
/// - Rejects any read, overwrite, or removal whose `schema_hash` does not match
///   the stored entry's `schema_hash`.
/// - Supports double-buffered per-tick reads: between [`Self::begin_tick`] and
///   [`Self::commit_tick`], reads always observe the frozen tick-start snapshot
///   while writes stage into a per-tick buffer committed atomically at tick end.
#[derive(Debug, Default, Clone)]
pub struct InMemoryTypedStore {
    committed: BTreeMap<(String, u64), StoredEntry>,
    staged: BTreeMap<(String, u64), StagedWrite>,
    in_tick: bool,
}

impl InMemoryTypedStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub(crate) fn clear_owner(&mut self, id: &str) {
        let canonical = canonical_slice_namespace(id);
        self.committed
            .retain(|(namespace, _), _| namespace != id && namespace != &canonical);
        self.staged
            .retain(|(namespace, _), _| namespace != id && namespace != &canonical);
    }

    pub fn len(&self) -> usize {
        self.committed.len()
    }

    pub fn is_empty(&self) -> bool {
        self.committed.is_empty()
    }

    /// Freezes reads to the committed snapshot and buffers writes until [`Self::commit_tick`].
    pub fn begin_tick(&mut self) {
        self.staged.clear();
        self.in_tick = true;
    }

    /// Atomically commits all staged writes from the completed tick into the committed snapshot
    /// and returns deterministic write & byte counts for telemetry.
    pub fn commit_tick(&mut self) -> KvCommitStats {
        let pending = std::mem::take(&mut self.staged);
        let mut stats = KvCommitStats::default();
        for (key, op) in pending {
            stats.writes = stats.writes.saturating_add(1);
            let key_header_bytes = (key.0.len() as u64).saturating_add(8);
            match op {
                StagedWrite::Set(entry) => {
                    let entry_bytes = key_header_bytes
                        .saturating_add(8)
                        .saturating_add(entry.payload.len() as u64);
                    stats.bytes_written = stats.bytes_written.saturating_add(entry_bytes);
                    self.committed.insert(key, entry);
                }
                StagedWrite::Remove => {
                    stats.bytes_written = stats.bytes_written.saturating_add(key_header_bytes);
                    self.committed.remove(&key);
                }
            }
        }
        self.in_tick = false;
        stats
    }

    /// Returns a namespace-isolated view for `slice_id` enforcing write/migration isolation.
    pub fn scoped<'a>(&'a mut self, slice_id: &str) -> ScopedTypedStore<'a> {
        ScopedTypedStore::new(self, slice_id)
    }

    /// Exports all committed entries in deterministic `(namespace, id)` order for snapshotting.
    pub(crate) fn export_committed(&self) -> BTreeMap<(String, u64), (u64, Vec<u8>)> {
        self.committed
            .iter()
            .map(|(k, v)| (k.clone(), (v.schema_hash, v.payload.clone())))
            .collect()
    }

    /// Replaces all committed entries and clears staged writes when restoring a save snapshot.
    pub(crate) fn replace_committed(&mut self, entries: BTreeMap<(String, u64), (u64, Vec<u8>)>) {
        self.staged.clear();
        self.in_tick = false;
        self.committed = entries
            .into_iter()
            .map(|(k, (schema_hash, payload))| {
                (
                    k,
                    StoredEntry {
                        schema_hash,
                        payload,
                    },
                )
            })
            .collect();
    }

    /// Returns the effective current schema hash for write-side validation
    /// (checking staged ops first when inside a tick, then committed state).
    fn effective_entry_for_write(&self, lookup: &(String, u64)) -> Option<&StoredEntry> {
        if self.in_tick
            && let Some(staged) = self.staged.get(lookup)
        {
            return match staged {
                StagedWrite::Set(entry) => Some(entry),
                StagedWrite::Remove => None,
            };
        }
        self.committed.get(lookup)
    }
}

impl RawTypedStore for InMemoryTypedStore {
    fn get_raw(&self, key: &TypedKeyHeader) -> Result<Option<Vec<u8>>, StoreError> {
        // Double-buffered read: always reads the frozen committed snapshot.
        let lookup = (key.namespace.clone(), key.id);
        match self.committed.get(&lookup) {
            None => Ok(None),
            Some(entry) if entry.schema_hash == key.schema_hash => Ok(Some(entry.payload.clone())),
            Some(entry) => Err(StoreError::SchemaMismatch {
                expected: key.schema_hash,
                found: entry.schema_hash,
            }),
        }
    }

    fn set_raw(&mut self, key: &TypedKeyHeader, value: Vec<u8>) -> Result<(), StoreError> {
        let lookup = (key.namespace.clone(), key.id);
        if let Some(existing) = self.effective_entry_for_write(&lookup)
            && existing.schema_hash != key.schema_hash
        {
            return Err(StoreError::SchemaMismatch {
                expected: existing.schema_hash,
                found: key.schema_hash,
            });
        }
        let entry = StoredEntry {
            schema_hash: key.schema_hash,
            payload: value,
        };
        if self.in_tick {
            self.staged.insert(lookup, StagedWrite::Set(entry));
        } else {
            self.committed.insert(lookup, entry);
        }
        Ok(())
    }

    fn remove_raw(&mut self, key: &TypedKeyHeader) -> Result<bool, StoreError> {
        let lookup = (key.namespace.clone(), key.id);
        let existed = match self.effective_entry_for_write(&lookup) {
            Some(existing) if existing.schema_hash != key.schema_hash => {
                return Err(StoreError::SchemaMismatch {
                    expected: key.schema_hash,
                    found: existing.schema_hash,
                });
            }
            Some(_) => true,
            None => false,
        };

        if self.in_tick {
            if existed {
                self.staged.insert(lookup, StagedWrite::Remove);
            }
            Ok(existed)
        } else {
            Ok(self.committed.remove(&lookup).is_some())
        }
    }

    fn get_raw_any_schema(
        &self,
        namespace: &str,
        id: u64,
    ) -> Result<Option<(u64, Vec<u8>)>, StoreError> {
        let lookup = (namespace.to_string(), id);
        Ok(self
            .committed
            .get(&lookup)
            .map(|entry| (entry.schema_hash, entry.payload.clone())))
    }

    fn remove_any_schema(&mut self, namespace: &str, id: u64) -> Result<bool, StoreError> {
        let lookup = (namespace.to_string(), id);
        let existed = self.effective_entry_for_write(&lookup).is_some();
        if self.in_tick {
            if existed {
                self.staged.insert(lookup, StagedWrite::Remove);
            }
            Ok(existed)
        } else {
            Ok(self.committed.remove(&lookup).is_some())
        }
    }
}

/// Namespace-isolated [`RawTypedStore`] handle passed to a single slice during
/// `on_load` and `on_tick`.
///
/// - **Reads (`get_raw`)**: permitted across any namespace from the frozen tick snapshot.
/// - **Writes (`set_raw`, `remove_raw`) & Migrations (`get_raw_any_schema`, `remove_any_schema`)**:
///   restricted strictly to the owning slice's namespace (`slice_id` or its canonical
///   snake_case form `slice_id.replace('-', "_")`); foreign namespaces return
///   [`StoreError::PermissionDenied`].
#[derive(Debug)]
pub struct ScopedTypedStore<'a> {
    inner: &'a mut InMemoryTypedStore,
    slice_id: String,
    canonical_namespace: String,
}

impl<'a> ScopedTypedStore<'a> {
    pub fn new(inner: &'a mut InMemoryTypedStore, slice_id: &str) -> Self {
        Self {
            inner,
            slice_id: slice_id.to_string(),
            canonical_namespace: canonical_slice_namespace(slice_id),
        }
    }

    fn owns_namespace(&self, namespace: &str) -> bool {
        namespace == self.slice_id || namespace == self.canonical_namespace
    }
}

impl RawTypedStore for ScopedTypedStore<'_> {
    fn get_raw(&self, key: &TypedKeyHeader) -> Result<Option<Vec<u8>>, StoreError> {
        self.inner.get_raw(key)
    }

    fn set_raw(&mut self, key: &TypedKeyHeader, value: Vec<u8>) -> Result<(), StoreError> {
        if !self.owns_namespace(&key.namespace) {
            return Err(StoreError::PermissionDenied);
        }
        self.inner.set_raw(key, value)
    }

    fn remove_raw(&mut self, key: &TypedKeyHeader) -> Result<bool, StoreError> {
        if !self.owns_namespace(&key.namespace) {
            return Err(StoreError::PermissionDenied);
        }
        self.inner.remove_raw(key)
    }

    fn get_raw_any_schema(
        &self,
        namespace: &str,
        id: u64,
    ) -> Result<Option<(u64, Vec<u8>)>, StoreError> {
        if !self.owns_namespace(namespace) {
            return Err(StoreError::PermissionDenied);
        }
        self.inner.get_raw_any_schema(namespace, id)
    }

    fn remove_any_schema(&mut self, namespace: &str, id: u64) -> Result<bool, StoreError> {
        if !self.owns_namespace(namespace) {
            return Err(StoreError::PermissionDenied);
        }
        self.inner.remove_any_schema(namespace, id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chromaturm_slice_sdk::{CodecError, SchemaTyped, TypedKey, TypedStore};

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct CounterV1(u32);

    impl SchemaTyped for CounterV1 {
        const SCHEMA_NAME: &'static str = "chromaturm:test/counter:v1";

        fn encode(&self) -> Vec<u8> {
            self.0.to_le_bytes().to_vec()
        }

        fn decode(bytes: &[u8]) -> Result<Self, CodecError> {
            if bytes.len() != 4 {
                return Err(CodecError::UnexpectedEof);
            }
            Ok(Self(u32::from_le_bytes(bytes.try_into().unwrap())))
        }
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct CounterV2 {
        value: u64,
        upgraded: bool,
    }

    impl SchemaTyped for CounterV2 {
        const SCHEMA_NAME: &'static str = "chromaturm:test/counter:v2";

        fn encode(&self) -> Vec<u8> {
            let mut out = Vec::with_capacity(9);
            out.extend_from_slice(&self.value.to_le_bytes());
            out.push(u8::from(self.upgraded));
            out
        }

        fn decode(bytes: &[u8]) -> Result<Self, CodecError> {
            if bytes.len() != 9 {
                return Err(CodecError::UnexpectedEof);
            }
            Ok(Self {
                value: u64::from_le_bytes(bytes[0..8].try_into().unwrap()),
                upgraded: bytes[8] != 0,
            })
        }
    }

    #[test]
    fn rejects_runtime_schema_hash_mismatch_on_read_write_and_remove() {
        let mut store = InMemoryTypedStore::new();
        let key_u32 = TypedKey::<u32>::new("shared", 42);
        let key_string = TypedKey::<String>::new("shared", 42);

        store.set(key_u32, &99_u32).unwrap();
        assert_eq!(store.get(key_u32).unwrap(), Some(99));

        assert_eq!(
            store.get(key_string),
            Err(StoreError::SchemaMismatch {
                expected: String::SCHEMA_HASH,
                found: u32::SCHEMA_HASH,
            })
        );

        assert_eq!(
            store.set(key_string, &"bad".to_string()),
            Err(StoreError::SchemaMismatch {
                expected: u32::SCHEMA_HASH,
                found: String::SCHEMA_HASH,
            })
        );

        assert!(matches!(
            store.remove(key_string),
            Err(StoreError::SchemaMismatch { .. })
        ));
        assert!(store.remove(key_u32).unwrap());
        assert_eq!(store.get(key_u32).unwrap(), None);
    }

    #[test]
    fn enforces_per_namespace_write_and_migration_isolation() {
        let mut store = InMemoryTypedStore::new();
        let alpha_key = TypedKey::<u32>::new("slice_alpha", 1);
        let beta_key = TypedKey::<u32>::new("slice_beta", 1);

        {
            let mut alpha = store.scoped("slice-alpha");
            alpha.set(alpha_key, &7).unwrap();
            assert_eq!(alpha.set(beta_key, &99), Err(StoreError::PermissionDenied));
            assert_eq!(alpha.remove(beta_key), Err(StoreError::PermissionDenied));
            assert_eq!(
                alpha.get_raw_any_schema("slice_beta", 1),
                Err(StoreError::PermissionDenied)
            );
            assert_eq!(
                alpha.remove_any_schema("slice_beta", 1),
                Err(StoreError::PermissionDenied)
            );
        }

        // Foreign slice CAN read alpha's key read-only, but cannot mutate or delete it.
        {
            let mut beta = store.scoped("slice-beta");
            assert_eq!(beta.get(alpha_key).unwrap(), Some(7));
            assert_eq!(beta.set(alpha_key, &100), Err(StoreError::PermissionDenied));
            assert_eq!(beta.remove(alpha_key), Err(StoreError::PermissionDenied));
        }
    }

    #[test]
    fn double_buffered_reads_freeze_tick_snapshot_until_commit() {
        let mut store = InMemoryTypedStore::new();
        let key = TypedKey::<u32>::new("slice_alpha", 1);
        store.set(key, &10).unwrap();

        store.begin_tick();
        {
            let mut alpha = store.scoped("slice-alpha");
            assert_eq!(alpha.get(key).unwrap(), Some(10));
            alpha.set(key, &42).unwrap();
            // Still observes frozen tick-start snapshot!
            assert_eq!(alpha.get(key).unwrap(), Some(10));
        }
        {
            // Another slice later in load order also sees the exact same frozen snapshot.
            let beta = store.scoped("slice-beta");
            assert_eq!(beta.get(key).unwrap(), Some(10));
        }

        store.commit_tick();
        assert_eq!(store.get(key).unwrap(), Some(42));
    }

    #[test]
    fn namespace_owner_migrates_v1_entry_to_v2_without_schema_mismatch_brick() {
        let mut store = InMemoryTypedStore::new();
        let v1_key = TypedKey::<CounterV1>::new("slice_alpha", 7);
        let v2_key = TypedKey::<CounterV2>::new("slice_alpha", 7);

        store.set(v1_key, &CounterV1(123)).unwrap();

        // Direct read as v2 fails with SchemaMismatch until migrated.
        assert!(matches!(
            store.get(v2_key),
            Err(StoreError::SchemaMismatch { .. })
        ));

        // Foreign slice cannot migrate alpha's entry.
        {
            let mut intruder = store.scoped("slice-beta");
            assert_eq!(
                intruder.migrate::<CounterV1, CounterV2, _>("slice_alpha", 7, |old| CounterV2 {
                    value: u64::from(old.0),
                    upgraded: true,
                }),
                Err(StoreError::PermissionDenied)
            );
        }

        // Owning slice migrates cleanly inside a double-buffered tick!
        store.begin_tick();
        {
            let mut owner = store.scoped("slice-alpha");
            let migrated = owner
                .migrate::<CounterV1, CounterV2, _>("slice_alpha", 7, |old| CounterV2 {
                    value: u64::from(old.0),
                    upgraded: true,
                })
                .unwrap();
            assert!(migrated);
        }
        store.commit_tick();

        assert_eq!(
            store.get(v2_key).unwrap(),
            Some(CounterV2 {
                value: 123,
                upgraded: true,
            })
        );
    }
}
