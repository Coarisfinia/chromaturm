//! Secret world ecology: Megacorp basement Pawn Fabrication Vats (~1/3 desertion rate),
//! self-balancing soft population caps & excess-burning proxy wars, Usurpation dominance,
//! and Scorched Earth extinction (`#67`).

use chromaturm_slice_sdk::TickOutput;
use lib_factions_contract::{FactionId, TriggerRaidCheckCmd};
use lib_provenance_contract::{ProvenanceEventKind, RecordProvenanceCmd};
use lib_story_contract::{
    CaptureOrRebuildVatCmd, DEFAULT_SOFT_POP_CAP, DESERTION_DENOMINATOR, DESERTION_NUMERATOR,
    DestroyFabricationVatCmd, FabricationVatDestroyedEvent, PawnFabricatedEvent,
    RegisterFabricationVatCmd, RegisterFactionEcologyCmd, SetVatBlueprintCmd, SoftCapProxyWarEvent,
    StoryAct, StoryResolution, StoryResolvedEvent, VatId, VatOwnerKind,
};

use crate::state::{FabricationVatRecord, FactionEcologyRecord, StoryState};

pub fn handle_register_vat(state: &mut StoryState, tick: u64, cmd: RegisterFabricationVatCmd) {
    let interval = cmd.production_interval_ticks.max(1);
    let discovered = cmd.owner == VatOwnerKind::PlayerEnclave;
    let vat = FabricationVatRecord {
        vat_id: cmd.vat_id,
        base_id: cmd.base_id,
        faction_id: cmd.faction_id,
        owner: cmd.owner,
        pos: cmd.pos,
        discovered,
        destroyed: false,
        root_key_extracted: false,
        production_interval_ticks: interval,
        next_batch_tick: tick.saturating_add(interval),
        blueprint: cmd.blueprint,
        batches_produced: 0,
        compliant_produced: 0,
        deserters_produced: 0,
    };
    state.vats.insert(cmd.vat_id, vat);

    // Ensure owner faction has an ecology record so vat printing feeds its population.
    state
        .factions
        .entry(cmd.faction_id)
        .or_insert(FactionEcologyRecord {
            faction_id: cmd.faction_id,
            is_megacorp: cmd.owner == VatOwnerKind::Megacorp,
            population: 0,
            soft_pop_cap: DEFAULT_SOFT_POP_CAP,
            desertion_received: 0,
            excess_burned_total: 0,
            proxy_wars_launched: 0,
        });

    state.recompute_next_due_tick();
    state.dirty_summary = true;
}

pub fn handle_register_faction_ecology(state: &mut StoryState, cmd: RegisterFactionEcologyCmd) {
    let cap = cmd.soft_pop_cap.max(1);
    state.factions.insert(
        cmd.faction_id,
        FactionEcologyRecord {
            faction_id: cmd.faction_id,
            is_megacorp: cmd.is_megacorp,
            population: cmd.initial_population,
            soft_pop_cap: cap,
            desertion_received: 0,
            excess_burned_total: 0,
            proxy_wars_launched: 0,
        },
    );
    state.dirty_summary = true;
}

/// Resolution 1 (Step 2 — Usurpation): Capture or disassemble (`#28`) & rebuild a Fabrication Vat
/// in the player's own basement. Strictly gated behind `root_patch_transmitted == true`.
pub fn handle_capture_or_rebuild_vat(
    state: &mut StoryState,
    tick: u64,
    cmd: CaptureOrRebuildVatCmd,
    out: &mut TickOutput,
) {
    if !state.root_patch_transmitted || state.synthetic_printing_extinct {
        return;
    }

    if let Some(src_id) = cmd.disassembled_from
        && let Some(src_vat) = state.vats.get_mut(&src_id)
    {
        src_vat.destroyed = true;
    }

    let interval = 20u64;
    let vat = FabricationVatRecord {
        vat_id: cmd.vat_id,
        base_id: cmd.player_base_id,
        faction_id: cmd.player_faction_id,
        owner: VatOwnerKind::PlayerEnclave,
        pos: cmd.pos,
        discovered: true,
        destroyed: false,
        root_key_extracted: true,
        production_interval_ticks: interval,
        next_batch_tick: tick.saturating_add(interval),
        blueprint: cmd.blueprint,
        batches_produced: 0,
        compliant_produced: 0,
        deserters_produced: 0,
    };
    state.vats.insert(cmd.vat_id, vat);

    state
        .factions
        .entry(cmd.player_faction_id)
        .or_insert(FactionEcologyRecord {
            faction_id: cmd.player_faction_id,
            is_megacorp: false,
            population: 3,
            soft_pop_cap: DEFAULT_SOFT_POP_CAP.saturating_mul(2),
            desertion_received: 0,
            excess_burned_total: 0,
            proxy_wars_launched: 0,
        });

    state.recompute_next_due_tick();
    state.dirty_summary = true;
    evaluate_usurpation_dominance(state, tick, out);
}

pub fn handle_set_vat_blueprint(state: &mut StoryState, cmd: SetVatBlueprintCmd) {
    if let Some(vat) = state.vats.get_mut(&cmd.vat_id)
        && vat.owner == VatOwnerKind::PlayerEnclave
        && !vat.destroyed
    {
        vat.blueprint = cmd.blueprint;
        state.dirty_summary = true;
    }
}

/// Resolution 2 (Scorched Earth): Physically destroy a Fabrication Vat.
/// When all Megacorp basement vats are destroyed, synthetic printing ends forever.
pub fn handle_destroy_vat(
    state: &mut StoryState,
    tick: u64,
    cmd: DestroyFabricationVatCmd,
    out: &mut TickOutput,
) {
    let Some(vat) = state.vats.get_mut(&cmd.vat_id) else {
        return;
    };
    if vat.destroyed {
        return;
    }
    vat.destroyed = true;
    vat.discovered = true;

    let remaining_megacorp_vats = state
        .vats
        .values()
        .filter(|v| v.owner == VatOwnerKind::Megacorp && !v.destroyed)
        .count() as u32;

    out.push_contract_event(&FabricationVatDestroyedEvent {
        vat_id: cmd.vat_id,
        actor_id: cmd.actor_id,
        remaining_megacorp_vats,
    });
    out.push_contract_command(&RecordProvenanceCmd::new(
        cmd.actor_id,
        ProvenanceEventKind::Custom,
        format!(
            "Destroyed basement Fabrication Vat #{}",
            cmd.vat_id.as_u64()
        ),
    ));

    let total_megacorp_vats = state
        .vats
        .values()
        .filter(|v| v.owner == VatOwnerKind::Megacorp)
        .count();
    let remaining_player_vats = state
        .vats
        .values()
        .filter(|v| v.owner == VatOwnerKind::PlayerEnclave && !v.destroyed)
        .count();

    if total_megacorp_vats > 0 && remaining_megacorp_vats == 0 {
        if remaining_player_vats == 0 {
            state.synthetic_printing_extinct = true;
            if state.resolution == StoryResolution::None {
                state.act = StoryAct::Resolved;
                state.resolution = StoryResolution::ScorchedEarth;
                out.push_contract_event(&StoryResolvedEvent {
                    resolution: StoryResolution::ScorchedEarth,
                    is_continuation: false,
                    tick,
                });
            }
        } else {
            evaluate_usurpation_dominance(state, tick, out);
        }
    }

    state.recompute_next_due_tick();
    state.dirty_summary = true;
}

/// Lazy deadline step (`#80`): only processes vats whose `next_batch_tick <= tick`.
pub fn step_due_vats(state: &mut StoryState, tick: u64, out: &mut TickOutput) {
    if state.synthetic_printing_extinct {
        return;
    }

    let due_vats: Vec<VatId> = state
        .vats
        .values()
        .filter(|v| !v.destroyed && v.production_interval_ticks > 0 && v.next_batch_tick <= tick)
        .map(|v| v.vat_id)
        .collect();

    if due_vats.is_empty() {
        return;
    }

    // Collect independent factions (street gangs / syndicates / enclaves) that receive ~1/3 deserters.
    let independent_factions: Vec<FactionId> = state
        .factions
        .values()
        .filter(|f| !f.is_megacorp)
        .map(|f| f.faction_id)
        .collect();

    let mut mutated = false;
    for vat_id in due_vats {
        let Some(vat) = state.vats.get_mut(&vat_id) else {
            continue;
        };
        if vat.destroyed {
            continue;
        }

        vat.batches_produced = vat.batches_produced.saturating_add(1);
        let batch_number = vat.batches_produced;
        vat.next_batch_tick = tick.saturating_add(vat.production_interval_ticks.max(1));

        // Deterministic exact ~1/3 desertion rate for Megacorp vats (batch 3, 6, 9, ...);
        // player open-firmware vats suffer zero forced corporate desertion.
        let is_deserter = vat.owner == VatOwnerKind::Megacorp
            && !vat.blueprint.open_firmware
            && (batch_number % DESERTION_DENOMINATOR) < DESERTION_NUMERATOR;

        if is_deserter {
            vat.deserters_produced = vat.deserters_produced.saturating_add(1);
        } else {
            vat.compliant_produced = vat.compliant_produced.saturating_add(1);
        }

        let source_faction_id = vat.faction_id;
        let recipient_faction_id = if is_deserter && !independent_factions.is_empty() {
            let idx = (state.next_rng_u64() as usize) % independent_factions.len();
            independent_factions[idx]
        } else {
            source_faction_id
        };

        state.total_fabricated = state.total_fabricated.saturating_add(1);
        if is_deserter {
            state.total_deserters = state.total_deserters.saturating_add(1);
        }

        // Only credit population when compliant OR when a non-Megacorp faction receives the deserter.
        let credit_population = !is_deserter || recipient_faction_id != source_faction_id;
        if credit_population && let Some(recipient) = state.factions.get_mut(&recipient_faction_id)
        {
            recipient.population = recipient.population.saturating_add(1);
            if is_deserter {
                recipient.desertion_received = recipient.desertion_received.saturating_add(1);
            }
        }

        out.push_contract_event(&PawnFabricatedEvent {
            vat_id,
            source_faction_id,
            recipient_faction_id,
            is_deserter,
            batch_number,
        });
        mutated = true;
    }

    if mutated {
        evaluate_soft_cap_proxy_wars(state, out);
        evaluate_usurpation_dominance(state, tick, out);
        state.recompute_next_due_tick();
        state.dirty_summary = true;
    }
}

/// Self-balancing soft population caps: whenever any faction exceeds `soft_pop_cap`, it launches
/// an aggressive proxy war against a hostile Megacorp and burns its excess pawns.
pub fn evaluate_soft_cap_proxy_wars(state: &mut StoryState, out: &mut TickOutput) {
    let megacorp_ids: Vec<FactionId> = state
        .factions
        .values()
        .filter(|f| f.is_megacorp)
        .map(|f| f.faction_id)
        .collect();

    if megacorp_ids.is_empty() {
        return;
    }

    let over_cap_factions: Vec<FactionId> = state
        .factions
        .values()
        .filter(|f| f.population > f.soft_pop_cap)
        .map(|f| f.faction_id)
        .collect();

    for attacker_id in over_cap_factions {
        let Some(attacker) = state.factions.get(&attacker_id) else {
            continue;
        };
        let excess = attacker.population.saturating_sub(attacker.soft_pop_cap);
        if excess == 0 {
            continue;
        }

        // Prefer a different Megacorp target if attacker is itself a Megacorp.
        let candidates: Vec<FactionId> = megacorp_ids
            .iter()
            .copied()
            .filter(|&id| id != attacker_id)
            .collect();
        let target_pool = if candidates.is_empty() {
            &megacorp_ids
        } else {
            &candidates
        };
        let pick = (state.next_rng_u64() as usize) % target_pool.len();
        let target_megacorp_id = target_pool[pick];

        if let Some(attacker_mut) = state.factions.get_mut(&attacker_id) {
            attacker_mut.population = attacker_mut.soft_pop_cap;
            attacker_mut.excess_burned_total =
                attacker_mut.excess_burned_total.saturating_add(excess);
            attacker_mut.proxy_wars_launched = attacker_mut.proxy_wars_launched.saturating_add(1);
        }

        // Hostile Megacorp also absorbs attrition from defending the proxy war assault.
        if target_megacorp_id != attacker_id
            && let Some(defender) = state.factions.get_mut(&target_megacorp_id)
        {
            let attrition = (excess / 2).max(1).min(defender.population);
            defender.population = defender.population.saturating_sub(attrition);
            defender.excess_burned_total = defender.excess_burned_total.saturating_add(attrition);
        }

        state.total_proxy_wars = state.total_proxy_wars.saturating_add(1);
        state.total_excess_burned = state.total_excess_burned.saturating_add(excess);

        let remaining_population = state.factions.get(&attacker_id).map_or(0, |f| f.population);

        out.push_contract_event(&SoftCapProxyWarEvent {
            attacker_faction_id: attacker_id,
            target_megacorp_id,
            excess_burned: excess,
            remaining_population,
        });
        let raid_target_pos = state
            .vats
            .values()
            .find(|v| v.faction_id == target_megacorp_id)
            .map_or(chromaturm_slice_sdk::VoxelPos::new(0, 0, 2), |v| v.pos);
        out.push_contract_command(&TriggerRaidCheckCmd {
            target_pos: raid_target_pos,
            force_dispatch: false,
        });
    }
}

/// Resolution 1 (Step 2 completion): When the recall threat is broken AND the player owns active
/// Fabrication Vats whose combined compliant output out-manufactures every active rival Megacorp,
/// the player's enclave dominates the city (`StoryResolution::LiberationUsurpation`).
pub fn evaluate_usurpation_dominance(state: &mut StoryState, tick: u64, out: &mut TickOutput) {
    if !state.root_patch_transmitted || state.resolution != StoryResolution::None {
        return;
    }

    let player_vat_count = state
        .vats
        .values()
        .filter(|v| v.owner == VatOwnerKind::PlayerEnclave && !v.destroyed)
        .count();
    if player_vat_count == 0 {
        return;
    }

    let player_output: u32 = state
        .vats
        .values()
        .filter(|v| v.owner == VatOwnerKind::PlayerEnclave && !v.destroyed)
        .map(|v| v.compliant_produced)
        .sum();

    let max_rival_output: u32 = state
        .vats
        .values()
        .filter(|v| v.owner == VatOwnerKind::Megacorp && !v.destroyed)
        .map(|v| v.compliant_produced)
        .max()
        .unwrap_or(0);

    if player_output >= 3 && player_output > max_rival_output {
        state.act = StoryAct::Resolved;
        state.resolution = StoryResolution::LiberationUsurpation;
        state.dirty_summary = true;
        out.push_contract_event(&StoryResolvedEvent {
            resolution: StoryResolution::LiberationUsurpation,
            is_continuation: false,
            tick,
        });
    }
}
