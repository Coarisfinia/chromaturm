use chromaturm_slice_sdk::{ContractTopic, CoreEvent, ElementRegistration, Slice, SliceError};

use crate::fallback::EntityTombstone;
use crate::hot_reload::{AppliedSwapReport, StagedSliceOp, StagedSliceSwap};

use super::Simulation;

impl Simulation {
    pub(super) fn apply_staged_swap(
        &mut self,
        tick: u64,
        swap: StagedSliceSwap,
    ) -> AppliedSwapReport {
        let mut report = AppliedSwapReport {
            batch_id: swap.batch_id,
            tick,
            mounted: Vec::new(),
            unmounted: Vec::new(),
            errors: Vec::new(),
        };

        for op in swap.ops {
            match op {
                StagedSliceOp::Mount {
                    slice_id,
                    sha256: _,
                    scope,
                    manifest,
                    slice,
                } => {
                    if slice.id() != slice_id {
                        report.errors.push(format!(
                            "{slice_id}: staged slice id '{}' does not match expected '{slice_id}'",
                            slice.id()
                        ));
                        continue;
                    }
                    match self.mount_with_manifest(slice, manifest.as_deref()) {
                        Ok(()) => {
                            self.active_scopes.insert(slice_id.clone(), scope);
                            report.mounted.push(slice_id);
                        }
                        Err(err) => {
                            report.errors.push(format!("{slice_id}: {err}"));
                        }
                    }
                }
                StagedSliceOp::MountDataOnly {
                    slice_id,
                    sha256: _,
                    elements,
                    naming,
                    text_assets,
                } => {
                    self.apply_mount_data_only(slice_id.clone(), elements);
                    self.replace_assets(&slice_id, text_assets);
                    self.fallbacks.install_naming(&slice_id, naming);
                    report.mounted.push(slice_id);
                }
                StagedSliceOp::Unmount { slice_id } => {
                    self.apply_unmount_slice(&slice_id);
                    report.unmounted.push(slice_id);
                }
            }
        }

        report
    }

    fn register_slice_contracts(&mut self, slice: &dyn Slice) -> Result<(), SliceError> {
        let mut registered: Vec<ContractTopic> = Vec::new();
        for &topic in slice
            .published_contracts()
            .iter()
            .chain(slice.contract_subscriptions().iter())
            .chain(slice.handled_contract_commands().iter())
        {
            if let Err(err) = self.bus.register_contract(topic) {
                for prev in registered {
                    self.bus.unregister_contract(prev);
                }
                return Err(SliceError::new(err.to_string()));
            }
            registered.push(topic);
        }
        Ok(())
    }

    fn unregister_slice_contracts(&mut self, slice: &dyn Slice) {
        for &topic in slice
            .published_contracts()
            .iter()
            .chain(slice.contract_subscriptions().iter())
            .chain(slice.handled_contract_commands().iter())
        {
            self.bus.unregister_contract(topic);
        }
    }

    pub(super) fn restore_tombstones_for_slice(&mut self, slice_id: &str) {
        for entity in self.entities.iter_mut() {
            if let Some(tombstone) = &entity.tombstone
                && tombstone.owner_slice_id == slice_id
            {
                let resolved = self.fallbacks.resolve(&tombstone.original_element_id);
                if resolved.is_live() {
                    entity.element_id = tombstone.original_element_id.clone();
                    entity.active_element_id = resolved.active_id();
                    entity.tombstone = None;
                }
            }
        }
    }

    fn apply_mount_data_only(&mut self, slice_id: String, elements: Vec<ElementRegistration>) {
        let mut prev_blob = Vec::new();
        if let Some(pos) = self.slices.iter().position(|s| s.id() == slice_id) {
            let mut old = self.slices.remove(pos);
            self.unregister_slice_contracts(old.as_ref());
            if let Ok(snap) = old.save() {
                prev_blob = snap.payload.clone();
                self.dormant_slice_snapshots.insert(slice_id.clone(), snap);
            }
            old.on_unload();
            self.active_scopes.remove(&slice_id);
            self.perf.remove_slice(&slice_id);
            for entity in self.entities.iter_mut() {
                entity.expression_slots.remove(&slice_id);
            }
        }

        self.fallbacks.register_slice(&slice_id, elements.clone());
        self.data_only_elements.insert(slice_id.clone(), elements);
        self.reconcile_entities_after_slice_update(&slice_id, &prev_blob);
        self.bus.enqueue_next(CoreEvent::SliceMounted(slice_id));
    }

    fn reconcile_entities_after_slice_update(&mut self, slice_id: &str, serialized_blob: &[u8]) {
        self.restore_tombstones_for_slice(slice_id);

        for entity in self.entities.iter_mut() {
            let original = entity
                .tombstone
                .as_ref()
                .map_or(entity.element_id.as_str(), |t| {
                    t.original_element_id.as_str()
                })
                .to_string();
            if self.fallbacks.known_owner(&original) == Some(slice_id)
                && self.fallbacks.live_owner(&original).is_none()
            {
                let active_id = self.fallbacks.resolve(&original).active_id();
                entity.active_element_id = active_id.clone();
                if let Some(tomb) = &mut entity.tombstone {
                    tomb.resolved_fallback = active_id;
                } else {
                    entity.tombstone = Some(EntityTombstone {
                        original_element_id: original,
                        owner_slice_id: slice_id.to_string(),
                        serialized_blob: serialized_blob.to_vec(),
                        resolved_fallback: active_id,
                    });
                }
            }
        }
    }

    /// Install manifest-only content from native factories as well as executable components.
    pub fn mount_with_manifest(
        &mut self,
        mut slice: Box<dyn Slice>,
        manifest: Option<&crate::SliceManifest>,
    ) -> Result<(), SliceError> {
        let slice_id = slice.id().to_string();
        if manifest.is_some_and(|m| m.id != slice_id) {
            return Err(SliceError::new("manifest and slice ID mismatch"));
        }

        if let Some(manifest) = manifest.filter(|m| m.projection_only) {
            let mut display = self.display.clone();
            display.clear_owner(&slice_id);
            slice.on_load(&mut display.scoped(&slice_id))?;
            self.apply_unmount_slice(&slice_id);
            self.replace_assets(&slice_id, manifest.text_assets.clone());
            self.display = display;
            self.projectors.insert(slice_id, slice);
            return Ok(());
        }
        let replaced = if let Some(pos) = self.slices.iter().position(|s| s.id() == slice_id) {
            let old = self.slices.remove(pos);
            let old_snap = old.save().ok();
            self.unregister_slice_contracts(old.as_ref());
            Some((pos, old, old_snap))
        } else {
            None
        };

        if let Err(err) = self.register_slice_contracts(slice.as_ref()) {
            if let Some((pos, old, _)) = replaced {
                let _ = self.register_slice_contracts(old.as_ref());
                self.slices.insert(pos, old);
            }
            return Err(err);
        }

        let load_res = {
            let mut scoped = self.store.scoped(&slice_id);
            slice.on_load(&mut scoped)
        };
        if let Err(err) = load_res {
            self.unregister_slice_contracts(slice.as_ref());
            if let Some((pos, old, _)) = replaced {
                let _ = self.register_slice_contracts(old.as_ref());
                self.slices.insert(pos, old);
            }
            return Err(err);
        }

        let snapshot_to_restore = match &replaced {
            Some((_, _, Some(snap))) => Some(snap.clone()),
            _ => self.dormant_slice_snapshots.get(&slice_id).cloned(),
        };

        if let Some(saved) = snapshot_to_restore
            && let Err(err) = slice.load(saved)
        {
            slice.on_unload();
            self.unregister_slice_contracts(slice.as_ref());
            if let Some((pos, old, _)) = replaced {
                let _ = self.register_slice_contracts(old.as_ref());
                self.slices.insert(pos, old);
            }
            return Err(err);
        }

        self.dormant_slice_snapshots.remove(&slice_id);
        self.replace_assets(
            &slice_id,
            manifest.map(|m| m.text_assets.clone()).unwrap_or_default(),
        );
        self.data_only_elements.remove(&slice_id);
        let insert_pos = if let Some((pos, mut old, _)) = replaced {
            old.on_unload();
            self.fallbacks.unregister_slice(&slice_id);
            Some(pos)
        } else {
            None
        };

        let mut elements = slice.registered_elements();
        let mut naming = slice.naming_catalog();
        if let Some(m) = manifest {
            m.apply_elements(&mut elements);
            let extra = m.naming_catalog();
            naming.bindings.extend(extra.bindings);
            naming.pools.extend(extra.pools);
        }
        self.fallbacks.register_slice(&slice_id, elements);
        self.fallbacks.install_naming(&slice_id, naming);
        if let Some(pos) = insert_pos {
            self.slices.insert(pos, slice);
        } else {
            self.slices.push(slice);
        }

        self.reconcile_entities_after_slice_update(&slice_id, &[]);

        self.bus.enqueue_next(CoreEvent::SliceMounted(slice_id));
        Ok(())
    }

    pub(super) fn apply_unmount_slice(&mut self, slice_id: &str) {
        self.replace_assets(slice_id, Default::default());
        let blob = if let Some(pos) = self.slices.iter().position(|s| s.id() == slice_id) {
            let mut removed = self.slices.remove(pos);
            self.unregister_slice_contracts(removed.as_ref());
            let blob = removed
                .save()
                .map(|snap| {
                    let bytes = snap.payload.clone();
                    self.dormant_slice_snapshots
                        .insert(slice_id.to_string(), snap);
                    bytes
                })
                .unwrap_or_default();
            removed.on_unload();
            blob
        } else if self.data_only_elements.remove(slice_id).is_some() {
            Vec::new()
        } else {
            return;
        };

        self.active_scopes.remove(slice_id);
        self.perf.remove_slice(slice_id);
        let removed_elements = self.fallbacks.unregister_slice(slice_id);

        for entity in self.entities.iter_mut() {
            // Drop any expression slots owned by the unmounted slice.
            entity.expression_slots.remove(slice_id);

            let original = entity
                .tombstone
                .as_ref()
                .map_or(entity.element_id.as_str(), |t| {
                    t.original_element_id.as_str()
                })
                .to_string();

            let owned_by_removed = removed_elements.iter().any(|id| id == &original)
                || self.fallbacks.known_owner(&original) == Some(slice_id);

            if owned_by_removed {
                let resolved = self.fallbacks.resolve(&original);
                let active_id = resolved.active_id();
                entity.active_element_id = active_id.clone();
                if entity.tombstone.is_none() {
                    entity.tombstone = Some(EntityTombstone {
                        original_element_id: original,
                        owner_slice_id: slice_id.to_string(),
                        serialized_blob: blob.clone(),
                        resolved_fallback: active_id,
                    });
                } else if let Some(tomb) = &mut entity.tombstone {
                    tomb.resolved_fallback = active_id;
                }
            } else if entity.tombstone.is_some() {
                let resolved = self.fallbacks.resolve(&original);
                let active_id = resolved.active_id();
                entity.active_element_id = active_id.clone();
                if let Some(tomb) = &mut entity.tombstone {
                    tomb.resolved_fallback = active_id;
                }
            }
        }

        self.bus
            .enqueue_next(CoreEvent::SliceUnmounted(slice_id.to_string()));
    }
}
