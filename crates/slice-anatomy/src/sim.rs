//! Simulation tick logic for `slice-anatomy`.
//!
//! - Registers all 42 [`BodyPartId`] durability HP stats with `slice-pawn-stats`.
//! - Evaluates each pawn's anatomy tree in topological parent-before-child order:
//!   - Cascades `HP == 0.0` missing state down from any missing ancestor (`SetStatCmd`).
//!   - Aggregates live `(Tempo, Bandwidth, Stability)` contributions for all intact parts
//!     (`HP > 0` and all ancestors intact, scaled linearly by `HP / max_hp`).
//!   - Emits `ApplyStatModifierCmd` / `RemoveStatModifierCmd` only on change.
//! - Projects the focused pawn's stateless vertical `ANATOMY` UI panel (`ui`).

use std::collections::{BTreeMap, BTreeSet};

use chromaturm_slice_sdk::{
    ContractTopic, CoreEvent, EntityId, RawTypedStore, SliceContractCommand, TAG_ACTOR_PAWN,
    TickOutput, TypedStore, WorldQuery, decode_contract_commands, decode_contract_events,
    entity_pawn_rig_key, fnv1a_64,
};
use lib_identity_contract::{PawnIdentityChangedEvent, entity_pawn_identity_key};
use lib_render_desc::AttachmentDesc;
use lib_stat_contract::tags::{BANDWIDTH, MOOD, STABILITY, TEMPO};
use lib_stat_contract::{
    ApplyStatModifierCmd, BodyPartId, RemoveRigAttachmentCmd, RemoveStatModifierCmd,
    SetRigAttachmentCmd, SetStatCmd, StatChangedEvent, StatId, StatTableSnapshot,
    UnregisterStatCmd, entity_stat_snapshot_key,
};
use lib_ui_contract::{RemoveUiPanelCmd, UI_FOCUS_KEY, UiTreeUpdatedEvent};

use crate::content::{body_part_contribution, build_register_cmd, project_pawn_rig_with_identity};
use crate::state::{AnatomySlice, AppliedAnatomyBonuses};
use crate::ui;
use crate::{MODIFIER_ANATOMY_INTEGRITY, SLICE_ID};

const STAT_CAFFEINATED: StatId = StatId::from_canonical_name("slice_coffee:caffeinated");
const STAT_NANOMESH_ACTIVE: StatId = StatId::from_canonical_name("slice_nanomesh:active");

/// Result of evaluating a pawn's anatomy tree in topological order.
#[derive(Debug, Clone)]
pub(crate) struct AnatomyEval {
    pub bonuses: AppliedAnatomyBonuses,
    /// Descendants whose own raw HP is still `> 0` even though an ancestor is missing (`0`).
    pub cascade_zero_parts: Vec<BodyPartId>,
}

/// Evaluates a pawn's anatomy tree from `snap` in parent-before-child topological order.
pub(crate) fn evaluate_anatomy(snap: &StatTableSnapshot) -> AnatomyEval {
    let mut missing = [false; BodyPartId::COUNT];
    let mut bonuses = AppliedAnatomyBonuses::default();
    let mut cascade_zero_parts = Vec::new();

    for part in BodyPartId::ALL {
        let idx = part.as_u8() as usize;
        let parent_missing = part
            .parent()
            .is_some_and(|parent| missing[parent.as_u8() as usize]);
        let raw_hp = snap
            .effective_body_part(part)
            .unwrap_or_else(|| part.max_hp());

        if parent_missing {
            missing[idx] = true;
            if raw_hp > f32::EPSILON {
                cascade_zero_parts.push(part);
            }
            continue;
        }

        if raw_hp <= f32::EPSILON {
            missing[idx] = true;
            continue;
        }

        let frac = (raw_hp / part.max_hp().max(f32::EPSILON)).clamp(0.0, 1.0);
        let contrib = body_part_contribution(part).scaled(frac);
        bonuses.tempo += contrib.tempo;
        bonuses.bandwidth += contrib.bandwidth;
        bonuses.stability += contrib.stability;
    }

    AnatomyEval {
        bonuses,
        cascade_zero_parts,
    }
}

impl AnatomySlice {
    pub(crate) fn run_tick(
        &mut self,
        _tick: u64,
        events: &[CoreEvent],
        query: &dyn WorldQuery,
        store: &mut dyn RawTypedStore,
    ) -> TickOutput {
        let mut out = TickOutput::new();
        let mut saw_tick_started = false;
        let mut ui_dirty = false;
        let mut dirty_pawns: BTreeSet<EntityId> = BTreeSet::new();

        let stat_changed_id = ContractTopic::of::<StatChangedEvent>().interface_id;
        let ui_updated_id = ContractTopic::of::<UiTreeUpdatedEvent>().interface_id;
        let id_changed_id = ContractTopic::of::<PawnIdentityChangedEvent>().interface_id;
        let set_att_id = ContractTopic::of_command::<SetRigAttachmentCmd>().interface_id;
        let remove_att_id = ContractTopic::of_command::<RemoveRigAttachmentCmd>().interface_id;
        let mut has_stat_changed = false;
        let mut has_ui_updated = false;
        let mut has_id_changed = false;
        let mut has_att_cmds = false;

        for event in events {
            match event {
                CoreEvent::TickStarted(_) => {
                    saw_tick_started = true;
                }
                CoreEvent::EntitySpawned(spawned) => {
                    if query.entity_has_tag(spawned.entity, TAG_ACTOR_PAWN) {
                        dirty_pawns.insert(spawned.entity);
                        ui_dirty = true;
                    }
                }
                CoreEvent::EntityDespawned(id) => {
                    self.applied.remove(id);
                    self.attachments.remove(id);
                    self.last_rig_hashes.remove(id);
                    if self.last_focused_pawn == Some(*id) {
                        ui_dirty = true;
                    }
                }
                CoreEvent::SliceMounted(mounted_id)
                    if mounted_id == SLICE_ID
                        || mounted_id == "slice-pawn-stats"
                        || mounted_id == "slice-ui-base" =>
                {
                    if mounted_id == SLICE_ID || mounted_id == "slice-pawn-stats" {
                        self.registered = false;
                        self.pending_unregister = false;
                        self.applied.clear();
                        self.last_rig_hashes.clear();
                    }
                    self.last_emitted_ui_hash = None;
                    ui_dirty = true;
                }
                CoreEvent::Contract(ev) if ev.interface_id == stat_changed_id => {
                    has_stat_changed = true;
                }
                CoreEvent::Contract(ev) if ev.interface_id == ui_updated_id => {
                    has_ui_updated = true;
                }
                CoreEvent::Contract(ev) if ev.interface_id == id_changed_id => {
                    has_id_changed = true;
                }
                CoreEvent::ContractCommand(cmd)
                    if cmd.interface_id == set_att_id || cmd.interface_id == remove_att_id =>
                {
                    has_att_cmds = true;
                }
                _ => {}
            }
        }

        if has_att_cmds {
            for cmd in decode_contract_commands::<SetRigAttachmentCmd>(events)
                .into_iter()
                .flatten()
            {
                self.attachments
                    .entry(cmd.entity)
                    .or_default()
                    .insert(cmd.attachment.attachment_id.clone(), cmd.attachment);
                dirty_pawns.insert(cmd.entity);
            }
            for cmd in decode_contract_commands::<RemoveRigAttachmentCmd>(events)
                .into_iter()
                .flatten()
            {
                if let Some(map) = self.attachments.get_mut(&cmd.entity) {
                    map.remove(&cmd.attachment_id);
                    if map.is_empty() {
                        self.attachments.remove(&cmd.entity);
                    }
                    dirty_pawns.insert(cmd.entity);
                }
            }
        }

        if self.pending_unregister && saw_tick_started {
            for pawn in core::mem::take(&mut self.applied).into_keys() {
                emit_remove_all_modifiers(pawn, &mut out);
            }
            for part in BodyPartId::ALL {
                out.push_contract_command(&UnregisterStatCmd::for_body_part(part, SLICE_ID));
            }
            if self.last_emitted_ui_hash.take().is_some() {
                out.push_contract_command(&RemoveUiPanelCmd::new(ui::ANATOMY_PANEL_ID, SLICE_ID));
            }
            self.last_focused_pawn = None;
            self.pending_unregister = false;
            self.registered = false;
            return out;
        }

        if !self.registered && saw_tick_started {
            for part in BodyPartId::ALL {
                out.push_contract_command(&build_register_cmd(part));
            }
            self.registered = true;
            ui_dirty = true;
        }

        let mut stat_overrides: BTreeMap<(EntityId, lib_stat_contract::StatId), f32> =
            BTreeMap::new();
        if has_stat_changed {
            for ev in decode_contract_events::<StatChangedEvent>(events)
                .into_iter()
                .flatten()
            {
                let affects_rig = BodyPartId::from_stat_id(ev.stat_id).is_some()
                    || ev.stat_id == MOOD.id()
                    || ev.stat_id == STABILITY.id()
                    || ev.stat_id == STAT_CAFFEINATED
                    || ev.stat_id == STAT_NANOMESH_ACTIVE;
                if affects_rig {
                    dirty_pawns.insert(ev.entity);
                    stat_overrides.insert((ev.entity, ev.stat_id), ev.new_value);
                }
            }
        }

        if has_id_changed {
            for ev in decode_contract_events::<PawnIdentityChangedEvent>(events)
                .into_iter()
                .flatten()
            {
                dirty_pawns.insert(ev.entity);
            }
        }

        let live_pawns = query.entities_with_tag(TAG_ACTOR_PAWN);
        if saw_tick_started {
            self.applied.retain(|&id, _| {
                live_pawns.binary_search(&id).is_ok() || query.entity_transform(id).is_some()
            });
            self.attachments.retain(|&id, _| {
                live_pawns.binary_search(&id).is_ok() || query.entity_transform(id).is_some()
            });
            self.last_rig_hashes.retain(|&id, _| {
                live_pawns.binary_search(&id).is_ok() || query.entity_transform(id).is_some()
            });
            for &pawn in &live_pawns {
                if !self.applied.contains_key(&pawn) || !self.last_rig_hashes.contains_key(&pawn) {
                    dirty_pawns.insert(pawn);
                }
            }
        }

        // Evaluate only dirty pawns (or newly discovered pawns) to stay O(changed) per sub-pass.
        let snapshots =
            store.read_projections(dirty_pawns.iter().copied().map(entity_stat_snapshot_key));
        let identities =
            store.read_projections(dirty_pawns.iter().copied().map(entity_pawn_identity_key));
        for ((&pawn, snap), identity) in dirty_pawns.iter().zip(snapshots).zip(identities) {
            let Some(mut snap) = snap else {
                continue;
            };
            // Wait until anatomy stats are registered in the pawn's snapshot.
            if snap.effective_body_part(BodyPartId::Torso).is_none() {
                continue;
            }
            apply_stat_overrides(pawn, &mut snap, &stat_overrides);
            let eval = evaluate_anatomy(&snap);
            for part in eval.cascade_zero_parts {
                out.push_contract_command(&SetStatCmd::for_body_part(pawn, part, 0.0));
            }
            let prev = self.applied.get(&pawn).copied();
            if prev.is_none_or(|p| !p.approx_eq(eval.bonuses)) {
                emit_bonus_modifiers(pawn, eval.bonuses, &mut out);
                self.applied.insert(pawn, eval.bonuses);
            }

            let atts: Vec<AttachmentDesc> = self
                .attachments
                .get(&pawn)
                .map(|m| m.values().cloned().collect())
                .unwrap_or_default();
            let rig = project_pawn_rig_with_identity(&snap, &atts, identity.as_ref());
            let rig_hash = rig.fnv1a_hash();
            if self.last_rig_hashes.get(&pawn).copied() != Some(rig_hash)
                && store.set(entity_pawn_rig_key(pawn), &rig).is_ok()
            {
                self.last_rig_hashes.insert(pawn, rig_hash);
            }
        }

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
            ui_dirty,
            &dirty_pawns,
            &live_pawns,
            &stat_overrides,
            store,
            &mut out,
        );

        out
    }

    // allow-reason: vertical UI projection passes disjoint borrowed state slices without cloning
    #[allow(clippy::too_many_arguments)]
    fn sync_vertical_ui(
        &mut self,
        selected_override: Option<EntityId>,
        ui_dirty: bool,
        dirty_pawns: &BTreeSet<EntityId>,
        live_pawns: &[EntityId],
        stat_overrides: &BTreeMap<(EntityId, lib_stat_contract::StatId), f32>,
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
            .filter(|id| live_pawns.contains(id))
            .or_else(|| live_pawns.first().copied());

        let Some(pawn) = focused else {
            self.last_focused_pawn = None;
            if self.last_emitted_ui_hash.take().is_some() {
                out.push_contract_command(&RemoveUiPanelCmd::new(ui::ANATOMY_PANEL_ID, SLICE_ID));
            }
            return;
        };

        if self.last_emitted_ui_hash.is_some()
            && self.last_focused_pawn == Some(pawn)
            && !ui_dirty
            && !dirty_pawns.contains(&pawn)
        {
            return;
        }

        let Some(mut snap) = store.get(entity_stat_snapshot_key(pawn)).ok().flatten() else {
            return;
        };
        if snap.effective_body_part(BodyPartId::Torso).is_none() {
            return;
        }
        apply_stat_overrides(pawn, &mut snap, stat_overrides);

        let cmd = ui::project_anatomy_panel(pawn, &snap);
        let payload_hash = fnv1a_64(&cmd.encode_contract());
        self.last_focused_pawn = Some(pawn);
        if self.last_emitted_ui_hash != Some(payload_hash) {
            out.push_contract_command(&cmd);
            self.last_emitted_ui_hash = Some(payload_hash);
        }
    }
}

fn apply_stat_overrides(
    pawn: EntityId,
    snap: &mut StatTableSnapshot,
    overrides: &BTreeMap<(EntityId, lib_stat_contract::StatId), f32>,
) {
    if overrides.is_empty() {
        return;
    }
    for entry in &mut snap.entries {
        if let Some(&new_val) = overrides.get(&(pawn, entry.stat_id)) {
            entry.effective_value = new_val;
        }
    }
}

fn emit_bonus_modifiers(pawn: EntityId, bonuses: AppliedAnatomyBonuses, out: &mut TickOutput) {
    emit_single_modifier(pawn, TEMPO, bonuses.tempo, out);
    emit_single_modifier(pawn, BANDWIDTH, bonuses.bandwidth, out);
    emit_single_modifier(pawn, STABILITY, bonuses.stability, out);
}

fn emit_single_modifier<S: lib_stat_contract::StatTag>(
    pawn: EntityId,
    key: lib_stat_contract::StatKey<S>,
    delta: f32,
    out: &mut TickOutput,
) {
    if delta.abs() > 1e-4 {
        out.push_contract_command(&ApplyStatModifierCmd::new(
            pawn,
            key,
            MODIFIER_ANATOMY_INTEGRITY,
            delta,
            None,
            SLICE_ID,
        ));
    } else {
        out.push_contract_command(&RemoveStatModifierCmd::new(
            pawn,
            key,
            MODIFIER_ANATOMY_INTEGRITY,
            SLICE_ID,
        ));
    }
}

fn emit_remove_all_modifiers(pawn: EntityId, out: &mut TickOutput) {
    out.push_contract_command(&RemoveStatModifierCmd::new(
        pawn,
        TEMPO,
        MODIFIER_ANATOMY_INTEGRITY,
        SLICE_ID,
    ));
    out.push_contract_command(&RemoveStatModifierCmd::new(
        pawn,
        BANDWIDTH,
        MODIFIER_ANATOMY_INTEGRITY,
        SLICE_ID,
    ));
    out.push_contract_command(&RemoveStatModifierCmd::new(
        pawn,
        STABILITY,
        MODIFIER_ANATOMY_INTEGRITY,
        SLICE_ID,
    ));
}
