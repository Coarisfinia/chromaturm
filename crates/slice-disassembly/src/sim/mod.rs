//! Simulation tick loop & `Slice` implementation for `slice-disassembly`.

mod handlers;

use chromaturm_slice_sdk::{
    ContractTopic, CoreEvent, EntityId, EventTopic, RawTypedStore, Slice, SliceContractCommand,
    SliceError, Snapshot, TAG_ACTOR_PAWN, TickOutput, TypedStore, WorldQuery, fnv1a_64,
};
use lib_disassembly_contract::{
    ASSEMBLY_SKILL, AssemblyCompletedEvent, DISASSEMBLY_SUMMARY_KEY, DesignateAssembleCmd,
    DesignateDisassembleCmd, DisassemblyCompletedEvent, PawnAssemblyHudInfo,
    RegisterAssemblyRecipeCmd, RegisterDisassemblyRecipeCmd, WRIST_TORCH_HP,
    derive_assembly_skill_from_stats,
};
use lib_jobs_contract::{CancelJobCmd, JobCancelledEvent, JobCompletedEvent};
use lib_stat_contract::{
    RemoveRigAttachmentCmd, SetRigAttachmentCmd, SetStatCmd, StatTableSnapshot,
    entity_stat_snapshot_key,
};
use lib_ui_contract::{UI_FOCUS_KEY, UiTreeUpdatedEvent};

use crate::SLICE_ID;
use crate::content::{ATTACHMENT_WRIST_TORCH, emit_stat_registrations, wrist_torch_attachment};
use crate::state::DisassemblySlice;
use crate::ui::project_disassembly_panel;

impl Slice for DisassemblySlice {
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
            ContractTopic::of::<DisassemblyCompletedEvent>(),
            ContractTopic::of::<AssemblyCompletedEvent>(),
        ];
        PUBLISHED
    }

    fn contract_subscriptions(&self) -> &[ContractTopic] {
        const SUBS: &[ContractTopic] = &[
            ContractTopic::of::<JobCompletedEvent>(),
            ContractTopic::of::<JobCancelledEvent>(),
            ContractTopic::of::<UiTreeUpdatedEvent>(),
        ];
        SUBS
    }

    fn handled_contract_commands(&self) -> &[ContractTopic] {
        const CMDS: &[ContractTopic] = &[
            ContractTopic::of_command::<RegisterDisassemblyRecipeCmd>(),
            ContractTopic::of_command::<RegisterAssemblyRecipeCmd>(),
            ContractTopic::of_command::<DesignateDisassembleCmd>(),
            ContractTopic::of_command::<DesignateAssembleCmd>(),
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
        let mut out = TickOutput::new();
        let mut saw_tick_started = false;
        let mut ui_dirty = false;
        let ui_updated_id = ContractTopic::of::<UiTreeUpdatedEvent>().interface_id;

        for event in events {
            match event {
                CoreEvent::TickStarted(_) => saw_tick_started = true,
                CoreEvent::SliceMounted(mounted)
                    if mounted == SLICE_ID
                        || mounted == "slice-pawn-stats"
                        || mounted == "slice-anatomy"
                        || mounted == "slice-ui-base" =>
                {
                    if mounted == SLICE_ID || mounted == "slice-pawn-stats" {
                        self.registered_stats = false;
                        self.last_synced_skill.clear();
                    }
                    if mounted == SLICE_ID || mounted == "slice-anatomy" {
                        self.wrist_torch_equipped.clear();
                    }
                    self.last_emitted_ui_hash = None;
                    ui_dirty = true;
                }
                CoreEvent::SliceUnmounted(unmounted) => {
                    self.disassembly_recipes
                        .retain(|_, r| r.owner_slice != *unmounted);
                    self.assembly_recipes
                        .retain(|_, r| r.owner_slice != *unmounted);
                    ui_dirty = true;
                }
                CoreEvent::EntitySpawned(ev) => {
                    self.entity_elements
                        .insert(ev.entity, ev.element_id.clone());
                    self.handle_entity_spawned(ev, &mut out);
                }
                CoreEvent::EntityDespawned(dead) => {
                    self.entity_elements.remove(dead);
                    self.wrist_torch_equipped.remove(dead);
                    self.dirty_skill_pawns.remove(dead);
                    self.last_synced_skill.remove(dead);
                    let dead_disasm: Vec<_> = self
                        .pending_disassemblies
                        .iter()
                        .filter(|(_, p)| p.target_entity == *dead)
                        .map(|(&id, _)| id)
                        .collect();
                    for job_id in dead_disasm {
                        self.pending_disassemblies.remove(&job_id);
                        out.push_contract_command(&CancelJobCmd { job_id });
                    }
                    let dead_asm: Vec<_> = self
                        .pending_assemblies
                        .iter()
                        .filter(|(_, p)| p.material_entities.contains(dead))
                        .map(|(&id, _)| id)
                        .collect();
                    for job_id in dead_asm {
                        self.pending_assemblies.remove(&job_id);
                        out.push_contract_command(&CancelJobCmd { job_id });
                    }
                    if self.last_focused_pawn == Some(*dead) {
                        ui_dirty = true;
                    }
                }
                CoreEvent::Contract(ev) if ev.interface_id == ui_updated_id => {
                    ui_dirty = true;
                }
                _ => {}
            }
        }

        if saw_tick_started && !self.registered_stats {
            emit_stat_registrations(&mut out);
            self.registered_stats = true;
        }

        self.process_contract_commands(events, query, store, &mut out);
        self.process_job_events(events, query, store, &mut out);

        if saw_tick_started {
            self.sync_pawn_skills_and_implants(tick, query, store, &mut out);
        }

        self.publish_summary_and_hud(query, store, ui_dirty || saw_tick_started, &mut out);
        out
    }

    fn save(&self) -> Result<Snapshot, SliceError> {
        self.save_state()
    }

    fn load(&mut self, snapshot: Snapshot) -> Result<(), SliceError> {
        self.load_state(snapshot)
    }
}

impl DisassemblySlice {
    fn sync_pawn_skills_and_implants(
        &mut self,
        tick: u64,
        query: &dyn WorldQuery,
        store: &dyn RawTypedStore,
        out: &mut TickOutput,
    ) {
        let live_pawns = query.entities_with_tag(TAG_ACTOR_PAWN);
        // For normal colonies (<= 32 pawns), sync every pawn each tick; for 200+ pawn
        // stress colonies, sync a deterministic 16-pawn rolling slice plus focused/dirty pawns
        // so per-tick CPU work stays O(1) without polling StatChangedEvent bus traffic.
        let mut to_sync = core::mem::take(&mut self.dirty_skill_pawns);
        if live_pawns.len() <= 32 {
            to_sync.extend(live_pawns.iter().copied());
        } else if !live_pawns.is_empty() {
            if let Some(focused) = self.last_focused_pawn {
                to_sync.insert(focused);
            }
            let start = ((tick as usize) * 16) % live_pawns.len();
            for offset in 0..16.min(live_pawns.len()) {
                to_sync.insert(live_pawns[(start + offset) % live_pawns.len()]);
            }
        }

        for pawn in to_sync {
            if query.entity_transform(pawn).is_none() {
                self.wrist_torch_equipped.remove(&pawn);
                self.last_synced_skill.remove(&pawn);
                continue;
            }
            let Some(snap) = store.get(entity_stat_snapshot_key(pawn)).ok().flatten() else {
                continue;
            };
            let breakdown = derive_assembly_skill_from_stats(&snap);
            let rounded = (breakdown.effective_skill * 100.0).round() / 100.0;
            let current_stat = snap.effective(ASSEMBLY_SKILL).unwrap_or(9.0);
            let prev = self.last_synced_skill.get(&pawn).copied();
            if prev.is_none_or(|p| (p - rounded).abs() > 0.01)
                && (current_stat - rounded).abs() > 0.01
            {
                self.last_synced_skill.insert(pawn, rounded);
                out.push_contract_command(&SetStatCmd::new(pawn, ASSEMBLY_SKILL, rounded));
            }

            let torch_active = snap.effective(WRIST_TORCH_HP).unwrap_or(0.0) > 0.0;
            if torch_active {
                if self.wrist_torch_equipped.insert(pawn) {
                    out.push_contract_command(&SetRigAttachmentCmd::new(
                        pawn,
                        wrist_torch_attachment(),
                    ));
                }
            } else if self.wrist_torch_equipped.remove(&pawn) {
                out.push_contract_command(&RemoveRigAttachmentCmd::new(
                    pawn,
                    ATTACHMENT_WRIST_TORCH,
                ));
            }
        }
    }

    fn publish_summary_and_hud(
        &mut self,
        query: &dyn WorldQuery,
        store: &mut dyn RawTypedStore,
        allow_ui: bool,
        out: &mut TickOutput,
    ) {
        let live_pawns = query.entities_with_tag(TAG_ACTOR_PAWN);
        let focused = store
            .get(UI_FOCUS_KEY)
            .ok()
            .flatten()
            .and_then(|f| f.selected_pawn)
            .or_else(|| live_pawns.first().copied());

        let focused_changed = focused != self.last_focused_pawn;
        if focused_changed {
            self.last_focused_pawn = focused;
        }

        let focused_info = focused.map(|pawn| build_pawn_hud_info(pawn, store));
        let summary = self.build_summary_snapshot(focused_info);
        let summary_changed = self.last_published_summary.as_ref() != Some(&summary);
        if summary_changed {
            let _ = store.set(DISASSEMBLY_SUMMARY_KEY, &summary);
            self.last_published_summary = Some(summary.clone());
        }

        if allow_ui || summary_changed || focused_changed {
            let cmd = project_disassembly_panel(&summary);
            let hash = fnv1a_64(&cmd.encode_contract());
            if self.last_emitted_ui_hash != Some(hash) {
                self.last_emitted_ui_hash = Some(hash);
                out.push_contract_command(&cmd);
            }
        }
    }
}

pub(super) fn read_pawn_stats(pawn: EntityId, store: &dyn RawTypedStore) -> StatTableSnapshot {
    store
        .get(entity_stat_snapshot_key(pawn))
        .ok()
        .flatten()
        .unwrap_or_default()
}

fn build_pawn_hud_info(pawn: EntityId, store: &dyn RawTypedStore) -> PawnAssemblyHudInfo {
    let stats = read_pawn_stats(pawn, store);
    let b = derive_assembly_skill_from_stats(&stats);
    PawnAssemblyHudInfo {
        pawn,
        effective_skill: b.effective_skill,
        tempo_component: b.tempo_component,
        xp_component: b.xp_component,
        tool_component: b.tool_component,
        dexterity_factor: b.dexterity.dexterity_factor,
        intact_hands: b.dexterity.intact_hands,
        intact_fingers: b.dexterity.intact_fingers,
        recovery_rate: b.recovery_rate,
        speed_multiplier: b.speed_multiplier,
    }
}
