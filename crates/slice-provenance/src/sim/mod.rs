//! Simulation tick loop, Tier 4 command/event handlers, and `Slice` impl for `slice-provenance`.

mod jury_rig;

use chromaturm_slice_sdk::{
    ContractTopic, CoreEvent, EntityId, EventTopic, RawTypedStore, SchemaTyped, Slice,
    SliceContractCommand, SliceError, Snapshot, TAG_ACTOR_PAWN, TickOutput, TypedStore, WorldQuery,
    decode_contract_commands, decode_contract_events, fnv1a_64,
};
use lib_disassembly_contract::DisassemblyCompletedEvent;
use lib_provenance_contract::{
    AssignEntityNameCmd, EntityProvenanceSnapshot, GenerateEntityNameCmd, JuryRigCompletedEvent,
    JuryRigPartCmd, JuryRigRejectedEvent, PROVENANCE_SUMMARY_KEY, ProvenanceEntry,
    ProvenanceEventKind, ProvenanceRecordedEvent, ProvenanceSummarySnapshot, RecordProvenanceCmd,
    entity_provenance_key, generate_cyberpunk_name, pool,
};
use lib_stat_contract::{BodyPartId, entity_stat_snapshot_key};
use lib_ui_contract::{RemoveUiPanelCmd, UI_FOCUS_KEY, UiTreeUpdatedEvent};

use crate::SLICE_ID;
use crate::content::resolve_name;
use crate::state::ProvenanceSlice;
use crate::ui;

const MAX_SUMMARY_RECENT_LINES: usize = 6;

impl Slice for ProvenanceSlice {
    fn id(&self) -> &'static str {
        SLICE_ID
    }

    fn subscriptions(&self) -> &[EventTopic] {
        &[
            EventTopic::TickStarted,
            EventTopic::EntityLifecycle,
            EventTopic::SliceLifecycle,
        ]
    }

    fn published_contracts(&self) -> &[ContractTopic] {
        const PUBLISHED: &[ContractTopic] = &[
            ContractTopic::of::<ProvenanceRecordedEvent>(),
            ContractTopic::of::<JuryRigCompletedEvent>(),
            ContractTopic::of::<JuryRigRejectedEvent>(),
        ];
        PUBLISHED
    }

    fn contract_subscriptions(&self) -> &[ContractTopic] {
        const SUBS: &[ContractTopic] = &[
            ContractTopic::of::<DisassemblyCompletedEvent>(),
            ContractTopic::of::<UiTreeUpdatedEvent>(),
        ];
        SUBS
    }

    fn handled_contract_commands(&self) -> &[ContractTopic] {
        const CMDS: &[ContractTopic] = &[
            ContractTopic::of_command::<AssignEntityNameCmd>(),
            ContractTopic::of_command::<GenerateEntityNameCmd>(),
            ContractTopic::of_command::<RecordProvenanceCmd>(),
            ContractTopic::of_command::<JuryRigPartCmd>(),
        ];
        CMDS
    }

    fn on_tick(
        &mut self,
        tick: u64,
        events: &[CoreEvent],
        query: &dyn WorldQuery,
        store: &mut dyn RawTypedStore,
    ) -> TickOutput {
        self.run_tick(tick, events, query, store)
    }

    fn save(&self) -> Result<Snapshot, SliceError> {
        self.save_snapshot()
    }

    fn load(&mut self, snapshot: Snapshot) -> Result<(), SliceError> {
        self.load_snapshot(snapshot)
    }
}

impl ProvenanceSlice {
    pub(super) fn ensure_named(
        &mut self,
        entity: EntityId,
        archetype: &str,
        corp_hint: Option<&str>,
    ) -> String {
        if let Some((_, existing)) = self.names.get(&entity) {
            return existing.clone();
        }
        let generated = generate_cyberpunk_name(self.seed, entity, archetype, corp_hint);
        self.names
            .insert(entity, (archetype.into(), generated.clone()));
        generated
    }

    pub(super) fn append_entry(
        &mut self,
        target: EntityId,
        entry: ProvenanceEntry,
        out: &mut TickOutput,
    ) {
        self.lineages.entry(target).or_default().push(entry.clone());
        self.total_history_entries = self.total_history_entries.saturating_add(1);
        self.dirty_lineages.insert(target);
        out.push_contract_event(&ProvenanceRecordedEvent { target, entry });
    }

    fn run_tick(
        &mut self,
        tick: u64,
        events: &[CoreEvent],
        query: &dyn WorldQuery,
        store: &mut dyn RawTypedStore,
    ) -> TickOutput {
        let mut out = TickOutput::new();
        let mut ui_dirty = false;
        let mut has_assign = false;
        let mut has_generate = false;
        let mut has_record = false;
        let mut has_jury_rig = false;
        let mut has_disasm_done = false;
        let mut has_ui_updated = false;
        let mut saw_tick_started = false;

        let assign_id = ContractTopic::of_command::<AssignEntityNameCmd>().interface_id;
        let gen_id = ContractTopic::of_command::<GenerateEntityNameCmd>().interface_id;
        let rec_id = ContractTopic::of_command::<RecordProvenanceCmd>().interface_id;
        let rig_id = ContractTopic::of_command::<JuryRigPartCmd>().interface_id;
        let disasm_id = ContractTopic::of::<DisassemblyCompletedEvent>().interface_id;
        let ui_upd_id = ContractTopic::of::<UiTreeUpdatedEvent>().interface_id;

        for ev in events {
            match ev {
                CoreEvent::TickStarted(_) => {
                    saw_tick_started = true;
                }
                CoreEvent::EntitySpawned(spawned) => {
                    self.names
                        .entry(spawned.entity)
                        .or_insert_with(|| resolve_name(query, self.seed, spawned.entity));
                    ui_dirty = true;
                }
                CoreEvent::EntityDespawned(id) => {
                    // Preserve historical names & lineages so past provenance entries stay
                    // 100% readable, while releasing active jury-rig slots owned by a despawned pawn.
                    let owned_keys: Vec<(EntityId, BodyPartId)> = self
                        .jury_rigs
                        .keys()
                        .copied()
                        .filter(|(pawn, _)| pawn == id)
                        .collect();
                    for key in &owned_keys {
                        if let Some(rec) = self.jury_rigs.remove(key) {
                            self.installed_salvage.remove(&rec.salvage_entity);
                        }
                    }
                    if !owned_keys.is_empty() {
                        self.dirty_lineages.insert(*id);
                        ui_dirty = true;
                    }
                    if self.last_focused_pawn == Some(*id) {
                        ui_dirty = true;
                    }
                }
                CoreEvent::SliceMounted(mounted_id)
                    if mounted_id == SLICE_ID || mounted_id == "slice-ui-base" =>
                {
                    self.last_emitted_ui_hash = None;
                    self.last_summary_hash = None;
                    ui_dirty = true;
                }
                CoreEvent::ContractCommand(cmd) if cmd.interface_id == assign_id => {
                    has_assign = true;
                }
                CoreEvent::ContractCommand(cmd) if cmd.interface_id == gen_id => {
                    has_generate = true;
                }
                CoreEvent::ContractCommand(cmd) if cmd.interface_id == rec_id => {
                    has_record = true;
                }
                CoreEvent::ContractCommand(cmd) if cmd.interface_id == rig_id => {
                    has_jury_rig = true;
                }
                CoreEvent::Contract(ev) if ev.interface_id == disasm_id => {
                    has_disasm_done = true;
                }
                CoreEvent::Contract(ev) if ev.interface_id == ui_upd_id => {
                    has_ui_updated = true;
                }
                _ => {}
            }
        }

        // Ensure all live pawns spawned before slice mount receive a deterministic name.
        let live_pawns = query.entities_with_tag(TAG_ACTOR_PAWN);
        for &pawn in &live_pawns {
            if let std::collections::btree_map::Entry::Vacant(slot) = self.names.entry(pawn) {
                slot.insert(resolve_name(query, self.seed, pawn));
                ui_dirty = true;
            }
        }

        if has_assign {
            for cmd in decode_contract_commands::<AssignEntityNameCmd>(events)
                .into_iter()
                .flatten()
            {
                let trimmed = cmd.display_name.trim();
                if !trimmed.is_empty() {
                    self.names
                        .insert(cmd.entity, (cmd.archetype, trimmed.to_string()));
                    self.explicit_names.insert(cmd.entity);
                    self.dirty_lineages.insert(cmd.entity);
                    ui_dirty = true;
                }
            }
        }

        if has_generate {
            for cmd in decode_contract_commands::<GenerateEntityNameCmd>(events)
                .into_iter()
                .flatten()
            {
                let generated = query
                    .naming_pool(&cmd.archetype)
                    .and_then(|p| {
                        lib_provenance_contract::naming::contributed_name(
                            self.seed,
                            cmd.entity,
                            &cmd.archetype,
                            &p,
                        )
                    })
                    .unwrap_or_else(|| {
                        generate_cyberpunk_name(
                            self.seed,
                            cmd.entity,
                            &cmd.archetype,
                            cmd.corp_hint.as_deref(),
                        )
                    });
                self.names.insert(cmd.entity, (cmd.archetype, generated));
                self.explicit_names.insert(cmd.entity);
                self.dirty_lineages.insert(cmd.entity);
                ui_dirty = true;
            }
        }

        if has_record {
            for cmd in decode_contract_commands::<RecordProvenanceCmd>(events)
                .into_iter()
                .flatten()
            {
                let actor_display_name = if let Some(name) = cmd.actor_name_override {
                    name
                } else if let Some(actor_id) = cmd.actor_id {
                    self.ensure_named(actor_id, pool::MACHINE, None)
                } else {
                    String::new()
                };
                let entry = ProvenanceEntry {
                    tick: cmd.tick_override.unwrap_or(tick),
                    kind: cmd.kind,
                    actor_id: cmd.actor_id,
                    actor_display_name,
                    target_part: cmd.target_part,
                    detail: cmd.detail,
                };
                self.append_entry(cmd.target, entry, &mut out);
                ui_dirty = true;
            }
        }

        if has_disasm_done {
            for ev in decode_contract_events::<DisassemblyCompletedEvent>(events)
                .into_iter()
                .flatten()
            {
                let source_name = self
                    .display_name(ev.target_entity)
                    .map(ToOwned::to_owned)
                    .unwrap_or_else(|| self.ensure_named(ev.target_entity, pool::MACHINE, None));
                let worker_name = self.ensure_named(ev.worker, pool::PAWN, None);
                for scrap_id in ev.scrap_entities {
                    self.ensure_named(scrap_id, pool::SALVAGE, None);
                    let entry = ProvenanceEntry {
                        tick,
                        kind: ProvenanceEventKind::Salvaged,
                        actor_id: Some(ev.worker),
                        actor_display_name: worker_name.clone(),
                        target_part: None,
                        detail: format!("Salvaged from {source_name}"),
                    };
                    self.append_entry(scrap_id, entry, &mut out);
                }
                ui_dirty = true;
            }
        }

        if saw_tick_started && !self.jury_rigs.is_empty() {
            let broken: Vec<(EntityId, BodyPartId)> = self
                .jury_rigs
                .iter()
                .filter(|(_, rec)| tick > rec.installed_tick.saturating_add(1))
                .filter(|((pawn, part), _)| {
                    store
                        .get(entity_stat_snapshot_key(*pawn))
                        .ok()
                        .flatten()
                        .and_then(|snap| snap.effective_body_part(*part))
                        .is_some_and(|hp| hp <= f32::EPSILON)
                })
                .map(|(&key, _)| key)
                .collect();
            if self.reconcile_broken_jury_rigs(tick, broken, &mut out) {
                ui_dirty = true;
            }
        }

        if has_jury_rig {
            for cmd in decode_contract_commands::<JuryRigPartCmd>(events)
                .into_iter()
                .flatten()
            {
                self.handle_jury_rig(tick, cmd, query, store, &mut out);
                ui_dirty = true;
            }
        }

        // Flush per-entity provenance snapshots to Tier 3 TypedStore for dirty entities
        // (explicitly named, lineage-updated, or jury-rigged — avoiding mass empty KV writes).
        let dirty: Vec<EntityId> = core::mem::take(&mut self.dirty_lineages)
            .into_iter()
            .collect();
        for entity in dirty {
            let snap = self.build_entity_snapshot(entity);
            let _ = store.set(entity_provenance_key(entity), &snap);
        }

        let focus_override = if has_ui_updated {
            decode_contract_events::<UiTreeUpdatedEvent>(events)
                .into_iter()
                .flatten()
                .last()
                .and_then(|e| e.selected_pawn)
        } else {
            None
        };
        let focused = focus_override
            .or_else(|| {
                store
                    .get(UI_FOCUS_KEY)
                    .ok()
                    .flatten()
                    .and_then(|f| f.selected_pawn)
            })
            .filter(|id| live_pawns.contains(id))
            .or_else(|| live_pawns.first().copied());

        if focused != self.last_focused_pawn {
            self.last_focused_pawn = focused;
            ui_dirty = true;
        }

        let summary = self.build_summary_snapshot(focused);
        let summary_hash = fnv1a_64(&summary.encode());
        if self.last_summary_hash != Some(summary_hash) {
            if store.set(PROVENANCE_SUMMARY_KEY, &summary).is_ok() {
                self.last_summary_hash = Some(summary_hash);
            }
            ui_dirty = true;
        }

        if ui_dirty || self.last_emitted_ui_hash.is_none() {
            if focused.is_some() {
                let cmd = ui::project_provenance_panel(&summary);
                let hash = fnv1a_64(&cmd.encode_contract());
                if self.last_emitted_ui_hash != Some(hash) {
                    out.push_contract_command(&cmd);
                    self.last_emitted_ui_hash = Some(hash);
                }
            } else if self.last_emitted_ui_hash.take().is_some() {
                out.push_contract_command(&RemoveUiPanelCmd::new(
                    ui::PROVENANCE_PANEL_ID,
                    SLICE_ID,
                ));
            }
        }

        out
    }

    fn build_entity_snapshot(&self, entity: EntityId) -> EntityProvenanceSnapshot {
        let (archetype, display_name) = self
            .names
            .get(&entity)
            .cloned()
            .unwrap_or_else(|| (pool::MACHINE.into(), format!("Entity #{}", entity.index)));
        let (total_recorded, entries) = self
            .lineages
            .get(&entity)
            .map(|l| (l.total_recorded, l.entries.iter().cloned().collect()))
            .unwrap_or_default();
        let jury_rigged_parts = self.jury_rigs_for_pawn(entity);
        EntityProvenanceSnapshot {
            entity,
            display_name,
            archetype,
            total_recorded,
            entries,
            jury_rigged_parts,
        }
    }

    fn build_summary_snapshot(&self, focused: Option<EntityId>) -> ProvenanceSummarySnapshot {
        let (focused_name, focused_recent_lines, focused_jury_rigs) = if let Some(entity) = focused
        {
            let name = self
                .display_name(entity)
                .map(ToOwned::to_owned)
                .unwrap_or_else(|| format!("Runner #{}", entity.index));
            let lines = self
                .lineages
                .get(&entity)
                .map(|l| {
                    l.entries
                        .iter()
                        .rev()
                        .take(MAX_SUMMARY_RECENT_LINES)
                        .map(ProvenanceEntry::format_line)
                        .collect()
                })
                .unwrap_or_default();
            let rigs = self.jury_rigs_for_pawn(entity);
            (name, lines, rigs)
        } else {
            (String::new(), Vec::new(), Vec::new())
        };

        ProvenanceSummarySnapshot {
            named_entities: u32::try_from(self.names.len()).unwrap_or(u32::MAX),
            tracked_lineages: u32::try_from(self.lineages.len()).unwrap_or(u32::MAX),
            total_history_entries: self.total_history_entries,
            active_jury_rigs: u32::try_from(self.jury_rigs.len()).unwrap_or(u32::MAX),
            rejected_jury_rigs: self.rejected_jury_rigs,
            focused_entity: focused,
            focused_name,
            focused_recent_lines,
            focused_jury_rigs,
        }
    }
}
