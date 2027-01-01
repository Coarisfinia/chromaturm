use std::collections::{BTreeMap, BTreeSet};

use chromaturm_slice_sdk::{EntityId, RawTypedStore, SchemaTyped, TickOutput};
use lib_stat_contract::{
    StatChangedEvent, StatDefinition, StatEntrySnapshot, StatId, StatTableSnapshot,
    StatThresholdCrossedEvent, StatThresholdKind, entity_stat_snapshot_key,
};

use crate::state::{PawnStatsSlice, StatInstance};

impl PawnStatsSlice {
    pub(crate) fn ensure_entity_initialized(&mut self, entity: EntityId) -> bool {
        if let Some(table) = self.entities.get(&entity)
            && table.len() == self.definitions.len()
        {
            return false;
        }
        let table = self.entities.entry(entity).or_default();
        let before = table.len();
        for (&stat_id, def) in &self.definitions {
            table
                .entry(stat_id)
                .or_insert_with(|| StatInstance::new(def));
        }
        before == 0 || table.len() != before
    }

    pub(crate) fn remove_stat_definition(&mut self, stat_id: StatId) {
        self.definitions.remove(&stat_id);
        for table in self.entities.values_mut() {
            table.remove(&stat_id);
        }
    }

    pub(crate) fn emit_change_and_thresholds(
        out: &mut TickOutput,
        entity: EntityId,
        def: &StatDefinition,
        old_val: f32,
        new_val: f32,
    ) {
        if (new_val - old_val).abs() <= f32::EPSILON {
            return;
        }
        out.push_contract_event(&StatChangedEvent {
            entity,
            stat_id: def.stat_id,
            old_value: old_val,
            new_value: new_val,
            normalized: def.normalize(new_val),
        });

        if let Some(low) = def.low_threshold
            && old_val > low
            && new_val <= low
        {
            out.push_contract_event(&StatThresholdCrossedEvent {
                entity,
                stat_id: def.stat_id,
                threshold: StatThresholdKind::Low,
                value: new_val,
            });
        }
        if let Some(crit) = def.critical_threshold
            && old_val > crit
            && new_val <= crit
        {
            out.push_contract_event(&StatThresholdCrossedEvent {
                entity,
                stat_id: def.stat_id,
                threshold: StatThresholdKind::Critical,
                value: new_val,
            });
        }
        if let Some(high) = def.high_threshold
            && old_val < high
            && new_val >= high
        {
            out.push_contract_event(&StatThresholdCrossedEvent {
                entity,
                stat_id: def.stat_id,
                threshold: StatThresholdKind::High,
                value: new_val,
            });
        }

        let recovery_boundary = def.low_threshold.or(def.critical_threshold);
        if let Some(bound) = recovery_boundary
            && old_val <= bound
            && new_val > bound
        {
            out.push_contract_event(&StatThresholdCrossedEvent {
                entity,
                stat_id: def.stat_id,
                threshold: StatThresholdKind::Recovered,
                value: new_val,
            });
        }
    }

    pub(crate) fn handle_slice_unmounted(
        &mut self,
        unmounted_id: &str,
        out: &mut TickOutput,
        dirty_entities: &mut BTreeSet<EntityId>,
    ) -> bool {
        // 1. Remove any stat definitions owned by the unmounted slice.
        let owned_stats: Vec<StatId> = self
            .definitions
            .iter()
            .filter(|(_, def)| def.owner_slice == unmounted_id)
            .map(|(&id, _)| id)
            .collect();
        let removed_defs = !owned_stats.is_empty();
        for stat_id in owned_stats {
            self.remove_stat_definition(stat_id);
        }

        // 2. Strip any modifiers owned by the unmounted slice across all remaining stats.
        for (&entity, table) in &mut self.entities {
            for (&stat_id, inst) in table.iter_mut() {
                let before_len = inst.modifiers.len();
                inst.modifiers.retain(|(owner, _), _| owner != unmounted_id);
                if inst.modifiers.len() != before_len
                    && let Some(def) = self.definitions.get(&stat_id)
                {
                    let old_val = inst.last_effective;
                    let new_val = inst.effective_value(def);
                    inst.last_effective = new_val;
                    Self::emit_change_and_thresholds(out, entity, def, old_val, new_val);
                    dirty_entities.insert(entity);
                }
            }
        }
        removed_defs
    }

    fn encode_row(&self, table: &BTreeMap<StatId, StatInstance>) -> Vec<u8> {
        let mut entries = Vec::with_capacity(table.len());
        // The tables normally share a sorted key set. Fall back for partial restored tables.
        let mut defs = self.definitions.iter();
        for (&stat_id, inst) in table {
            if let Some(def) = defs
                .next()
                .filter(|(id, _)| **id == stat_id)
                .map(|(_, def)| def)
                .or_else(|| self.definitions.get(&stat_id))
            {
                let effective_value = inst.effective_value(def);
                entries.push(StatEntrySnapshot {
                    stat_id,
                    base_value: inst.base_value,
                    effective_value,
                    normalized: def.normalize(effective_value),
                    active_modifier_count: u16::try_from(inst.modifiers.len()).unwrap_or(u16::MAX),
                });
            }
        }
        StatTableSnapshot { entries }.encode()
    }

    fn publish_rows<'a>(
        &self,
        rows: impl Iterator<Item = (&'a EntityId, &'a BTreeMap<StatId, StatInstance>)>,
        store: &mut dyn RawTypedStore,
    ) {
        // Consecutive pawns often share all projected values. Reuse the last
        // encoded row only within this batch, where definitions are frozen.
        let mut previous = None;
        let mut encoded = Vec::new();
        let mut writes = Vec::new();
        for (&entity, table) in rows {
            if previous.is_none_or(|old| !same_projection(old, table)) {
                encoded = self.encode_row(table);
                previous = Some(table);
            }
            writes.push((
                entity_stat_snapshot_key(entity).to_header(),
                encoded.clone(),
            ));
            if writes.len() == 128 {
                store.publish_raw(std::mem::take(&mut writes));
            }
        }
        store.publish_raw(writes);
    }

    pub(crate) fn publish_snapshots(
        &mut self,
        dirty_entities: &BTreeSet<EntityId>,
        store: &mut dyn RawTypedStore,
    ) {
        if self.dirty_all_snapshots {
            self.publish_rows(self.entities.iter(), store);
            self.dirty_all_snapshots = false;
        } else {
            self.publish_rows(
                dirty_entities
                    .iter()
                    .filter_map(|id| self.entities.get_key_value(id)),
                store,
            );
        }
    }
}

// Compare every input to the projection in sum order, including signed zeros.
// Owner strings and remaining lifetimes are not fields of StatEntrySnapshot.
fn same_projection(a: &BTreeMap<StatId, StatInstance>, b: &BTreeMap<StatId, StatInstance>) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|((ka, x), (kb, y))| {
            ka == kb
                && x.base_value.to_bits() == y.base_value.to_bits()
                && x.modifiers.len() == y.modifiers.len()
                && x.modifiers
                    .values()
                    .zip(y.modifiers.values())
                    .all(|(m, n)| {
                        m.flat_delta.to_bits() == n.flat_delta.to_bits()
                            && m.max_delta.to_bits() == n.max_delta.to_bits()
                    })
        })
}
