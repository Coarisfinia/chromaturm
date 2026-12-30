//! Hacking, dynamic field disassembly, and Living Megacorp retaliation handlers.

use chromaturm_slice_sdk::{
    CoreCommand, EntityId, ModifyNeedCmd, NeedKind, RawTypedStore, SparkEffectEvent, TickOutput,
    TypedStore, Vec3, VoxelPos,
};
use lib_inventory_contract::{DropEntityCmd, EntityLocation};
use lib_provenance_contract::{ProvenanceEventKind, RecordProvenanceCmd};
use lib_stat_contract::entity_stat_snapshot_key;
use lib_vending_contract::types::HackOutcome;
use lib_vending_contract::{
    DEFAULT_VENDING_CHASSIS_KG, DesignateVendingDisassembleCmd, DesignateVendingHackCmd, LockState,
    MegacorpRetaliationEvent, RetaliationKind, TICKS_PER_LOCKOUT_DAY, VendingActionRejectReason,
    VendingDisassemblyCompletedEvent, VendingHackCompletedEvent, VendingMachineKind,
    compute_vending_disassembly_chances_from_stats, compute_vending_hack_chances_from_stats,
    roll_hack_outcome,
};

use super::handlers::emit_reject;
use crate::state::VendingSlice;

struct RetaliationRequest<'a> {
    tick: u64,
    machine_id: EntityId,
    corp_name: &'a str,
    offender: EntityId,
    kind_roll: u64,
    severity: u8,
}

impl VendingSlice {
    pub(super) fn handle_hack(
        &mut self,
        tick: u64,
        cmd: DesignateVendingHackCmd,
        store: &dyn RawTypedStore,
        out: &mut TickOutput,
    ) {
        let Some(machine) = self.machines.get(&cmd.machine_id) else {
            emit_reject(
                out,
                cmd.hacker,
                cmd.machine_id,
                VendingActionRejectReason::MachineNotFound,
            );
            return;
        };
        if machine.disassembled {
            emit_reject(
                out,
                cmd.hacker,
                cmd.machine_id,
                VendingActionRejectReason::AlreadyDisassembled,
            );
            return;
        }
        if machine.despawned {
            emit_reject(
                out,
                cmd.hacker,
                cmd.machine_id,
                VendingActionRejectReason::MachineDespawned,
            );
            return;
        }
        match machine.lock_state {
            LockState::Permanent => {
                emit_reject(
                    out,
                    cmd.hacker,
                    cmd.machine_id,
                    VendingActionRejectReason::AlreadyPermanentlyLocked,
                );
                return;
            }
            LockState::Timed { unlock_tick } if tick < unlock_tick => {
                emit_reject(
                    out,
                    cmd.hacker,
                    cmd.machine_id,
                    VendingActionRejectReason::TimedLockedOut,
                );
                return;
            }
            _ => {}
        }

        let paid_count = machine.paid_item_count();
        if paid_count == 0 {
            emit_reject(
                out,
                cmd.hacker,
                cmd.machine_id,
                VendingActionRejectReason::NoPaidItems,
            );
            return;
        }

        let kind = machine.kind;
        let corp_name = machine.corp_name.clone();
        let spark_pos = location_to_vec3(machine.location);

        let hacker_stats = store
            .get(entity_stat_snapshot_key(cmd.hacker))
            .ok()
            .flatten();
        let preview =
            compute_vending_hack_chances_from_stats(hacker_stats.as_ref(), kind, paid_count);
        let outcome = roll_hack_outcome(&preview, self.next_roll_percent());

        let mut paid_indices: Vec<usize> = self.machines[&cmd.machine_id]
            .stock
            .iter()
            .enumerate()
            .filter(|(_, item)| item.price_credits > 0)
            .map(|(i, _)| i)
            .collect();
        if outcome == HackOutcome::PartialSuccess && paid_indices.len() > 1 {
            for i in (1..paid_indices.len()).rev() {
                let j = (self.next_u64() as usize) % (i + 1);
                paid_indices.swap(i, j);
            }
        }

        let retal_roll = self.next_roll_percent();
        let retal_kind_roll = self.next_u64();

        let mut newly_free_items = Vec::new();
        let new_lock_state;
        let restocking_disabled;
        {
            let machine = self.machines.get_mut(&cmd.machine_id).expect("checked");
            machine.hack_attempts = machine.hack_attempts.saturating_add(1);
            if kind == VendingMachineKind::LivingMegacorp {
                machine.restocking_disabled = true;
            }
            restocking_disabled = machine.restocking_disabled;

            match outcome {
                HackOutcome::CriticalFail => {
                    machine.lock_state = LockState::Permanent;
                    out.push_command(CoreCommand::EmitSpark(SparkEffectEvent {
                        position: spark_pos,
                        intensity: 1.0,
                    }));
                }
                HackOutcome::Fail => {
                    machine.lock_state = LockState::Timed {
                        unlock_tick: tick.saturating_add(TICKS_PER_LOCKOUT_DAY),
                    };
                    out.push_command(CoreCommand::EmitSpark(SparkEffectEvent {
                        position: spark_pos,
                        intensity: 0.5,
                    }));
                }
                HackOutcome::PartialSuccess => {
                    let count = (preview.partial_free_count as usize).min(paid_indices.len());
                    for &idx in paid_indices.iter().take(count) {
                        machine.stock[idx].price_credits = 0;
                        newly_free_items.push(machine.stock[idx].item_entity);
                    }
                }
                HackOutcome::FullSuccess => {
                    for item in &mut machine.stock {
                        if item.price_credits > 0 {
                            item.price_credits = 0;
                            newly_free_items.push(item.item_entity);
                        }
                    }
                }
            }
            new_lock_state = machine.lock_state;
        }

        self.total_hacks_attempted = self.total_hacks_attempted.saturating_add(1);
        self.dirty_machines.insert(cmd.machine_id);

        let prov_detail = match outcome {
            HackOutcome::CriticalFail => "Hack critically failed (permanently locked)",
            HackOutcome::Fail => "Hack failed (1-day lockout triggered)",
            HackOutcome::PartialSuccess => "Hack partially succeeded (select stock set to 0 cr)",
            HackOutcome::FullSuccess => "Hack succeeded completely (all stock set to 0 cr)",
        };
        out.push_contract_command(
            &RecordProvenanceCmd::new(cmd.machine_id, ProvenanceEventKind::Custom, prov_detail)
                .with_actor(cmd.hacker)
                .with_tick(tick),
        );

        out.push_contract_event(&VendingHackCompletedEvent {
            hacker: cmd.hacker,
            machine_id: cmd.machine_id,
            outcome,
            newly_free_items,
            lock_state: new_lock_state,
            restocking_disabled,
            preview,
        });

        if kind == VendingMachineKind::LivingMegacorp && retal_roll < preview.retaliation_pct {
            self.trigger_retaliation(
                RetaliationRequest {
                    tick,
                    machine_id: cmd.machine_id,
                    corp_name: &corp_name,
                    offender: cmd.hacker,
                    kind_roll: retal_kind_roll,
                    severity: if outcome == HackOutcome::CriticalFail {
                        3
                    } else {
                        2
                    },
                },
                out,
            );
        }
    }

    pub(super) fn handle_disassemble(
        &mut self,
        tick: u64,
        cmd: DesignateVendingDisassembleCmd,
        store: &dyn RawTypedStore,
        out: &mut TickOutput,
    ) {
        let Some(machine) = self.machines.get(&cmd.machine_id) else {
            emit_reject(
                out,
                cmd.worker,
                cmd.machine_id,
                VendingActionRejectReason::MachineNotFound,
            );
            return;
        };
        if machine.disassembled {
            emit_reject(
                out,
                cmd.worker,
                cmd.machine_id,
                VendingActionRejectReason::AlreadyDisassembled,
            );
            return;
        }
        if machine.despawned {
            emit_reject(
                out,
                cmd.worker,
                cmd.machine_id,
                VendingActionRejectReason::MachineDespawned,
            );
            return;
        }

        let kind = machine.kind;
        let corp_name = machine.corp_name.clone();
        let drop_pos = location_to_voxel(machine.location);
        let spark_pos = location_to_vec3(machine.location);
        let stock = machine.stock.clone();

        let worker_stats = store
            .get(entity_stat_snapshot_key(cmd.worker))
            .ok()
            .flatten();
        let preview = compute_vending_disassembly_chances_from_stats(
            worker_stats.as_ref(),
            kind,
            DEFAULT_VENDING_CHASSIS_KG,
        );

        let blow_up = preview.blow_up_pct > 0 && self.next_roll_percent() < preview.blow_up_pct;

        let mut burned_item_count = 0u32;
        let mut free_items = Vec::new();
        for item in &stock {
            if preview.free_items_pct > 0 && self.next_roll_percent() < preview.free_items_pct {
                free_items.push(item.item_entity);
                out.push_contract_command(&DropEntityCmd {
                    actor: cmd.worker,
                    item: item.item_entity,
                    pos: drop_pos,
                });
                out.push_contract_command(
                    &RecordProvenanceCmd::new(
                        item.item_entity,
                        ProvenanceEventKind::Salvaged,
                        format!("Recovered free from disassembled {corp_name} vending machine"),
                    )
                    .with_actor(cmd.worker)
                    .with_tick(tick),
                );
            } else {
                burned_item_count = burned_item_count.saturating_add(1);
            }
        }

        let retal_roll = self.next_roll_percent();
        let retal_kind_roll = self.next_u64();

        let restocking_disabled;
        {
            let machine = self.machines.get_mut(&cmd.machine_id).expect("checked");
            machine.disassembled = true;
            machine.restocking_disabled = true;
            machine.stock.clear();
            restocking_disabled = machine.restocking_disabled;
        }
        self.total_disassembled = self.total_disassembled.saturating_add(1);
        self.dirty_machines.insert(cmd.machine_id);

        if blow_up {
            out.push_command(CoreCommand::EmitSpark(SparkEffectEvent {
                position: spark_pos,
                intensity: 1.5,
            }));
            out.push_contract_command(&ModifyNeedCmd {
                entity: cmd.worker,
                need: NeedKind::Mood,
                delta: -15.0,
            });
            out.push_contract_command(
                &RecordProvenanceCmd::new(
                    cmd.worker,
                    ProvenanceEventKind::Damaged,
                    format!("was blasted by an exploding {corp_name} vending capacitor"),
                )
                .with_actor(cmd.machine_id)
                .with_tick(tick),
            );
        }

        out.push_contract_command(
            &RecordProvenanceCmd::new(
                cmd.machine_id,
                ProvenanceEventKind::Salvaged,
                format!(
                    "Field-disassembled for {:.1}kg scrap ({} free, {} burned)",
                    preview.scrap_kg,
                    free_items.len(),
                    burned_item_count
                ),
            )
            .with_actor(cmd.worker)
            .with_tick(tick),
        );

        out.push_contract_event(&VendingDisassemblyCompletedEvent {
            worker: cmd.worker,
            machine_id: cmd.machine_id,
            blow_up,
            burned_item_count,
            free_items,
            scrap_kg: preview.scrap_kg,
            restocking_disabled,
            preview,
        });

        if kind == VendingMachineKind::LivingMegacorp && retal_roll < preview.retaliation_pct {
            self.trigger_retaliation(
                RetaliationRequest {
                    tick,
                    machine_id: cmd.machine_id,
                    corp_name: &corp_name,
                    offender: cmd.worker,
                    kind_roll: retal_kind_roll,
                    severity: 3,
                },
                out,
            );
        }

        out.push_command(CoreCommand::DespawnEntity(cmd.machine_id));
    }

    fn trigger_retaliation(&mut self, req: RetaliationRequest<'_>, out: &mut TickOutput) {
        if let Some(m) = self.machines.get_mut(&req.machine_id) {
            m.retaliation_triggered = true;
            self.dirty_machines.insert(req.machine_id);
        }
        self.total_retaliations = self.total_retaliations.saturating_add(1);

        let kind = if req.kind_roll.is_multiple_of(2) {
            RetaliationKind::SecurityDroneDispatch
        } else {
            RetaliationKind::SignalInterference
        };
        let label = match kind {
            RetaliationKind::SecurityDroneDispatch => "Security Drone Dispatch",
            RetaliationKind::SignalInterference => "Signal Interference",
        };

        out.push_contract_event(&MegacorpRetaliationEvent {
            machine_id: req.machine_id,
            corp_name: req.corp_name.to_string(),
            kind,
            severity: req.severity,
            offender: req.offender,
        });
        out.push_contract_command(
            &RecordProvenanceCmd::new(
                req.machine_id,
                ProvenanceEventKind::Custom,
                format!(
                    "{} triggered {label} retaliation (sev {})",
                    req.corp_name, req.severity
                ),
            )
            .with_actor(req.offender)
            .with_tick(req.tick),
        );
        out.push_contract_command(
            &RecordProvenanceCmd::new(
                req.offender,
                ProvenanceEventKind::Custom,
                format!("flagged by {} for {label} retaliation", req.corp_name),
            )
            .with_actor(req.machine_id)
            .with_tick(req.tick),
        );
    }
}

const fn location_to_voxel(loc: EntityLocation) -> VoxelPos {
    match loc {
        EntityLocation::Placed(pos) => pos,
        EntityLocation::CarriedBy(_)
        | EntityLocation::ContainedIn(_)
        | EntityLocation::EquippedOn { .. } => VoxelPos::new(0, 1, 0),
    }
}

const fn location_to_vec3(loc: EntityLocation) -> Vec3 {
    let p = location_to_voxel(loc);
    Vec3::new(p.x as f32, p.y as f32, p.z as f32)
}
