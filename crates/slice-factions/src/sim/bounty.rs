//! Public Bounty Network handlers: Public Bounty Board, Starter Thug Call-In,
//! Mid-Transit Captures & Ambush Rescues, Bounty Vending Machine Kiosks (`#35` + `#25`),
//! Megacorp Holding Cells + `"Rescue <Pawn>"` quests (`#71`), and Faceplate Camera ID (`#68`).

use chromaturm_slice_sdk::{EntityId, RawTypedStore, TickOutput, TypedStore, WorldQuery};
use lib_factions_contract::{
    AmbushRescueInTransitCmd, BountyCondition, BountyId, BountyKioskSnapshot, BountyPostedEvent,
    BountyRecord, BountyStatus, BountyTargetCapturedEvent, BountyTransitAmbushRescuedEvent,
    BountyTurnInRejectReason, BountyTurnInRejectedEvent, BountyTurnedInEvent,
    CameraIdEvaluatedEvent, CancelBountyCmd, CaptureBountyTargetCmd, CompleteRescueQuestCmd,
    DEFAULT_STARTER_CALLIN_BOUNTY_CREDITS, EvaluateCameraIdCmd, FactionId, HoldingCellSnapshot,
    PostBountyCmd, RegisterBountyKioskCmd, ReportStarterThugCallInCmd, RescueQuestCompletedEvent,
    RescueQuestGeneratedEvent, RescueQuestSnapshot, RescueQuestStatus, SubmitBountyAtKioskCmd,
    camera_identification_ticks,
};
use lib_provenance_contract::{ProvenanceEventKind, RecordProvenanceCmd, entity_provenance_key};

use crate::state::FactionsState;

/// Resolves a pawn's faceplate ID from explicit input, `#31` provenance display name, or EntityId.
pub(super) fn resolve_faceplate_id(
    target_pawn: EntityId,
    explicit: Option<String>,
    store: &dyn RawTypedStore,
) -> String {
    if let Some(fp) = explicit
        && !fp.is_empty()
    {
        return fp;
    }
    if let Ok(Some(prov)) = store.get(entity_provenance_key(target_pawn))
        && !prov.display_name.is_empty()
    {
        return format!("fp:{}:{}", prov.display_name, target_pawn.to_u64());
    }
    format!("fp:pawn-{}", target_pawn.to_u64())
}

fn resolve_pawn_display_name(target_pawn: EntityId, store: &dyn RawTypedStore) -> String {
    if let Ok(Some(prov)) = store.get(entity_provenance_key(target_pawn))
        && !prov.display_name.is_empty()
    {
        return prov.display_name;
    }
    format!("Pawn #{}", target_pawn.to_u64())
}

pub(super) struct NewBountySpec {
    pub issuer_faction: FactionId,
    pub target_pawn: EntityId,
    pub target_faceplate_id: String,
    pub amount_credits: u32,
    pub condition: BountyCondition,
    pub reason: String,
}

pub(super) fn post_bounty_internal(
    state: &mut FactionsState,
    tick: u64,
    spec: NewBountySpec,
    out: &mut TickOutput,
) -> BountyId {
    let id = state.allocate_bounty_id();
    let credits = spec.amount_credits.max(1);
    let record = BountyRecord {
        id,
        issuer_faction: spec.issuer_faction,
        target_pawn: spec.target_pawn,
        target_faceplate_id: spec.target_faceplate_id.clone(),
        amount_credits: credits,
        condition: spec.condition,
        reason: spec.reason.clone(),
        status: BountyStatus::Active,
        posted_tick: tick,
    };
    state.bounties.insert(id, record);

    out.push_contract_event(&BountyPostedEvent {
        bounty_id: id,
        issuer_faction: spec.issuer_faction,
        target_pawn: spec.target_pawn,
        target_faceplate_id: spec.target_faceplate_id,
        amount_credits: credits,
        condition: spec.condition,
        reason: spec.reason.clone(),
    });

    let issuer_name = state
        .factions
        .get(&spec.issuer_faction)
        .map_or("Unknown Faction", |f| f.name.as_str());
    out.push_contract_command(&RecordProvenanceCmd::new(
        spec.target_pawn,
        ProvenanceEventKind::Custom,
        format!(
            "{} posted {} cr {} bounty: {}",
            issuer_name,
            credits,
            spec.condition.label(),
            spec.reason
        ),
    ));
    id
}

pub(super) fn handle_post_bounty(
    state: &mut FactionsState,
    tick: u64,
    cmd: PostBountyCmd,
    store: &dyn RawTypedStore,
    out: &mut TickOutput,
) {
    if !state.factions.contains_key(&cmd.issuer_faction) {
        return;
    }
    let target_faceplate_id = resolve_faceplate_id(cmd.target_pawn, cmd.target_faceplate_id, store);
    post_bounty_internal(
        state,
        tick,
        NewBountySpec {
            issuer_faction: cmd.issuer_faction,
            target_pawn: cmd.target_pawn,
            target_faceplate_id,
            amount_credits: cmd.amount_credits,
            condition: cmd.condition,
            reason: cmd.reason,
        },
        out,
    );
}

pub(super) fn handle_cancel_bounty(state: &mut FactionsState, cmd: CancelBountyCmd) {
    if let Some(bounty) = state.bounties.get_mut(&cmd.bounty_id)
        && bounty.status.is_open()
    {
        bounty.status = BountyStatus::Cancelled;
    }
}

pub(super) fn handle_starter_thug_callin(
    state: &mut FactionsState,
    tick: u64,
    cmd: ReportStarterThugCallInCmd,
    store: &dyn RawTypedStore,
    out: &mut TickOutput,
) {
    if !state.factions.contains_key(&cmd.faction_id) {
        return;
    }
    let target_faceplate_id = resolve_faceplate_id(cmd.target_pawn, None, store);
    post_bounty_internal(
        state,
        tick,
        NewBountySpec {
            issuer_faction: cmd.faction_id,
            target_pawn: cmd.target_pawn,
            target_faceplate_id,
            amount_credits: DEFAULT_STARTER_CALLIN_BOUNTY_CREDITS,
            condition: BountyCondition::Alive,
            reason: cmd.reason,
        },
        out,
    );
    out.push_contract_command(&RecordProvenanceCmd::new(
        cmd.caller_thug_id,
        ProvenanceEventKind::Custom,
        "Completed breakout call-in to post local Alive bounty",
    ));
}

pub(super) fn handle_register_kiosk(state: &mut FactionsState, cmd: RegisterBountyKioskCmd) {
    let existing = state.kiosks.get(&cmd.kiosk_id);
    let total_turn_ins = existing.map_or(0, |k| k.total_turn_ins);
    let total_credits_dispensed = existing.map_or(0, |k| k.total_credits_dispensed);
    state.kiosks.insert(
        cmd.kiosk_id,
        BountyKioskSnapshot {
            kiosk_id: cmd.kiosk_id,
            label: cmd.label,
            pos: cmd.pos,
            linked_tube_network: cmd.linked_tube_network,
            linked_megacorp: cmd.linked_megacorp,
            total_turn_ins,
            total_credits_dispensed,
        },
    );
}

pub(super) fn handle_capture_target(
    state: &mut FactionsState,
    cmd: CaptureBountyTargetCmd,
    out: &mut TickOutput,
) {
    let Some(bounty) = state.bounties.get_mut(&cmd.bounty_id) else {
        return;
    };
    if bounty.status != BountyStatus::Active || bounty.target_pawn != cmd.target_pawn {
        return;
    }
    bounty.status = BountyStatus::InTransit {
        hunter_id: cmd.hunter_id,
        destination_kiosk: cmd.destination_kiosk,
    };
    out.push_contract_event(&BountyTargetCapturedEvent {
        bounty_id: cmd.bounty_id,
        hunter_id: cmd.hunter_id,
        target_pawn: cmd.target_pawn,
        destination_kiosk: cmd.destination_kiosk,
    });
}

pub(super) fn handle_ambush_rescue_in_transit(
    state: &mut FactionsState,
    cmd: AmbushRescueInTransitCmd,
    out: &mut TickOutput,
) {
    let Some(bounty) = state.bounties.get_mut(&cmd.bounty_id) else {
        return;
    };
    if !matches!(bounty.status, BountyStatus::InTransit { .. })
        || bounty.target_pawn != cmd.target_pawn
    {
        return;
    }
    bounty.status = BountyStatus::Active;
    out.push_contract_event(&BountyTransitAmbushRescuedEvent {
        bounty_id: cmd.bounty_id,
        rescuer_id: cmd.rescuer_id,
        target_pawn: cmd.target_pawn,
    });
    out.push_contract_command(&RecordProvenanceCmd::new(
        cmd.target_pawn,
        ProvenanceEventKind::Custom,
        "Rescued in mid-transit street ambush before bounty kiosk drop-off",
    ));
}

pub(super) fn handle_submit_bounty_at_kiosk(
    state: &mut FactionsState,
    tick: u64,
    cmd: SubmitBountyAtKioskCmd,
    store: &dyn RawTypedStore,
    out: &mut TickOutput,
) {
    let reject = |out: &mut TickOutput, reason: BountyTurnInRejectReason| {
        out.push_contract_event(&BountyTurnInRejectedEvent {
            bounty_id: cmd.bounty_id,
            kiosk_id: cmd.kiosk_id,
            reason,
        });
    };

    if !state.kiosks.contains_key(&cmd.kiosk_id) {
        reject(out, BountyTurnInRejectReason::KioskNotFound);
        return;
    }
    let Some(bounty) = state.bounties.get(&cmd.bounty_id).cloned() else {
        reject(out, BountyTurnInRejectReason::BountyNotFound);
        return;
    };
    if !bounty.status.is_open() {
        reject(out, BountyTurnInRejectReason::BountyNotOpen);
        return;
    }
    if bounty.target_pawn != cmd.target_pawn {
        reject(out, BountyTurnInRejectReason::TargetMismatch);
        return;
    }
    if !bounty.condition.accepts_delivery(cmd.delivered_alive) {
        reject(out, BountyTurnInRejectReason::ConditionMismatch);
        return;
    }
    if cmd.delivered_alive && state.holding_cells.contains_key(&cmd.target_pawn) {
        reject(out, BountyTurnInRejectReason::BountyNotOpen);
        return;
    }
    let has_proof = if cmd.delivered_alive {
        match cmd.scanned_faceplate_id.as_deref() {
            Some(fp) if !fp.is_empty() => {
                if !bounty.target_faceplate_id.is_empty() && fp != bounty.target_faceplate_id {
                    reject(out, BountyTurnInRejectReason::TargetMismatch);
                    return;
                }
                true
            }
            _ => false,
        }
    } else {
        if let Some(fp) = cmd.scanned_faceplate_id.as_deref()
            && !fp.is_empty()
            && !bounty.target_faceplate_id.is_empty()
            && fp != bounty.target_faceplate_id
        {
            reject(out, BountyTurnInRejectReason::TargetMismatch);
            return;
        }
        cmd.proof_of_kill_entity.is_some()
            || cmd
                .scanned_faceplate_id
                .as_deref()
                .is_some_and(|fp| !fp.is_empty())
    };
    if !has_proof {
        reject(out, BountyTurnInRejectReason::MissingProofOrFaceplate);
        return;
    }

    if let Some(b) = state.bounties.get_mut(&cmd.bounty_id) {
        b.status = BountyStatus::TurnedIn {
            claimant_id: cmd.claimant_id,
            kiosk_id: cmd.kiosk_id,
        };
    }
    if let Some(kiosk) = state.kiosks.get_mut(&cmd.kiosk_id) {
        kiosk.total_turn_ins = kiosk.total_turn_ins.saturating_add(1);
        kiosk.total_credits_dispensed = kiosk
            .total_credits_dispensed
            .saturating_add(u64::from(bounty.amount_credits));
    }

    // Alive turn-in: pawn is NEVER deleted — transferred to winning faction's holding cell
    // and automatically generates a localized `"Rescue <Pawn>"` quest pointing to the building.
    let holding_cell_base_id = if cmd.delivered_alive {
        let issuer = state.factions.get(&bounty.issuer_faction);
        let corp_name = issuer.map_or_else(|| "Megacorp".to_string(), |f| f.name.clone());
        let base_id = issuer.and_then(|f| f.base_id);
        let building_bounds = base_id.and_then(|bid| state.bases.get(&bid).map(|b| b.bounds));
        let pawn_display_name = resolve_pawn_display_name(cmd.target_pawn, store);
        let quest_id = state.allocate_rescue_quest_id();

        state.holding_cells.insert(
            cmd.target_pawn,
            HoldingCellSnapshot {
                pawn_id: cmd.target_pawn,
                holding_faction: bounty.issuer_faction,
                holding_base_id: base_id,
                transferred_tick: tick,
                rescue_quest_id: quest_id,
            },
        );
        state.rescue_quests.insert(
            quest_id,
            RescueQuestSnapshot {
                quest_id,
                target_pawn: cmd.target_pawn,
                pawn_display_name: pawn_display_name.clone(),
                megacorp_faction_id: bounty.issuer_faction,
                megacorp_name: corp_name.clone(),
                megacorp_base_id: base_id,
                building_bounds,
                exact_room_revealed: false,
                status: RescueQuestStatus::Active,
            },
        );

        out.push_contract_event(&RescueQuestGeneratedEvent {
            quest_id,
            target_pawn: cmd.target_pawn,
            pawn_display_name: pawn_display_name.clone(),
            megacorp_faction_id: bounty.issuer_faction,
            megacorp_base_id: base_id,
            exact_room_revealed: false,
        });
        out.push_contract_command(&RecordProvenanceCmd::new(
            cmd.target_pawn,
            ProvenanceEventKind::Custom,
            format!(
                "Pulled down bounty chute and transferred alive to {} holding cell",
                corp_name
            ),
        ));
        base_id
    } else {
        None
    };

    out.push_contract_event(&BountyTurnedInEvent {
        bounty_id: cmd.bounty_id,
        kiosk_id: cmd.kiosk_id,
        claimant_id: cmd.claimant_id,
        target_pawn: cmd.target_pawn,
        issuer_faction: bounty.issuer_faction,
        payout_credits: bounty.amount_credits,
        delivered_alive: cmd.delivered_alive,
        holding_cell_base_id,
    });
}

pub(super) fn handle_complete_rescue_quest(
    state: &mut FactionsState,
    cmd: CompleteRescueQuestCmd,
    out: &mut TickOutput,
) {
    let Some(quest) = state.rescue_quests.get_mut(&cmd.quest_id) else {
        return;
    };
    if quest.status != RescueQuestStatus::Active {
        return;
    }
    quest.status = RescueQuestStatus::Completed;
    let target_pawn = quest.target_pawn;
    state.holding_cells.remove(&target_pawn);

    out.push_contract_event(&RescueQuestCompletedEvent {
        quest_id: cmd.quest_id,
        target_pawn,
        rescuer_id: cmd.rescuer_id,
    });
    out.push_contract_command(&RecordProvenanceCmd::new(
        target_pawn,
        ProvenanceEventKind::Custom,
        "Broken out of Megacorp tower holding cell",
    ));
}

pub(super) fn handle_evaluate_camera_id(
    cmd: EvaluateCameraIdCmd,
    query: &dyn WorldQuery,
    out: &mut TickOutput,
) {
    let has_clean_faceplate = query.entity_has_tag(cmd.target_pawn, "clean_faceplate")
        || query.entity_has_tag(cmd.target_pawn, "forged_faceplate");
    let identification_ticks = camera_identification_ticks(has_clean_faceplate);
    out.push_contract_event(&CameraIdEvaluatedEvent {
        camera_faction: cmd.camera_faction,
        target_pawn: cmd.target_pawn,
        has_clean_faceplate,
        identification_ticks,
    });
}
