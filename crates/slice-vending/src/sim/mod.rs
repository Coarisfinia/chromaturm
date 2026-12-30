//! Simulation tick loop, `Slice` trait impl, Tier 3 snapshot publishing, and HUD projection
//! for `slice-vending`.

mod handlers;
mod tamper;

use chromaturm_slice_sdk::{
    ContractTopic, CoreEvent, CorePrimitive, ElementRegistration, EntityId, EventTopic,
    FallbackChain, RawTypedStore, SchemaTyped, Slice, SliceContractCommand, SliceError, Snapshot,
    TAG_ACTOR_PAWN, TAG_POWERED_ELECTRONIC, TickOutput, TypedStore, WorldQuery,
    decode_contract_commands, decode_contract_events, fnv1a_64,
};
use lib_inventory_contract::{EntityLocation, EntityLocationChangedEvent};
use lib_provenance_contract::{ProvenanceEventKind, RecordProvenanceCmd};
use lib_stat_contract::entity_stat_snapshot_key;
use lib_ui_contract::{RemoveUiPanelCmd, UI_FOCUS_KEY, UiTreeUpdatedEvent};
use lib_vending_contract::{
    BuyVendingItemCmd, DEFAULT_VENDING_CHASSIS_KG, DesignateVendingDisassembleCmd,
    DesignateVendingHackCmd, LockState, MegacorpRetaliationEvent, RegisterVendingMachineCmd,
    SelectVendingMachineCmd, SetPawnCreditsCmd, SetVendingBuyAllowedCmd, VENDING_SUMMARY_KEY,
    VendingActionRejectedEvent, VendingDisassemblyCompletedEvent, VendingHackCompletedEvent,
    VendingMachineKind, VendingPurchaseCompletedEvent, VendingSummarySnapshot,
    compute_vending_disassembly_chances_from_stats, compute_vending_hack_chances_from_stats,
    entity_vending_machine_key,
};

use crate::SLICE_ID;
use crate::content::{ELEMENT_ANCIENT_VENDING_MACHINE, ELEMENT_LIVING_MEGACORP_VENDING_MACHINE};
use crate::state::VendingSlice;
use crate::ui;

impl Slice for VendingSlice {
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
                ELEMENT_ANCIENT_VENDING_MACHINE,
                FallbackChain::builder()
                    .prefer_tag("tag:food_dispenser")
                    .floor(CorePrimitive::PropStatic),
            )
            .with_tag("food_dispenser")
            .with_tag("cyberpunk_prop")
            .with_tag("vending_machine")
            .with_tag("ancient_ruin"),
            ElementRegistration::new(
                ELEMENT_LIVING_MEGACORP_VENDING_MACHINE,
                FallbackChain::builder()
                    .prefer_tag("tag:food_dispenser")
                    .floor(CorePrimitive::PropStatic),
            )
            .with_tag("food_dispenser")
            .with_tag("cyberpunk_prop")
            .with_tag("vending_machine")
            .with_tag(TAG_POWERED_ELECTRONIC),
        ]
    }

    fn published_contracts(&self) -> &[ContractTopic] {
        const PUBLISHED: &[ContractTopic] = &[
            ContractTopic::of::<VendingPurchaseCompletedEvent>(),
            ContractTopic::of::<VendingActionRejectedEvent>(),
            ContractTopic::of::<VendingHackCompletedEvent>(),
            ContractTopic::of::<MegacorpRetaliationEvent>(),
            ContractTopic::of::<VendingDisassemblyCompletedEvent>(),
        ];
        PUBLISHED
    }

    fn contract_subscriptions(&self) -> &[ContractTopic] {
        const SUBS: &[ContractTopic] = &[
            ContractTopic::of::<EntityLocationChangedEvent>(),
            ContractTopic::of::<UiTreeUpdatedEvent>(),
        ];
        SUBS
    }

    fn handled_contract_commands(&self) -> &[ContractTopic] {
        const CMDS: &[ContractTopic] = &[
            ContractTopic::of_command::<RegisterVendingMachineCmd>(),
            ContractTopic::of_command::<SetVendingBuyAllowedCmd>(),
            ContractTopic::of_command::<SetPawnCreditsCmd>(),
            ContractTopic::of_command::<BuyVendingItemCmd>(),
            ContractTopic::of_command::<DesignateVendingHackCmd>(),
            ContractTopic::of_command::<DesignateVendingDisassembleCmd>(),
            ContractTopic::of_command::<SelectVendingMachineCmd>(),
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

impl VendingSlice {
    fn run_tick(
        &mut self,
        tick: u64,
        events: &[CoreEvent],
        query: &dyn WorldQuery,
        store: &mut dyn RawTypedStore,
    ) -> TickOutput {
        let mut out = TickOutput::new();
        let mut ui_dirty = false;

        let reg_id = ContractTopic::of_command::<RegisterVendingMachineCmd>().interface_id;
        let toggle_id = ContractTopic::of_command::<SetVendingBuyAllowedCmd>().interface_id;
        let credits_id = ContractTopic::of_command::<SetPawnCreditsCmd>().interface_id;
        let buy_id = ContractTopic::of_command::<BuyVendingItemCmd>().interface_id;
        let hack_id = ContractTopic::of_command::<DesignateVendingHackCmd>().interface_id;
        let disasm_id = ContractTopic::of_command::<DesignateVendingDisassembleCmd>().interface_id;
        let select_id = ContractTopic::of_command::<SelectVendingMachineCmd>().interface_id;
        let loc_id = ContractTopic::of::<EntityLocationChangedEvent>().interface_id;
        let ui_upd_id = ContractTopic::of::<UiTreeUpdatedEvent>().interface_id;

        let mut has_reg = false;
        let mut has_toggle = false;
        let mut has_credits = false;
        let mut has_buy = false;
        let mut has_hack = false;
        let mut has_disasm = false;
        let mut has_select = false;
        let mut has_loc = false;
        let mut has_ui_updated = false;

        for ev in events {
            match ev {
                CoreEvent::EntityDespawned(id) => {
                    if let Some(m) = self.machines.get_mut(id)
                        && !m.disassembled
                        && !m.despawned
                    {
                        m.despawned = true;
                        self.dirty_machines.insert(*id);
                        ui_dirty = true;
                    }
                }
                CoreEvent::SliceMounted(mounted_id)
                    if mounted_id == SLICE_ID || mounted_id == "slice-ui-base" =>
                {
                    self.last_summary_hash = None;
                    self.last_emitted_ui_hash = None;
                    ui_dirty = true;
                }
                CoreEvent::ContractCommand(cmd) if cmd.interface_id == reg_id => has_reg = true,
                CoreEvent::ContractCommand(cmd) if cmd.interface_id == toggle_id => {
                    has_toggle = true;
                }
                CoreEvent::ContractCommand(cmd) if cmd.interface_id == credits_id => {
                    has_credits = true;
                }
                CoreEvent::ContractCommand(cmd) if cmd.interface_id == buy_id => has_buy = true,
                CoreEvent::ContractCommand(cmd) if cmd.interface_id == hack_id => has_hack = true,
                CoreEvent::ContractCommand(cmd) if cmd.interface_id == disasm_id => {
                    has_disasm = true;
                }
                CoreEvent::ContractCommand(cmd) if cmd.interface_id == select_id => {
                    has_select = true;
                }
                CoreEvent::Contract(ev) if ev.interface_id == loc_id => has_loc = true,
                CoreEvent::Contract(ev) if ev.interface_id == ui_upd_id => has_ui_updated = true,
                _ => {}
            }
        }

        // Normalize expired timed lockouts back to Unlocked cleanly.
        for (&id, machine) in &mut self.machines {
            if let LockState::Timed { unlock_tick } = machine.lock_state
                && tick >= unlock_tick
            {
                machine.lock_state = LockState::Unlocked;
                self.dirty_machines.insert(id);
                ui_dirty = true;
            }
        }

        if has_loc {
            for ev in decode_contract_events::<EntityLocationChangedEvent>(events)
                .into_iter()
                .flatten()
            {
                if let Some(machine) = self.machines.get_mut(&ev.entity)
                    && !machine.disassembled
                    && !machine.despawned
                {
                    machine.location = ev.current;
                    self.dirty_machines.insert(ev.entity);
                    if let EntityLocation::CarriedBy(carrier) = ev.current {
                        out.push_contract_command(
                            &RecordProvenanceCmd::new(
                                ev.entity,
                                ProvenanceEventKind::PickedUp,
                                "hauled this vending machine",
                            )
                            .with_actor(carrier)
                            .with_tick(tick),
                        );
                    }
                    ui_dirty = true;
                }
            }
        }

        if has_reg {
            for cmd in decode_contract_commands::<RegisterVendingMachineCmd>(events)
                .into_iter()
                .flatten()
            {
                self.handle_register(tick, cmd, &mut out);
                ui_dirty = true;
            }
        }

        if has_credits {
            for cmd in decode_contract_commands::<SetPawnCreditsCmd>(events)
                .into_iter()
                .flatten()
            {
                self.pawn_credits.insert(cmd.pawn, cmd.credits);
            }
        }

        if has_toggle {
            for cmd in decode_contract_commands::<SetVendingBuyAllowedCmd>(events)
                .into_iter()
                .flatten()
            {
                self.handle_set_buy_allowed(cmd, &mut out);
                ui_dirty = true;
            }
        }

        if has_select {
            for cmd in decode_contract_commands::<SelectVendingMachineCmd>(events)
                .into_iter()
                .flatten()
            {
                self.selected_machine = cmd.machine_id;
                ui_dirty = true;
            }
        }

        if has_buy {
            for cmd in decode_contract_commands::<BuyVendingItemCmd>(events)
                .into_iter()
                .flatten()
            {
                self.handle_buy(tick, cmd, &mut out);
                ui_dirty = true;
            }
        }

        if has_hack {
            for cmd in decode_contract_commands::<DesignateVendingHackCmd>(events)
                .into_iter()
                .flatten()
            {
                self.handle_hack(tick, cmd, store, &mut out);
                ui_dirty = true;
            }
        }

        if has_disasm {
            for cmd in decode_contract_commands::<DesignateVendingDisassembleCmd>(events)
                .into_iter()
                .flatten()
            {
                self.handle_disassemble(tick, cmd, store, &mut out);
                ui_dirty = true;
            }
        }

        // Flush dirty per-machine Tier 3 snapshots.
        let dirty: Vec<EntityId> = core::mem::take(&mut self.dirty_machines)
            .into_iter()
            .collect();
        for id in dirty {
            if let Some(machine) = self.machines.get(&id) {
                let _ = store.set(entity_vending_machine_key(id), &machine.to_snapshot());
            }
        }

        // Resolve focused pawn for live hack & disassembly odds preview.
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
        let focused_pawn = focus_override
            .or_else(|| {
                store
                    .get(UI_FOCUS_KEY)
                    .ok()
                    .flatten()
                    .and_then(|f| f.selected_pawn)
            })
            .filter(|id| live_pawns.contains(id))
            .or_else(|| live_pawns.first().copied());

        if focused_pawn != self.last_focused_pawn {
            self.last_focused_pawn = focused_pawn;
            ui_dirty = true;
        }

        let summary = self.build_summary_snapshot(focused_pawn, store);
        let summary_hash = fnv1a_64(&summary.encode());
        if self.last_summary_hash != Some(summary_hash) {
            if store.set(VENDING_SUMMARY_KEY, &summary).is_ok() {
                self.last_summary_hash = Some(summary_hash);
            }
            ui_dirty = true;
        }

        if ui_dirty || self.last_emitted_ui_hash.is_none() {
            if summary.focused_machine_id.is_some()
                || summary.ancient_count > 0
                || summary.living_count > 0
            {
                let cmd = ui::project_vending_panel(&summary);
                let hash = fnv1a_64(&cmd.encode_contract());
                if self.last_emitted_ui_hash != Some(hash) {
                    out.push_contract_command(&cmd);
                    self.last_emitted_ui_hash = Some(hash);
                }
            } else if self.last_emitted_ui_hash.take().is_some() {
                out.push_contract_command(&RemoveUiPanelCmd::new(ui::VENDING_PANEL_ID, SLICE_ID));
            }
        }

        out
    }

    fn build_summary_snapshot(
        &self,
        focused_pawn: Option<EntityId>,
        store: &dyn RawTypedStore,
    ) -> VendingSummarySnapshot {
        let mut ancient_count = 0u32;
        let mut living_count = 0u32;
        for m in self.machines.values() {
            if m.disassembled || m.despawned {
                continue;
            }
            match m.kind {
                VendingMachineKind::Ancient => ancient_count = ancient_count.saturating_add(1),
                VendingMachineKind::LivingMegacorp => living_count = living_count.saturating_add(1),
            }
        }

        let focused_machine = self
            .selected_machine
            .and_then(|id| self.machines.get(&id))
            .filter(|m| !m.disassembled && !m.despawned)
            .or_else(|| {
                self.machines
                    .values()
                    .find(|m| !m.disassembled && !m.despawned)
            });

        let pawn_stats =
            focused_pawn.and_then(|p| store.get(entity_stat_snapshot_key(p)).ok().flatten());

        let (
            focused_machine_id,
            focused_machine_label,
            focused_machine_kind,
            focused_allow_buying,
            focused_lock_state,
            focused_restocking_disabled,
            focused_stock_count,
            focused_free_stock_count,
            focused_hack_preview,
            focused_disassembly_preview,
        ) = if let Some(m) = focused_machine {
            let hack_prev = compute_vending_hack_chances_from_stats(
                pawn_stats.as_ref(),
                m.kind,
                m.paid_item_count(),
            );
            let disasm_prev = compute_vending_disassembly_chances_from_stats(
                pawn_stats.as_ref(),
                m.kind,
                DEFAULT_VENDING_CHASSIS_KG,
            );
            (
                Some(m.machine_id),
                m.corp_name.clone(),
                Some(m.kind),
                m.allow_buying,
                m.lock_state,
                m.restocking_disabled,
                u32::try_from(m.stock.len()).unwrap_or(u32::MAX),
                m.free_item_count(),
                Some(hack_prev),
                Some(disasm_prev),
            )
        } else {
            (
                None,
                String::new(),
                None,
                false,
                LockState::Unlocked,
                false,
                0,
                0,
                None,
                None,
            )
        };

        VendingSummarySnapshot {
            ancient_count,
            living_count,
            dead_ledger_credits_lost: self.dead_ledger_credits_lost,
            living_corp_credits_spent: self.living_corp_credits_spent,
            total_hacks_attempted: self.total_hacks_attempted,
            total_retaliations: self.total_retaliations,
            total_disassembled: self.total_disassembled,
            focused_machine_id,
            focused_machine_label,
            focused_machine_kind,
            focused_allow_buying,
            focused_lock_state,
            focused_restocking_disabled,
            focused_stock_count,
            focused_free_stock_count,
            focused_hack_preview,
            focused_disassembly_preview,
        }
    }
}
