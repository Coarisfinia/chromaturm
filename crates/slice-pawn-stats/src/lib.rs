//! Uniform vertical slice: `slice-pawn-stats`.
//!
//! Purely domain-agnostic stat ledger for `TAG_ACTOR_PAWN` entities:
//! - Knows nothing about any specific stat name or category.
//! - Uses compile-time strictly typed [`StatId`] keys (zero stringly-typed lookups at call sites).
//! - Dynamically registers/unregisters arbitrary stats via Tier 4 [`RegisterStatCmd`] / [`UnregisterStatCmd`].
//! - Rejects hash collisions where two different `canonical_name`s map to the same [`StatId`].
//! - Tracks both base values and named permanent or TTL modifiers (`ApplyStatModifierCmd` / `RemoveStatModifierCmd`).
//! - Automatically strips stats and modifiers owned by any slice when `CoreEvent::SliceUnmounted` fires.
//! - Emits [`StatChangedEvent`] and [`StatThresholdCrossedEvent`] on the Central Event Bus (resolving
//!   multi-slice cascades within the same tick via bounded intra-tick sub-passes).
//! - Publishes read-only Tier 3 [`StatTableSnapshot`] entries under [`entity_stat_snapshot_key`].
//! - Supports lossless versioned `save()`/`load()` and mid-game hot-mount discovery via [`WorldQuery`].

use std::collections::{BTreeMap, BTreeSet};

use chromaturm_slice_sdk::{
    ContractTopic, CoreEvent, EntityId, EventTopic, RawTypedStore, Slice, SliceContractCommand,
    SliceError, Snapshot, TAG_ACTOR_PAWN, TickOutput, TypedStore, WorldQuery,
    decode_contract_commands, decode_contract_events, fnv1a_64,
};
use lib_stat_contract::{
    ApplyStatModifierCmd, ByteReader, ModifyStatCmd, RegisterStatCmd, RemoveStatModifierCmd,
    SetStatCmd, StatChangedEvent, StatDefinition, StatEntrySnapshot, StatId, StatKey,
    StatTableSnapshot, StatTag, StatThresholdCrossedEvent, StatThresholdKind, UnregisterStatCmd,
    entity_stat_snapshot_key,
};
use lib_ui_contract::{RemoveUiPanelCmd, UI_FOCUS_KEY, UiTreeUpdatedEvent};

pub mod ui;

const SNAPSHOT_VERSION: u32 = 4;
const MAX_SNAPSHOT_DEFS: usize = 4096;
const MAX_SNAPSHOT_ENTITIES: usize = 65_536;
const MAX_SNAPSHOT_MODIFIERS: usize = 256;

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
    fn new(def: &StatDefinition) -> Self {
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
    definitions: BTreeMap<StatId, StatDefinition>,
    entities: BTreeMap<EntityId, BTreeMap<StatId, StatInstance>>,
    rejected_collisions: u64,
    /// 8-byte hash of the last emitted `RegisterUiPanelCmd` payload (prevents redundant
    /// bus traffic without caching any duplicate stat state in the UI layer).
    last_emitted_ui_hash: Option<u64>,
    /// Focused pawn for which `last_emitted_ui_hash` was projected.
    last_focused_pawn: Option<EntityId>,
    /// Forces a full Tier 3 snapshot republish on the next tick (e.g. after `load()` or
    /// stat definition add/remove).
    dirty_all_snapshots: bool,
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

    fn ensure_entity_initialized(&mut self, entity: EntityId) -> bool {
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

    fn remove_stat_definition(&mut self, stat_id: StatId) {
        self.definitions.remove(&stat_id);
        for table in self.entities.values_mut() {
            table.remove(&stat_id);
        }
    }

    fn emit_change_and_thresholds(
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

    fn handle_slice_unmounted(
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

    fn publish_entity_snapshot(
        &self,
        entity: EntityId,
        table: &BTreeMap<StatId, StatInstance>,
        store: &mut dyn RawTypedStore,
    ) {
        let mut entries = Vec::with_capacity(table.len());
        for (&stat_id, inst) in table {
            if let Some(def) = self.definitions.get(&stat_id) {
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
        let snapshot = StatTableSnapshot { entries };
        let _ = store.set(entity_stat_snapshot_key(entity), &snapshot);
    }

    fn publish_snapshots(
        &mut self,
        dirty_entities: &BTreeSet<EntityId>,
        store: &mut dyn RawTypedStore,
    ) {
        if self.dirty_all_snapshots {
            for (&entity, table) in &self.entities {
                self.publish_entity_snapshot(entity, table, store);
            }
            self.dirty_all_snapshots = false;
        } else {
            for &entity in dirty_entities {
                if let Some(table) = self.entities.get(&entity) {
                    self.publish_entity_snapshot(entity, table, store);
                }
            }
        }
    }

    fn sync_vertical_ui(
        &mut self,
        selected_override: Option<EntityId>,
        ui_dirty_all: bool,
        dirty_entities: &BTreeSet<EntityId>,
        store: &dyn RawTypedStore,
        out: &mut TickOutput,
    ) {
        let focused = selected_override
            .or_else(|| {
                store
                    .get(UI_FOCUS_KEY)
                    .ok()
                    .flatten()
                    .and_then(|focus| focus.selected_pawn)
            })
            .filter(|id| self.entities.contains_key(id))
            .or_else(|| self.entities.keys().next().copied());

        let Some(pawn) = focused else {
            self.last_focused_pawn = None;
            if self.last_emitted_ui_hash.take().is_some() {
                out.push_contract_command(&RemoveUiPanelCmd::new(
                    ui::PAWN_STATS_PANEL_ID,
                    ui::PAWN_STATS_OWNER_SLICE,
                ));
            }
            return;
        };
        let Some(table) = self.entities.get(&pawn) else {
            self.last_focused_pawn = None;
            if self.last_emitted_ui_hash.take().is_some() {
                out.push_contract_command(&RemoveUiPanelCmd::new(
                    ui::PAWN_STATS_PANEL_ID,
                    ui::PAWN_STATS_OWNER_SLICE,
                ));
            }
            return;
        };
        if self.definitions.is_empty() {
            self.last_focused_pawn = None;
            if self.last_emitted_ui_hash.take().is_some() {
                out.push_contract_command(&RemoveUiPanelCmd::new(
                    ui::PAWN_STATS_PANEL_ID,
                    ui::PAWN_STATS_OWNER_SLICE,
                ));
            }
            return;
        }

        if self.last_emitted_ui_hash.is_some()
            && self.last_focused_pawn == Some(pawn)
            && !ui_dirty_all
            && !dirty_entities.contains(&pawn)
        {
            return;
        }

        let cmd = ui::project_pawn_stats_panel(pawn, &self.definitions, table);
        let payload_hash = fnv1a_64(&cmd.encode_contract());
        self.last_focused_pawn = Some(pawn);
        if self.last_emitted_ui_hash != Some(payload_hash) {
            out.push_contract_command(&cmd);
            self.last_emitted_ui_hash = Some(payload_hash);
        }
    }
}

impl Slice for PawnStatsSlice {
    fn id(&self) -> &'static str {
        "slice-pawn-stats"
    }

    fn subscriptions(&self) -> &[EventTopic] {
        &[
            EventTopic::TickStarted,
            EventTopic::EntityLifecycle,
            EventTopic::SliceLifecycle,
        ]
    }

    fn contract_subscriptions(&self) -> &[ContractTopic] {
        const SUBS: &[ContractTopic] = &[ContractTopic::of::<UiTreeUpdatedEvent>()];
        SUBS
    }

    fn published_contracts(&self) -> &[ContractTopic] {
        const PUBLISHED: &[ContractTopic] = &[
            ContractTopic::of::<StatChangedEvent>(),
            ContractTopic::of::<StatThresholdCrossedEvent>(),
        ];
        PUBLISHED
    }

    fn handled_contract_commands(&self) -> &[ContractTopic] {
        const COMMANDS: &[ContractTopic] = &[
            ContractTopic::of_command::<RegisterStatCmd>(),
            ContractTopic::of_command::<UnregisterStatCmd>(),
            ContractTopic::of_command::<ModifyStatCmd>(),
            ContractTopic::of_command::<SetStatCmd>(),
            ContractTopic::of_command::<ApplyStatModifierCmd>(),
            ContractTopic::of_command::<RemoveStatModifierCmd>(),
        ];
        COMMANDS
    }

    fn on_tick(
        &mut self,
        _tick: u64,
        events: &[CoreEvent],
        query: &dyn WorldQuery,
        store: &mut dyn RawTypedStore,
    ) -> TickOutput {
        let mut out = TickOutput::new();
        let mut saw_tick_started = false;
        let mut dirty_entities: BTreeSet<EntityId> = BTreeSet::new();
        let mut ui_dirty_all = self.dirty_all_snapshots;

        let register_id = RegisterStatCmd::INTERFACE_ID;
        let unregister_id = UnregisterStatCmd::INTERFACE_ID;
        let modify_id = ModifyStatCmd::INTERFACE_ID;
        let set_id = SetStatCmd::INTERFACE_ID;
        let apply_mod_id = ApplyStatModifierCmd::INTERFACE_ID;
        let remove_mod_id = RemoveStatModifierCmd::INTERFACE_ID;
        let ui_updated_id = ContractTopic::of::<UiTreeUpdatedEvent>().interface_id;

        let mut has_register = false;
        let mut has_unregister = false;
        let mut has_modify = false;
        let mut has_set = false;
        let mut has_apply_mod = false;
        let mut has_remove_mod = false;
        let mut has_ui_updated = false;

        for event in events {
            match event {
                CoreEvent::TickStarted(_) => {
                    saw_tick_started = true;
                }
                CoreEvent::EntitySpawned(spawned) => {
                    if query.entity_has_tag(spawned.entity, TAG_ACTOR_PAWN)
                        && self.ensure_entity_initialized(spawned.entity)
                    {
                        dirty_entities.insert(spawned.entity);
                    }
                }
                CoreEvent::EntityDespawned(id) if self.entities.remove(id).is_some() => {
                    let _ = store.remove(entity_stat_snapshot_key(*id));
                    if self.last_focused_pawn == Some(*id) {
                        ui_dirty_all = true;
                    }
                }
                CoreEvent::SliceMounted(mounted_id)
                    if mounted_id == "slice-ui-base" || mounted_id == "slice-pawn-stats" =>
                {
                    self.last_emitted_ui_hash = None;
                    ui_dirty_all = true;
                }
                CoreEvent::SliceUnmounted(unmounted_id) => {
                    if self.handle_slice_unmounted(unmounted_id, &mut out, &mut dirty_entities) {
                        self.dirty_all_snapshots = true;
                        ui_dirty_all = true;
                    }
                }
                CoreEvent::ContractCommand(cmd) => {
                    if cmd.interface_id == register_id {
                        has_register = true;
                    } else if cmd.interface_id == unregister_id {
                        has_unregister = true;
                    } else if cmd.interface_id == modify_id {
                        has_modify = true;
                    } else if cmd.interface_id == set_id {
                        has_set = true;
                    } else if cmd.interface_id == apply_mod_id {
                        has_apply_mod = true;
                    } else if cmd.interface_id == remove_mod_id {
                        has_remove_mod = true;
                    }
                }
                CoreEvent::Contract(ev) if ev.interface_id == ui_updated_id => {
                    has_ui_updated = true;
                }
                _ => {}
            }
        }

        // 1. Mid-game hot-mount discovery + dead entity pruning on TickStarted.
        if saw_tick_started {
            for entity in query.entities_with_tag(TAG_ACTOR_PAWN) {
                if self.ensure_entity_initialized(entity) {
                    dirty_entities.insert(entity);
                }
            }
            let dead: Vec<EntityId> = self
                .entities
                .keys()
                .copied()
                .filter(|&id| query.entity_transform(id).is_none())
                .collect();
            for id in dead {
                self.entities.remove(&id);
                let _ = store.remove(entity_stat_snapshot_key(id));
                if self.last_focused_pawn == Some(id) {
                    ui_dirty_all = true;
                }
            }
        }

        // 2. Tick TTL modifiers & apply per-tick decay once per simulation tick.
        if saw_tick_started {
            for (&entity, table) in &mut self.entities {
                let mut entity_changed = false;
                for (&stat_id, inst) in table.iter_mut() {
                    let Some(def) = self.definitions.get(&stat_id) else {
                        continue;
                    };
                    let old_val = inst.last_effective;

                    // Decrement TTL modifiers and prune expired ones.
                    let before_mods = inst.modifiers.len();
                    if before_mods > 0 {
                        inst.modifiers.retain(|_, modifier| {
                            if let Some(rem) = &mut modifier.remaining_ticks {
                                *rem = rem.saturating_sub(1);
                                *rem > 0
                            } else {
                                true
                            }
                        });
                        if inst.modifiers.len() != before_mods {
                            entity_changed = true;
                        }
                    }

                    // Apply per-tick base decay.
                    if def.decay_per_tick != 0.0 {
                        let next_base = def.clamp(inst.base_value - def.decay_per_tick);
                        if (next_base - inst.base_value).abs() > f32::EPSILON {
                            inst.base_value = next_base;
                            entity_changed = true;
                        }
                    }

                    let new_val = inst.effective_value(def);
                    if (new_val - old_val).abs() > f32::EPSILON {
                        inst.last_effective = new_val;
                        Self::emit_change_and_thresholds(&mut out, entity, def, old_val, new_val);
                        entity_changed = true;
                    }
                }
                if entity_changed {
                    dirty_entities.insert(entity);
                }
            }
        }

        // 3. Process RegisterStatCmd (reject hash collisions, ownership hijacking, and enforce cap).
        if has_register {
            for RegisterStatCmd(def) in decode_contract_commands::<RegisterStatCmd>(events)
                .into_iter()
                .flatten()
            {
                if def.validate().is_err() {
                    continue;
                }
                let stat_id = def.stat_id;
                if let Some(existing) = self.definitions.get(&stat_id) {
                    if existing.canonical_name != def.canonical_name {
                        self.rejected_collisions = self.rejected_collisions.saturating_add(1);
                        continue;
                    }
                    if existing.owner_slice != def.owner_slice {
                        continue;
                    }
                } else if self.definitions.len() >= MAX_SNAPSHOT_DEFS {
                    continue;
                }
                self.definitions.insert(stat_id, def.clone());

                // Ensure all live pawns (including any not yet seen on tick 0) get initialized.
                for entity in query.entities_with_tag(TAG_ACTOR_PAWN) {
                    self.entities.entry(entity).or_default();
                }
                for table in self.entities.values_mut() {
                    table
                        .entry(stat_id)
                        .or_insert_with(|| StatInstance::new(&def));
                }
                self.dirty_all_snapshots = true;
                ui_dirty_all = true;
            }
        }

        // 4. Process UnregisterStatCmd.
        if has_unregister {
            for cmd in decode_contract_commands::<UnregisterStatCmd>(events)
                .into_iter()
                .flatten()
            {
                if self
                    .definitions
                    .get(&cmd.stat_id)
                    .is_some_and(|def| def.owner_slice == cmd.owner_slice)
                {
                    self.remove_stat_definition(cmd.stat_id);
                    self.dirty_all_snapshots = true;
                    ui_dirty_all = true;
                }
            }
        }

        // 5. Process ModifyStatCmd.
        if has_modify {
            for cmd in decode_contract_commands::<ModifyStatCmd>(events)
                .into_iter()
                .flatten()
            {
                if !cmd.delta.is_finite() {
                    continue;
                }
                if !self.entities.contains_key(&cmd.entity)
                    && query.entity_has_tag(cmd.entity, TAG_ACTOR_PAWN)
                {
                    self.ensure_entity_initialized(cmd.entity);
                }
                let Some(def) = self.definitions.get(&cmd.stat_id) else {
                    continue;
                };
                if let Some(table) = self.entities.get_mut(&cmd.entity) {
                    let inst = table
                        .entry(cmd.stat_id)
                        .or_insert_with(|| StatInstance::new(def));
                    let old_val = inst.last_effective;
                    inst.base_value = def.clamp(inst.base_value + cmd.delta);
                    let new_val = inst.effective_value(def);
                    inst.last_effective = new_val;
                    Self::emit_change_and_thresholds(&mut out, cmd.entity, def, old_val, new_val);
                    dirty_entities.insert(cmd.entity);
                }
            }
        }

        // 6. Process SetStatCmd.
        if has_set {
            for cmd in decode_contract_commands::<SetStatCmd>(events)
                .into_iter()
                .flatten()
            {
                if !cmd.value.is_finite() {
                    continue;
                }
                if !self.entities.contains_key(&cmd.entity)
                    && query.entity_has_tag(cmd.entity, TAG_ACTOR_PAWN)
                {
                    self.ensure_entity_initialized(cmd.entity);
                }
                let Some(def) = self.definitions.get(&cmd.stat_id) else {
                    continue;
                };
                if let Some(table) = self.entities.get_mut(&cmd.entity) {
                    let inst = table
                        .entry(cmd.stat_id)
                        .or_insert_with(|| StatInstance::new(def));
                    let old_val = inst.last_effective;
                    inst.base_value = def.clamp(cmd.value);
                    let new_val = inst.effective_value(def);
                    inst.last_effective = new_val;
                    Self::emit_change_and_thresholds(&mut out, cmd.entity, def, old_val, new_val);
                    dirty_entities.insert(cmd.entity);
                }
            }
        }

        // 7. Process ApplyStatModifierCmd (scoped strictly to `(owner_slice, modifier_id)`).
        if has_apply_mod {
            for cmd in decode_contract_commands::<ApplyStatModifierCmd>(events)
                .into_iter()
                .flatten()
            {
                if !cmd.flat_delta.is_finite()
                    || !cmd.max_delta.is_finite()
                    || cmd.modifier_id.is_empty()
                    || cmd.owner_slice.is_empty()
                {
                    continue;
                }
                if !self.entities.contains_key(&cmd.entity)
                    && query.entity_has_tag(cmd.entity, TAG_ACTOR_PAWN)
                {
                    self.ensure_entity_initialized(cmd.entity);
                }
                let Some(def) = self.definitions.get(&cmd.stat_id) else {
                    continue;
                };
                if let Some(table) = self.entities.get_mut(&cmd.entity) {
                    let inst = table
                        .entry(cmd.stat_id)
                        .or_insert_with(|| StatInstance::new(def));
                    let old_val = inst.last_effective;
                    let mod_key = (cmd.owner_slice.clone(), cmd.modifier_id.clone());
                    if cmd.ttl_ticks == Some(0) {
                        inst.modifiers.remove(&mod_key);
                    } else if inst.modifiers.contains_key(&mod_key)
                        || inst.modifiers.len() < MAX_SNAPSHOT_MODIFIERS
                    {
                        inst.modifiers.insert(
                            mod_key,
                            StatModifier {
                                modifier_id: cmd.modifier_id,
                                flat_delta: cmd.flat_delta,
                                max_delta: cmd.max_delta,
                                remaining_ticks: cmd.ttl_ticks,
                                owner_slice: cmd.owner_slice,
                            },
                        );
                    }
                    let new_val = inst.effective_value(def);
                    inst.last_effective = new_val;
                    Self::emit_change_and_thresholds(&mut out, cmd.entity, def, old_val, new_val);
                    dirty_entities.insert(cmd.entity);
                }
            }
        }

        // 8. Process RemoveStatModifierCmd.
        if has_remove_mod {
            for cmd in decode_contract_commands::<RemoveStatModifierCmd>(events)
                .into_iter()
                .flatten()
            {
                let Some(def) = self.definitions.get(&cmd.stat_id) else {
                    continue;
                };
                let mod_key = (cmd.owner_slice, cmd.modifier_id);
                if let Some(inst) = self
                    .entities
                    .get_mut(&cmd.entity)
                    .and_then(|t| t.get_mut(&cmd.stat_id))
                    && inst.modifiers.remove(&mod_key).is_some()
                {
                    let old_val = inst.last_effective;
                    let new_val = inst.effective_value(def);
                    inst.last_effective = new_val;
                    Self::emit_change_and_thresholds(&mut out, cmd.entity, def, old_val, new_val);
                    dirty_entities.insert(cmd.entity);
                }
            }
        }

        // 9. Publish read-only Tier 3 snapshots only for entities whose stats changed
        // (avoids re-encoding 200+ pawn snapshots on every Phase-2 reactive sub-pass).
        if self.dirty_all_snapshots || !dirty_entities.is_empty() {
            self.publish_snapshots(&dirty_entities, store);
        }

        // 10. Stateless vertical UI projection for the focused pawn (re-emits only on change).
        let focus_from_event = if has_ui_updated {
            decode_contract_events::<UiTreeUpdatedEvent>(events)
                .into_iter()
                .flatten()
                .last()
                .and_then(|evt| evt.selected_pawn)
        } else {
            None
        };
        self.sync_vertical_ui(
            focus_from_event,
            ui_dirty_all,
            &dirty_entities,
            store,
            &mut out,
        );

        out
    }

    fn save(&self) -> Result<Snapshot, SliceError> {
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

    fn load(&mut self, snapshot: Snapshot) -> Result<(), SliceError> {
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
        Ok(())
    }
}

fn write_str(out: &mut Vec<u8>, s: &str) {
    let len = u32::try_from(s.len()).unwrap_or(u32::MAX);
    out.extend_from_slice(&len.to_le_bytes());
    out.extend_from_slice(s.as_bytes());
}
