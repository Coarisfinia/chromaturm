use std::collections::BTreeMap;

use chromaturm_slice_sdk::{EntityId, SliceError, Snapshot};
use lib_stat_contract::{ByteReader, StatDefinition, StatId, StatKey, StatTag};

const SNAPSHOT_VERSION: u32 = 5;
pub(crate) const MAX_SNAPSHOT_DEFS: usize = 4096;
const MAX_SNAPSHOT_ENTITIES: usize = 65_536;
pub(crate) const MAX_SNAPSHOT_MODIFIERS: usize = 256;

/// One active named modifier attached to an entity's stat instance.
#[derive(Debug, Clone, PartialEq)]
pub struct StatModifier {
    pub modifier_id: String,
    pub flat_delta: f32,
    /// Additive ceiling adjustment applied to `StatDefinition::max_value` while active.
    pub max_delta: f32,
    /// Remaining ticks before automatic expiry (`None` = permanent until removed or owner unmounted).
    pub remaining_ticks: Option<u32>,
    pub owner_slice: String,
}

/// Per-entity state for one registered stat.
///
/// Modifiers are keyed by `(owner_slice, modifier_id)` so independent slices can never
/// collide with, overwrite, or strip each other's modifiers.
#[derive(Debug, Clone, PartialEq)]
pub struct StatInstance {
    pub base_value: f32,
    pub modifiers: BTreeMap<(String, String), StatModifier>,
    pub last_effective: f32,
}

impl StatInstance {
    pub(crate) fn new(def: &StatDefinition) -> Self {
        let initial = def.clamp(def.default_value);
        Self {
            base_value: initial,
            modifiers: BTreeMap::new(),
            last_effective: initial,
        }
    }

    /// Computes the effective upper bound: `(def.max_value + sum(modifiers.max_delta)).max(def.min_value)`.
    pub fn effective_max(&self, def: &StatDefinition) -> f32 {
        let max_delta_sum: f32 = self.modifiers.values().map(|m| m.max_delta).sum();
        (def.max_value + max_delta_sum).max(def.min_value)
    }

    /// Computes effective value: `(base_value + sum(modifiers.flat_delta)).clamp(def.min_value, effective_max)`.
    pub fn effective_value(&self, def: &StatDefinition) -> f32 {
        let delta_sum: f32 = self.modifiers.values().map(|m| m.flat_delta).sum();
        let effective_max = self.effective_max(def);
        (self.base_value + delta_sum).clamp(def.min_value, effective_max)
    }
}

/// Domain-agnostic abstract stat ledger slice.
#[derive(Debug, Default)]
pub struct PawnStatsSlice {
    pub(crate) definitions: BTreeMap<StatId, StatDefinition>,
    pub(crate) entities: BTreeMap<EntityId, BTreeMap<StatId, StatInstance>>,
    pub(crate) rejected_collisions: u64,
    /// 8-byte hash of the last emitted `RegisterUiPanelCmd` payload (prevents redundant
    /// bus traffic without caching any duplicate stat state in the UI layer).
    pub(crate) last_emitted_ui_hash: Option<u64>,
    /// Focused pawn for which `last_emitted_ui_hash` was projected.
    pub(crate) last_focused_pawn: Option<EntityId>,
    /// Forces a full Tier 3 snapshot republish on the next tick (e.g. after `load()` or
    /// stat definition add/remove).
    pub(crate) dirty_all_snapshots: bool,
    /// Recompute static values on the tick following a load or definition change.
    pub(crate) recheck_bounds: bool,
}

impl PawnStatsSlice {
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns all currently registered stat definitions.
    pub fn definitions(&self) -> &BTreeMap<StatId, StatDefinition> {
        &self.definitions
    }

    /// Returns the count of rejected [`StatId`] hash collisions detected during registration.
    pub fn rejected_collisions(&self) -> u64 {
        self.rejected_collisions
    }

    /// Returns the live [`StatInstance`] for `(entity, key)`, if tracked.
    pub fn stat_instance<S: StatTag>(
        &self,
        entity: EntityId,
        key: StatKey<S>,
    ) -> Option<&StatInstance> {
        self.entities.get(&entity)?.get(&key.id())
    }

    /// Returns the effective value for `(entity, key)`, if tracked and registered.
    pub fn effective_value<S: StatTag>(&self, entity: EntityId, key: StatKey<S>) -> Option<f32> {
        let id = key.id();
        let def = self.definitions.get(&id)?;
        let inst = self.entities.get(&entity)?.get(&id)?;
        Some(inst.effective_value(def))
    }

    pub(crate) fn save_snapshot(&self) -> Result<Snapshot, SliceError> {
        let mut out = Vec::with_capacity(256);

        let def_count = u32::try_from(self.definitions.len())
            .map_err(|_| SliceError::new("too many stat definitions"))?;
        out.extend_from_slice(&def_count.to_le_bytes());
        for def in self.definitions.values() {
            def.encode_bytes(&mut out);
        }

        let entity_count = u32::try_from(self.entities.len())
            .map_err(|_| SliceError::new("too many tracked entities"))?;
        out.extend_from_slice(&entity_count.to_le_bytes());
        for (&entity, table) in &self.entities {
            out.extend_from_slice(&entity.to_u64().to_le_bytes());
            let stat_count = u32::try_from(table.len())
                .map_err(|_| SliceError::new("too many stats per entity"))?;
            out.extend_from_slice(&stat_count.to_le_bytes());
            for (&stat_id, inst) in table {
                out.extend_from_slice(&stat_id.as_u64().to_le_bytes());
                out.extend_from_slice(&inst.base_value.to_le_bytes());
                out.extend_from_slice(&inst.last_effective.to_le_bytes());
                let mod_count = u32::try_from(inst.modifiers.len())
                    .map_err(|_| SliceError::new("too many modifiers per stat"))?;
                out.extend_from_slice(&mod_count.to_le_bytes());
                for modifier in inst.modifiers.values() {
                    write_str(&mut out, &modifier.modifier_id);
                    out.extend_from_slice(&modifier.flat_delta.to_le_bytes());
                    out.extend_from_slice(&modifier.max_delta.to_le_bytes());
                    match modifier.remaining_ticks {
                        Some(rem) => {
                            out.push(1);
                            out.extend_from_slice(&rem.to_le_bytes());
                        }
                        None => out.push(0),
                    }
                    write_str(&mut out, &modifier.owner_slice);
                }
            }
        }

        Ok(Snapshot::new(SNAPSHOT_VERSION, out))
    }

    pub(crate) fn load_snapshot(&mut self, snapshot: Snapshot) -> Result<(), SliceError> {
        if snapshot.schema_version != SNAPSHOT_VERSION {
            return Err(SliceError::new(format!(
                "unsupported slice-pawn-stats snapshot version {}",
                snapshot.schema_version
            )));
        }

        let mut reader = ByteReader::new(&snapshot.payload);
        let def_count = reader
            .read_u32()
            .map_err(|e| SliceError::new(format!("corrupt definitions header: {e}")))?
            as usize;
        if def_count > MAX_SNAPSHOT_DEFS {
            return Err(SliceError::new("snapshot definition count exceeds limit"));
        }

        let mut definitions = BTreeMap::new();
        for _ in 0..def_count {
            let def = StatDefinition::decode_from(&mut reader)
                .map_err(|e| SliceError::new(format!("corrupt StatDefinition: {e}")))?;
            definitions.insert(def.stat_id, def);
        }

        let entity_count = reader
            .read_u32()
            .map_err(|e| SliceError::new(format!("corrupt entity header: {e}")))?
            as usize;
        if entity_count > MAX_SNAPSHOT_ENTITIES {
            return Err(SliceError::new("snapshot entity count exceeds limit"));
        }

        let mut entities = BTreeMap::new();
        for _ in 0..entity_count {
            let entity = reader
                .read_entity()
                .map_err(|e| SliceError::new(format!("corrupt entity id: {e}")))?;
            let stat_count = reader
                .read_u32()
                .map_err(|e| SliceError::new(format!("corrupt stat count: {e}")))?
                as usize;
            if stat_count > MAX_SNAPSHOT_DEFS {
                return Err(SliceError::new(
                    "snapshot per-entity stat count exceeds limit",
                ));
            }

            let mut table = BTreeMap::new();
            for _ in 0..stat_count {
                let stat_id = reader
                    .read_stat_id()
                    .map_err(|e| SliceError::new(format!("corrupt stat_id: {e}")))?;
                let base_value = reader
                    .read_finite_f32()
                    .map_err(|e| SliceError::new(format!("corrupt base_value: {e}")))?;
                let last_effective = reader
                    .read_finite_f32()
                    .map_err(|e| SliceError::new(format!("corrupt last_effective: {e}")))?;
                let mod_count = reader
                    .read_u32()
                    .map_err(|e| SliceError::new(format!("corrupt modifier count: {e}")))?
                    as usize;
                if mod_count > MAX_SNAPSHOT_MODIFIERS {
                    return Err(SliceError::new("snapshot modifier count exceeds limit"));
                }

                let mut modifiers = BTreeMap::new();
                for _ in 0..mod_count {
                    let modifier_id = reader
                        .read_non_empty_str()
                        .map_err(|e| SliceError::new(format!("corrupt modifier_id: {e}")))?;
                    let flat_delta = reader
                        .read_finite_f32()
                        .map_err(|e| SliceError::new(format!("corrupt flat_delta: {e}")))?;
                    let max_delta = reader
                        .read_finite_f32()
                        .map_err(|e| SliceError::new(format!("corrupt max_delta: {e}")))?;
                    let remaining_ticks = reader
                        .read_opt_u32()
                        .map_err(|e| SliceError::new(format!("corrupt remaining_ticks: {e}")))?;
                    let owner_slice = reader
                        .read_non_empty_str()
                        .map_err(|e| SliceError::new(format!("corrupt owner_slice: {e}")))?;
                    modifiers.insert(
                        (owner_slice.clone(), modifier_id.clone()),
                        StatModifier {
                            modifier_id,
                            flat_delta,
                            max_delta,
                            remaining_ticks,
                            owner_slice,
                        },
                    );
                }
                table.insert(
                    stat_id,
                    StatInstance {
                        base_value,
                        modifiers,
                        last_effective,
                    },
                );
            }
            entities.insert(entity, table);
        }

        reader
            .finish()
            .map_err(|e| SliceError::new(format!("trailing bytes in snapshot: {e}")))?;

        self.definitions = definitions;
        self.entities = entities;
        self.last_emitted_ui_hash = None;
        self.last_focused_pawn = None;
        self.dirty_all_snapshots = true;
        self.recheck_bounds = true;
        Ok(())
    }
}

fn write_str(out: &mut Vec<u8>, s: &str) {
    let len = u32::try_from(s.len()).unwrap_or(u32::MAX);
    out.extend_from_slice(&len.to_le_bytes());
    out.extend_from_slice(s.as_bytes());
}
