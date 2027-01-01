//! Simulation tick loop, `Slice` trait impl, Tier 3 snapshot publishing, and HUD projection
//! for `slice-firmware`.

mod ecology;
mod handlers;

use chromaturm_slice_sdk::{
    ContractTopic, CoreEvent, CorePrimitive, ElementRegistration, EntityId, EventTopic,
    FallbackChain, RawTypedStore, SchemaTyped, Slice, SliceContractCommand, SliceError, Snapshot,
    TAG_ACTOR_PAWN, TAG_POWERED_ELECTRONIC, TickOutput, TypedStore, Vec3, WorldQuery,
    decode_contract_commands, decode_contract_events, fnv1a_64,
};
use lib_firmware_contract::{
    ChromeGlitchEvent, ChromeOverclockExpiredEvent, ChromeOverclockedEvent,
    DeactivateFirmwareEmitterCmd, FIRMWARE_SUMMARY_KEY, FirmwareActionRejectedEvent,
    FirmwareInfectedEvent, FirmwarePatchedEvent, FirmwareSummarySnapshot, OverclockChromeCmd,
    PatchFirmwareCmd, RegisterFirmwareEmitterCmd, SelectFirmwareTargetCmd,
    compute_firewall_resistance, effective_bandwidth, entity_firmware_state_key,
};
use lib_stat_contract::entity_stat_snapshot_key;
use lib_ui_contract::{RemoveUiPanelCmd, UI_FOCUS_KEY, UiTreeUpdatedEvent};
use lib_vending_contract::MegacorpRetaliationEvent;

use crate::SLICE_ID;
use crate::content::ELEMENT_ROGUE_SIGNAL_BEACON;
use crate::state::FirmwareSlice;
use crate::ui;

impl Slice for FirmwareSlice {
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

    fn registered_elements(&self) -> Vec<ElementRegistration> {
        vec![
            ElementRegistration::new(
                ELEMENT_ROGUE_SIGNAL_BEACON,
                FallbackChain::builder()
                    .prefer_tag("tag:powered_electronic")
                    .floor(CorePrimitive::PropStatic),
            )
            .with_tag("wireless_emitter")
            .with_tag("cyberpunk_prop")
            .with_tag(TAG_POWERED_ELECTRONIC),
        ]
    }

    fn published_contracts(&self) -> &[ContractTopic] {
        const PUBLISHED: &[ContractTopic] = &[
            ContractTopic::of::<FirmwareInfectedEvent>(),
            ContractTopic::of::<ChromeGlitchEvent>(),
            ContractTopic::of::<FirmwarePatchedEvent>(),
            ContractTopic::of::<ChromeOverclockedEvent>(),
            ContractTopic::of::<ChromeOverclockExpiredEvent>(),
            ContractTopic::of::<FirmwareActionRejectedEvent>(),
        ];
        PUBLISHED
    }

    fn contract_subscriptions(&self) -> &[ContractTopic] {
        const SUBS: &[ContractTopic] = &[
            ContractTopic::of::<MegacorpRetaliationEvent>(),
            ContractTopic::of::<UiTreeUpdatedEvent>(),
        ];
        SUBS
    }

    fn handled_contract_commands(&self) -> &[ContractTopic] {
        const CMDS: &[ContractTopic] = &[
            ContractTopic::of_command::<RegisterFirmwareEmitterCmd>(),
            ContractTopic::of_command::<DeactivateFirmwareEmitterCmd>(),
            ContractTopic::of_command::<PatchFirmwareCmd>(),
            ContractTopic::of_command::<lib_firmware_contract::BlindCmd>(),
            ContractTopic::of_command::<OverclockChromeCmd>(),
            ContractTopic::of_command::<SelectFirmwareTargetCmd>(),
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

impl FirmwareSlice {
    fn run_tick(
        &mut self,
        tick: u64,
        events: &[CoreEvent],
        query: &dyn WorldQuery,
        store: &mut dyn RawTypedStore,
    ) -> TickOutput {
        let mut out = TickOutput::new();
        let mut saw_tick_started = false;
        let mut ui_dirty = false;
        for cmd in decode_contract_commands::<lib_firmware_contract::BlindCmd>(events)
            .into_iter()
            .flatten()
        {
            let strain = lib_firmware_contract::FirmwareStrain::CorpJammer;
            if query.entity_has_tag(cmd.target, TAG_ACTOR_PAWN)
                && query.entity_transform(cmd.netrunner).is_some()
                && !self.is_immune(cmd.target, strain, tick)
                && !self.infections.contains_key(&cmd.target)
            {
                self.apply_infection(
                    tick,
                    cmd.target,
                    strain,
                    Some(cmd.netrunner),
                    false,
                    true,
                    &mut out,
                );
                ui_dirty = true;
            }
        }

        let reg_id = ContractTopic::of_command::<RegisterFirmwareEmitterCmd>().interface_id;
        let deact_id = ContractTopic::of_command::<DeactivateFirmwareEmitterCmd>().interface_id;
        let patch_id = ContractTopic::of_command::<PatchFirmwareCmd>().interface_id;
        let oc_id = ContractTopic::of_command::<OverclockChromeCmd>().interface_id;
        let sel_id = ContractTopic::of_command::<SelectFirmwareTargetCmd>().interface_id;
        let retal_id = ContractTopic::of::<MegacorpRetaliationEvent>().interface_id;
        let ui_upd_id = ContractTopic::of::<UiTreeUpdatedEvent>().interface_id;

        let mut has_reg = false;
        let mut has_deact = false;
        let mut has_patch = false;
        let mut has_oc = false;
        let mut has_sel = false;
        let mut has_retal = false;
        let mut has_ui_updated = false;

        for ev in events {
            match ev {
                CoreEvent::TickStarted(_) => saw_tick_started = true,
                CoreEvent::EntityDespawned(id) => {
                    self.handle_entity_despawned(*id, &mut out);
                    ui_dirty = true;
                }
                CoreEvent::SliceMounted(mounted_id)
                    if mounted_id == SLICE_ID || mounted_id == "slice-ui-base" =>
                {
                    self.last_summary_hash = None;
                    self.last_emitted_ui_hash = None;
                    ui_dirty = true;
                }
                CoreEvent::ContractCommand(cmd) if cmd.interface_id == reg_id => has_reg = true,
                CoreEvent::ContractCommand(cmd) if cmd.interface_id == deact_id => {
                    has_deact = true;
                }
                CoreEvent::ContractCommand(cmd) if cmd.interface_id == patch_id => {
                    has_patch = true;
                }
                CoreEvent::ContractCommand(cmd) if cmd.interface_id == oc_id => has_oc = true,
                CoreEvent::ContractCommand(cmd) if cmd.interface_id == sel_id => has_sel = true,
                CoreEvent::Contract(ev) if ev.interface_id == retal_id => has_retal = true,
                CoreEvent::Contract(ev) if ev.interface_id == ui_upd_id => has_ui_updated = true,
                _ => {}
            }
        }

        if has_retal {
            for ev in decode_contract_events::<MegacorpRetaliationEvent>(events)
                .into_iter()
                .flatten()
            {
                self.handle_megacorp_retaliation(ev, tick, &mut out);
                ui_dirty = true;
            }
        }

        if has_reg {
            for cmd in decode_contract_commands::<RegisterFirmwareEmitterCmd>(events)
                .into_iter()
                .flatten()
            {
                self.handle_register_emitter(cmd);
                ui_dirty = true;
            }
        }

        if has_deact {
            for cmd in decode_contract_commands::<DeactivateFirmwareEmitterCmd>(events)
                .into_iter()
                .flatten()
            {
                self.handle_deactivate_emitter(cmd, &mut out);
                ui_dirty = true;
            }
        }

        if has_sel {
            for cmd in decode_contract_commands::<SelectFirmwareTargetCmd>(events)
                .into_iter()
                .flatten()
            {
                self.selected_target = cmd.target;
                ui_dirty = true;
            }
        }

        if has_patch {
            for cmd in decode_contract_commands::<PatchFirmwareCmd>(events)
                .into_iter()
                .flatten()
            {
                self.handle_patch(tick, cmd, query, store, &mut out);
                ui_dirty = true;
            }
        }

        if has_oc {
            for cmd in decode_contract_commands::<OverclockChromeCmd>(events)
                .into_iter()
                .flatten()
            {
                self.handle_overclock(tick, cmd, query, store, &mut out);
                ui_dirty = true;
            }
        }

        if saw_tick_started {
            self.step_ecology(tick, query, store, &mut out);
        }

        // Flush dirty per-entity Tier 3 snapshots.
        let dirty: Vec<EntityId> = core::mem::take(&mut self.dirty_entities)
            .into_iter()
            .collect();
        for entity in dirty {
            let snap = self.entity_snapshot(entity);
            let _ = store.set(entity_firmware_state_key(entity), &snap);
        }

        // Resolve focused pawn for live SIGNAL / FIRMWARE HUD projection.
        let live_pawns = query.entities_with_tag(TAG_ACTOR_PAWN);
        let focus_override = if has_ui_updated {
            decode_contract_events::<UiTreeUpdatedEvent>(events)
                .into_iter()
                .flatten()
                .last()
                .and_then(|e| e.selected_pawn)
        } else {
            None
        };
        let focused_pawn = self
            .selected_target
            .filter(|id| query.entity_transform(*id).is_some())
            .or(focus_override)
            .or_else(|| {
                store
                    .get(UI_FOCUS_KEY)
                    .ok()
                    .flatten()
                    .and_then(|f| f.selected_pawn)
            })
            .filter(|id| query.entity_transform(*id).is_some())
            .or_else(|| live_pawns.first().copied());

        if focused_pawn != self.last_focused_pawn {
            self.last_focused_pawn = focused_pawn;
            ui_dirty = true;
        }

        let summary = self.build_summary_snapshot(focused_pawn, store);
        let summary_hash = fnv1a_64(&summary.encode());
        if self.last_summary_hash != Some(summary_hash) {
            if store.set(FIRMWARE_SUMMARY_KEY, &summary).is_ok() {
                self.last_summary_hash = Some(summary_hash);
            }
            ui_dirty = true;
        }

        if ui_dirty || self.last_emitted_ui_hash.is_none() {
            if summary.active_emitters > 0
                || summary.infected_entities > 0
                || summary.active_overclocks > 0
                || summary.focused_entity.is_some()
            {
                let cmd = ui::project_firmware_panel(&summary);
                let hash = fnv1a_64(&cmd.encode_contract());
                if self.last_emitted_ui_hash != Some(hash) {
                    out.push_contract_command(&cmd);
                    self.last_emitted_ui_hash = Some(hash);
                }
            } else if self.last_emitted_ui_hash.take().is_some() {
                out.push_contract_command(&RemoveUiPanelCmd::new(ui::FIRMWARE_PANEL_ID, SLICE_ID));
            }
        }

        out
    }

    fn build_summary_snapshot(
        &self,
        focused_entity: Option<EntityId>,
        store: &dyn RawTypedStore,
    ) -> FirmwareSummarySnapshot {
        let active_emitters =
            u32::try_from(self.emitters.values().filter(|e| e.active).count()).unwrap_or(u32::MAX);
        let infected_entities = u32::try_from(self.infections.len()).unwrap_or(u32::MAX);
        let active_overclocks = u32::try_from(self.overclocks.len()).unwrap_or(u32::MAX);

        let focused_infection = focused_entity.and_then(|e| self.infections.get(&e).copied());
        let focused_overclock = focused_entity.and_then(|e| self.overclocks.get(&e).copied());
        let focused_immunity_count = focused_entity
            .and_then(|e| self.immunities.get(&e))
            .map_or(0, |v| u32::try_from(v.len()).unwrap_or(u32::MAX));

        let focused_bw = focused_entity.map_or(lib_firmware_contract::DEFAULT_BANDWIDTH, |e| {
            let snap = store.get(entity_stat_snapshot_key(e)).ok().flatten();
            effective_bandwidth(snap.as_ref())
        });
        let focused_firewall_score = compute_firewall_resistance(focused_bw);

        FirmwareSummarySnapshot {
            active_emitters,
            infected_entities,
            active_overclocks,
            total_infections: self.total_infections,
            total_glitches: self.total_glitches,
            total_patches: self.total_patches,
            total_overclocks: self.total_overclocks,
            megacorp_emitters_seeded: self.megacorp_emitters_seeded,
            focused_entity,
            focused_infection,
            focused_overclock,
            focused_immunity_count,
            focused_firewall_score,
        }
    }
}

pub(super) fn distance_3d(a: Vec3, b: Vec3) -> f32 {
    let dx = a.x - b.x;
    let dy = a.y - b.y;
    let dz = a.z - b.z;
    (dx * dx + dy * dy + dz * dz).sqrt()
}
