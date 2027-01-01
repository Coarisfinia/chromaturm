mod helpers;

use std::collections::BTreeSet;

use chromaturm_slice_sdk::{
    ContractTopic, CoreEvent, EntityId, RawTypedStore, SliceContractCommand, TAG_ACTOR_PAWN,
    TickOutput, TypedStore, WorldQuery, decode_contract_commands, decode_contract_events, fnv1a_64,
};
use lib_stat_contract::{
    ApplyStatModifierCmd, ModifyStatCmd, RegisterStatCmd, RemoveStatModifierCmd, SetStatCmd,
    UnregisterStatCmd, entity_stat_snapshot_key,
};
use lib_ui_contract::{RemoveUiPanelCmd, UI_FOCUS_KEY, UiTreeUpdatedEvent};

use crate::state::{
    MAX_SNAPSHOT_DEFS, MAX_SNAPSHOT_MODIFIERS, PawnStatsSlice, StatInstance, StatModifier,
};
use crate::ui;

impl PawnStatsSlice {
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

    pub(crate) fn run_tick(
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
            // The tag query already proves liveness. Only recheck entities
            // missing from it, since a live entity may have lost its tag.
            let live: BTreeSet<_> = query
                .entities_with_tag(TAG_ACTOR_PAWN)
                .into_iter()
                .collect();
            for &entity in &live {
                if self.ensure_entity_initialized(entity) {
                    dirty_entities.insert(entity);
                }
            }
            let dead: Vec<EntityId> = self
                .entities
                .keys()
                .copied()
                .filter(|&id| !live.contains(&id) && query.entity_transform(id).is_none())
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
            let recheck = std::mem::take(&mut self.recheck_bounds);
            let decaying: BTreeSet<_> = self
                .definitions
                .iter()
                .filter_map(|(&k, d)| (d.decay_per_tick != 0.).then_some(k))
                .collect();
            for (&entity, table) in &mut self.entities {
                let mut entity_changed = false;
                for (&stat_id, inst) in table.iter_mut() {
                    if !recheck && inst.modifiers.is_empty() && !decaying.contains(&stat_id) {
                        continue;
                    }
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
            let mut pawns = None;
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
                self.recheck_bounds = true;

                // Ensure all live pawns (including any not yet seen on tick 0) get initialized.
                for &entity in pawns
                    .get_or_insert_with(|| query.entities_with_tag(TAG_ACTOR_PAWN))
                    .iter()
                {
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
}
