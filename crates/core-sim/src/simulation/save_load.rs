//! `Simulation` save/load capture, restoration, and dormant tombstone management.

use std::collections::BTreeMap;

use chromaturm_slice_sdk::{EntityId, Snapshot};

use crate::fallback::EntityTombstone;
use crate::save::{
    DormantTombstone, EntityRegistrySnapshot, SAVE_FORMAT_VERSION, SaveError, SaveGameSnapshot,
    TypedStoreEntry,
};

use super::Simulation;

impl Simulation {
    /// Captures a fast, copy-on-write [`SaveGameSnapshot`] of the entire simulation state.
    ///
    /// Clones `Arc<VoxelChunk>` references rather than deep-copying `32x32x32` voxel arrays,
    /// keeping sim-thread capture time well under `<1 ms` so it can be handed off directly
    /// to [`crate::AsyncAutosaveWorker`].
    pub fn capture_save_snapshot(&self) -> SaveGameSnapshot {
        self.try_capture_save_snapshot()
            .expect("mounted slice save() failed during capture_save_snapshot")
    }

    /// Fallible variant of [`Self::capture_save_snapshot`] that surfaces any mounted slice
    /// [`crate::Slice::save`] error as [`SaveError::SliceSaveFailed`].
    pub fn try_capture_save_snapshot(&self) -> Result<SaveGameSnapshot, SaveError> {
        let mut records = BTreeMap::new();
        let mut dormant_tombstones: BTreeMap<EntityId, Vec<DormantTombstone>> = BTreeMap::new();

        for record in self.entities.iter() {
            records.insert(record.id, record.clone());
            if let Some(tomb) = &record.tombstone {
                dormant_tombstones
                    .entry(record.id)
                    .or_default()
                    .push(DormantTombstone::from(tomb));
            }
        }

        let entities = EntityRegistrySnapshot {
            slot_generations: self.entities.slot_generations(),
            free_indices: self.entities.free_indices(),
            records,
        };

        let voxel_chunks = self.voxels.chunks_cow_snapshot();

        let typed_store = self
            .store
            .export_committed()
            .into_iter()
            .map(|(k, (schema_hash, payload))| {
                (
                    k,
                    TypedStoreEntry {
                        schema_hash,
                        payload,
                    },
                )
            })
            .collect();

        let mut slice_snapshots: BTreeMap<String, Snapshot> = BTreeMap::new();
        for slice in &self.slices {
            let snap = slice.save().map_err(|err| SaveError::SliceSaveFailed {
                slice_id: slice.id().to_string(),
                message: err.to_string(),
            })?;
            slice_snapshots.insert(slice.id().to_string(), snap);
        }

        Ok(SaveGameSnapshot {
            format_version: SAVE_FORMAT_VERSION,
            tick: self.tick,
            config_tick_hz: self.config.tick_hz,
            entities,
            reservations: self.reservations.clone(),
            voxel_chunks,
            typed_store,
            slice_snapshots,
            dormant_tombstones,
            dormant_slice_snapshots: self.dormant_slice_snapshots.clone(),
            pending_events: self.bus.next_tick_events().to_vec(),
        })
    }

    /// Decodes a `CHROMATURM_SAVE_V1` binary save envelope (validating magic, version, and
    /// SHA-256 integrity) and restores it into this [`Simulation`].
    pub fn restore_save_bytes(&mut self, bytes: &[u8]) -> Result<(), SaveError> {
        let snapshot = SaveGameSnapshot::decode(bytes)?;
        self.restore_save_snapshot(&snapshot)
    }

    /// Restores Core tables, `TypedStore`, dormant tombstones, and mounted slice snapshots
    /// from a validated [`SaveGameSnapshot`].
    pub fn restore_save_snapshot(&mut self, snapshot: &SaveGameSnapshot) -> Result<(), SaveError> {
        if snapshot.format_version != SAVE_FORMAT_VERSION {
            return Err(SaveError::UnsupportedVersion {
                found: snapshot.format_version,
                expected: SAVE_FORMAT_VERSION,
            });
        }

        for (&id, record) in &snapshot.entities.records {
            if record.id != id {
                return Err(SaveError::InvalidData("entity record key/id mismatch"));
            }
            let Some(&slot_gen) = snapshot.entities.slot_generations.get(id.index as usize) else {
                return Err(SaveError::InvalidData("entity index out of slot range"));
            };
            if slot_gen != id.generation {
                return Err(SaveError::InvalidData(
                    "entity generation does not match slot table",
                ));
            }
        }

        // Validate and prepare slice snapshots for currently mounted slices before mutating core state.
        let mut mounted_restores: Vec<(usize, Snapshot)> = Vec::new();
        let mut unmounted_slice_snapshots: BTreeMap<String, Snapshot> =
            snapshot.dormant_slice_snapshots.clone();

        for (slice_id, snap) in &snapshot.slice_snapshots {
            if let Some(pos) = self.slices.iter().position(|s| s.id() == slice_id) {
                mounted_restores.push((pos, snap.clone()));
            } else if !self.data_only_elements.contains_key(slice_id) {
                unmounted_slice_snapshots.insert(slice_id.clone(), snap.clone());
            }
        }

        // Also check if any currently mounted slice had a dormant snapshot in the save
        // (e.g. player re-mounted a previously missing slice before loading the save).
        for (pos, slice) in self.slices.iter().enumerate() {
            let sid = slice.id();
            if !snapshot.slice_snapshots.contains_key(sid)
                && let Some(dormant_snap) = unmounted_slice_snapshots.remove(sid)
            {
                mounted_restores.push((pos, dormant_snap));
            }
        }

        // Apply slice `load()` calls.
        for (pos, snap) in mounted_restores {
            let slice_id = self.slices[pos].id().to_string();
            self.slices[pos]
                .load(snap)
                .map_err(|err| SaveError::SliceLoadFailed {
                    slice_id,
                    message: err.to_string(),
                })?;
        }

        // Restore Core tables atomically.
        self.tick = snapshot.tick;
        self.accumulator = 0.0;
        self.last_rig_hashes.clear();

        // Reconcile entity records with explicit `dormant_tombstones` map from snapshot.
        let mut records = snapshot.entities.records.clone();
        for (&entity_id, tombstones) in &snapshot.dormant_tombstones {
            if let Some(record) = records.get_mut(&entity_id)
                && record.tombstone.is_none()
                && let Some(primary) = tombstones.first()
            {
                record.tombstone = Some(EntityTombstone::from(primary));
            }
        }

        self.entities.restore_from_raw(
            &snapshot.entities.slot_generations,
            &snapshot.entities.free_indices,
            &records,
        );
        self.reservations = snapshot.reservations.clone();
        self.voxels.restore_from_chunks(&snapshot.voxel_chunks);
        self.rebuild_spatial();

        let kv_entries = snapshot
            .typed_store
            .iter()
            .map(|(k, v)| (k.clone(), (v.schema_hash, v.payload.clone())))
            .collect();
        self.store.replace_committed(kv_entries);
        self.bus
            .replace_next_tick_events(snapshot.pending_events.clone());
        self.dormant_slice_snapshots = unmounted_slice_snapshots;
        self.external_commands.clear();
        self.last_swap_reports.clear();
        self.last_contract_errors.clear();

        // Reconcile tombstones against currently mounted slices:
        // 1. Revive any tombstoned entities whose owning slice is now mounted.
        let mounted_ids: Vec<String> = self
            .slices
            .iter()
            .map(|s| s.id().to_string())
            .chain(self.data_only_elements.keys().cloned())
            .collect();
        for sid in &mounted_ids {
            self.restore_tombstones_for_slice(sid);
        }

        // 2. Gracefully tombstone any entity whose element belonged to a slice missing in this sim.
        for entity in self.entities.iter_mut() {
            if entity.tombstone.is_none() && self.fallbacks.live_owner(&entity.element_id).is_none()
            {
                let resolved = self.fallbacks.resolve(&entity.element_id);
                if !resolved.is_live() {
                    let active_id = resolved.active_id();
                    if let Some(owner) = self
                        .fallbacks
                        .known_owner(&entity.element_id)
                        .map(str::to_string)
                    {
                        let blob = self
                            .dormant_slice_snapshots
                            .get(&owner)
                            .map(|s| s.payload.clone())
                            .unwrap_or_default();
                        entity.active_element_id = active_id.clone();
                        entity.tombstone = Some(EntityTombstone {
                            original_element_id: entity.element_id.clone(),
                            owner_slice_id: owner,
                            serialized_blob: blob,
                            resolved_fallback: active_id,
                        });
                    }
                }
            }
        }

        Ok(())
    }

    /// Explicitly strips dormant tombstones and dormant slice snapshots for `slice_id`
    /// (or all missing slices when `slice_id` is `None`), committing affected entities
    /// permanently to their resolved fallback element IDs.
    pub fn purge_dormant_tombstones(&mut self, slice_id: Option<&str>) -> usize {
        match slice_id {
            Some(target) => {
                self.dormant_slice_snapshots.remove(target);
            }
            None => {
                self.dormant_slice_snapshots.clear();
            }
        }
        self.entities.purge_tombstones_for_slice(slice_id)
    }

    /// Returns the currently preserved dormant slice snapshots keyed by `slice_id`.
    pub fn dormant_slice_snapshots(&self) -> &BTreeMap<String, Snapshot> {
        &self.dormant_slice_snapshots
    }
}
