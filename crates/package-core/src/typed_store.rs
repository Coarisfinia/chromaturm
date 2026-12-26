//! Tier 3 Strictly Typed KV-Store implementation with runtime `schema_hash` enforcement.

use std::collections::BTreeMap;

use chromaturm_slice_sdk::{RawTypedStore, StoreError, TypedKeyHeader};

#[derive(Debug, Clone, PartialEq, Eq)]
struct StoredEntry {
    schema_hash: u64,
    payload: Vec<u8>,
}

/// Deterministic in-memory implementation of [`TypedStore`].
///
/// Rejects any read, overwrite, or removal whose `schema_hash` does not match
/// the stored entry's `schema_hash`, preventing silent cross-slice corruption.
#[derive(Debug, Default, Clone)]
pub struct InMemoryTypedStore {
    entries: BTreeMap<(String, u64), StoredEntry>,
}

impl InMemoryTypedStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

impl RawTypedStore for InMemoryTypedStore {
    fn get_raw(&self, key: &TypedKeyHeader) -> Result<Option<Vec<u8>>, StoreError> {
        let lookup = (key.namespace.clone(), key.id);
        match self.entries.get(&lookup) {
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
        if let Some(existing) = self.entries.get(&lookup)
            && existing.schema_hash != key.schema_hash
        {
            return Err(StoreError::SchemaMismatch {
                expected: existing.schema_hash,
                found: key.schema_hash,
            });
        }
        self.entries.insert(
            lookup,
            StoredEntry {
                schema_hash: key.schema_hash,
                payload: value,
            },
        );
        Ok(())
    }

    fn remove_raw(&mut self, key: &TypedKeyHeader) -> Result<bool, StoreError> {
        let lookup = (key.namespace.clone(), key.id);
        if let Some(existing) = self.entries.get(&lookup)
            && existing.schema_hash != key.schema_hash
        {
            return Err(StoreError::SchemaMismatch {
                expected: key.schema_hash,
                found: existing.schema_hash,
            });
        }
        Ok(self.entries.remove(&lookup).is_some())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chromaturm_slice_sdk::{SchemaTyped, TypedKey, TypedStore};

    #[test]
    fn rejects_runtime_schema_hash_mismatch_on_read_write_and_remove() {
        let mut store = InMemoryTypedStore::new();
        let key_u32 = TypedKey::<u32>::new("shared", 42);
        let key_string = TypedKey::<String>::new("shared", 42);

        store.set(key_u32, &99_u32).unwrap();
        assert_eq!(store.get(key_u32).unwrap(), Some(99));

        // Reading the same (namespace, id) with a different type fails immediately.
        assert_eq!(
            store.get(key_string),
            Err(StoreError::SchemaMismatch {
                expected: String::SCHEMA_HASH,
                found: u32::SCHEMA_HASH,
            })
        );

        // Overwriting with a conflicting schema also fails immediately.
        assert_eq!(
            store.set(key_string, &"bad".to_string()),
            Err(StoreError::SchemaMismatch {
                expected: u32::SCHEMA_HASH,
                found: String::SCHEMA_HASH,
            })
        );

        // Removing with the wrong schema is rejected; removing with the right schema succeeds.
        assert!(matches!(
            store.remove(key_string),
            Err(StoreError::SchemaMismatch { .. })
        ));
        assert!(store.remove(key_u32).unwrap());
        assert_eq!(store.get(key_u32).unwrap(), None);
    }
}
