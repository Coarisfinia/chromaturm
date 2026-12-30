//! Command handlers for vending machine registration, manual buy toggles, and purchases.

use chromaturm_slice_sdk::{EntityId, TickOutput};
use lib_inventory_contract::{
    EntityLocation, PickUpEntityCmd, RegisterContainerCmd, RegisterItemCmd,
};
use lib_provenance_contract::{
    AssignEntityNameCmd, EntityArchetype, ProvenanceEventKind, RecordProvenanceCmd,
};
use lib_vending_contract::{
    BuyVendingItemCmd, DEFAULT_VENDING_CHASSIS_KG, LockState, RegisterVendingMachineCmd,
    SetVendingBuyAllowedCmd, VendingActionRejectReason, VendingActionRejectedEvent,
    VendingMachineKind, VendingPurchaseCompletedEvent,
};

use crate::content::{
    VENDING_CHASSIS_VOLUME_L, stock_item_composition, vending_chassis_composition,
    vending_container_spec,
};
use crate::state::{VendingMachineState, VendingSlice};

pub(super) fn emit_reject(
    out: &mut TickOutput,
    actor: EntityId,
    machine_id: EntityId,
    reason: VendingActionRejectReason,
) {
    out.push_contract_event(&VendingActionRejectedEvent {
        actor,
        machine_id,
        reason,
    });
}

impl VendingSlice {
    pub(super) fn handle_register(
        &mut self,
        tick: u64,
        cmd: RegisterVendingMachineCmd,
        out: &mut TickOutput,
    ) {
        let allow_buying = cmd
            .allow_buying
            .unwrap_or_else(|| cmd.kind.default_allow_buying());
        let restocking_disabled = matches!(cmd.kind, VendingMachineKind::Ancient);
        let corp_name = if cmd.corp_name.trim().is_empty() {
            match cmd.kind {
                VendingMachineKind::Ancient => "Pre-Megablock OmniVend".to_string(),
                VendingMachineKind::LivingMegacorp => "Kuroda-Sato Corp".to_string(),
            }
        } else {
            cmd.corp_name.trim().to_string()
        };

        let machine_id = cmd.machine_id;
        let location = cmd.location;
        let stock = cmd.stock;

        // Register the machine itself as a haulable physical item & container in `slice-inventory`.
        out.push_contract_command(&RegisterItemCmd {
            entity: machine_id,
            name: format!("{corp_name} Vending Machine"),
            weight_kg: DEFAULT_VENDING_CHASSIS_KG,
            volume_l: VENDING_CHASSIS_VOLUME_L,
            composition: vending_chassis_composition(),
            equipment: None,
            initial_location: location,
        });
        out.push_contract_command(&RegisterContainerCmd {
            entity: machine_id,
            owner: None,
            spec: vending_container_spec(),
            location,
        });
        for item in &stock {
            out.push_contract_command(&RegisterItemCmd {
                entity: item.item_entity,
                name: item.name.clone(),
                weight_kg: item.weight_kg,
                volume_l: item.volume_l,
                composition: stock_item_composition(),
                equipment: None,
                initial_location: EntityLocation::ContainedIn(machine_id),
            });
        }

        // Register persistent name & manufacturing provenance in `slice-provenance`.
        out.push_contract_command(&AssignEntityNameCmd::new(
            machine_id,
            format!("{corp_name} Vender"),
            EntityArchetype::VendingMachine,
        ));
        let mfr_detail = match cmd.kind {
            VendingMachineKind::Ancient => {
                format!("Ancient derelict vending unit manufactured by {corp_name}")
            }
            VendingMachineKind::LivingMegacorp => {
                format!("Active corporate vending unit operated by {corp_name}")
            }
        };
        out.push_contract_command(
            &RecordProvenanceCmd::new(machine_id, ProvenanceEventKind::Manufactured, mfr_detail)
                .with_tick(tick),
        );

        self.machines.insert(
            machine_id,
            VendingMachineState {
                machine_id,
                kind: cmd.kind,
                corp_name,
                allow_buying,
                lock_state: LockState::Unlocked,
                restocking_disabled,
                retaliation_triggered: false,
                disassembled: false,
                despawned: false,
                location,
                stock,
                hack_attempts: 0,
            },
        );
        if self.selected_machine.is_none() {
            self.selected_machine = Some(machine_id);
        }
        self.dirty_machines.insert(machine_id);
    }

    pub(super) fn handle_set_buy_allowed(
        &mut self,
        cmd: SetVendingBuyAllowedCmd,
        out: &mut TickOutput,
    ) {
        let Some(machine) = self.machines.get_mut(&cmd.machine_id) else {
            emit_reject(
                out,
                cmd.machine_id,
                cmd.machine_id,
                VendingActionRejectReason::MachineNotFound,
            );
            return;
        };
        if machine.disassembled {
            emit_reject(
                out,
                cmd.machine_id,
                cmd.machine_id,
                VendingActionRejectReason::AlreadyDisassembled,
            );
            return;
        }
        if machine.despawned {
            emit_reject(
                out,
                cmd.machine_id,
                cmd.machine_id,
                VendingActionRejectReason::MachineDespawned,
            );
            return;
        }
        machine.allow_buying = cmd.allowed;
        self.dirty_machines.insert(cmd.machine_id);
    }

    pub(super) fn handle_buy(&mut self, tick: u64, cmd: BuyVendingItemCmd, out: &mut TickOutput) {
        let Some(machine) = self.machines.get_mut(&cmd.machine_id) else {
            emit_reject(
                out,
                cmd.buyer,
                cmd.machine_id,
                VendingActionRejectReason::MachineNotFound,
            );
            return;
        };
        if machine.disassembled {
            emit_reject(
                out,
                cmd.buyer,
                cmd.machine_id,
                VendingActionRejectReason::AlreadyDisassembled,
            );
            return;
        }
        if machine.despawned {
            emit_reject(
                out,
                cmd.buyer,
                cmd.machine_id,
                VendingActionRejectReason::MachineDespawned,
            );
            return;
        }
        if machine.lock_state.is_locked_at(tick) {
            emit_reject(
                out,
                cmd.buyer,
                cmd.machine_id,
                VendingActionRejectReason::MachineLocked,
            );
            return;
        }

        let Some(idx) = machine
            .stock
            .iter()
            .position(|item| item.item_entity == cmd.item_entity)
        else {
            emit_reject(
                out,
                cmd.buyer,
                cmd.machine_id,
                VendingActionRejectReason::ItemNotFound,
            );
            return;
        };

        let price = machine.stock[idx].price_credits;
        let kind = machine.kind;
        if price > 0 {
            if !machine.allow_buying {
                emit_reject(
                    out,
                    cmd.buyer,
                    cmd.machine_id,
                    VendingActionRejectReason::BuyingNotAllowed,
                );
                return;
            }
            let balance = self.pawn_credits.get(&cmd.buyer).copied().unwrap_or(0);
            if balance < u64::from(price) {
                emit_reject(
                    out,
                    cmd.buyer,
                    cmd.machine_id,
                    VendingActionRejectReason::InsufficientCredits,
                );
                return;
            }
            self.pawn_credits
                .insert(cmd.buyer, balance - u64::from(price));
            if kind == VendingMachineKind::Ancient {
                self.dead_ledger_credits_lost = self
                    .dead_ledger_credits_lost
                    .saturating_add(u64::from(price));
            } else {
                self.living_corp_credits_spent = self
                    .living_corp_credits_spent
                    .saturating_add(u64::from(price));
            }
        }

        let Some(machine) = self.machines.get_mut(&cmd.machine_id) else {
            return;
        };
        let item = machine.stock.remove(idx);
        let dead_ledger_lost = price > 0 && kind == VendingMachineKind::Ancient;
        self.dirty_machines.insert(cmd.machine_id);

        out.push_contract_command(&PickUpEntityCmd {
            carrier: cmd.buyer,
            item: item.item_entity,
        });
        out.push_contract_event(&VendingPurchaseCompletedEvent {
            buyer: cmd.buyer,
            machine_id: cmd.machine_id,
            item_entity: item.item_entity,
            credits_spent: price,
            dead_ledger_lost,
        });
    }
}
