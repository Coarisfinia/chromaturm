//! Act 1 (Blank Serial), Act 2 (Basement Revelation), Act 3 (Zero-Day Firmware Recall),
//! and Resolution 1 Step 1 (Root Signing Keys + Rooftop Broadcast Spire + Open-Source Root Patch).

use chromaturm_slice_sdk::{EntityId, RawTypedStore, TickOutput, TypedStore, WorldQuery};
use lib_factions_contract::FactionBaseId;
use lib_firmware_contract::{EmitterSourceKind, FirmwareStrain, RegisterFirmwareEmitterCmd};
use lib_identity_contract::{TAG_FACEPLATE_BACKDOOR_FREE, entity_pawn_identity_key};
use lib_provenance_contract::{ProvenanceEventKind, RecordProvenanceCmd};
use lib_story_contract::{
    ArmRecallProtocolCmd, BasementVatDiscoveredEvent, ConstructBroadcastSpireCmd,
    DEFAULT_RECALL_COUNTDOWN_TICKS, ExtractRootSigningKeyCmd, FACEPLATE_BACKDOOR_FREE_TAG,
    OBEDIENCE_FIRMWARE_STUB_TAG, OPEN_FACEPLATE_TAG, REDACTED_ORIGIN_BATCH_TAG,
    RecallProtocolArmedEvent, RegisterStarterOriginCmd, RootFirmwarePatchTransmittedEvent,
    StoryAct, TransmitRootFirmwarePatchCmd, VAT_YIELD_TELEMETRY, VatOwnerKind,
    ZeroDayRecallFiredEvent,
};

use crate::state::{BroadcastSpireRecord, PawnOriginRecord, StoryState};

fn has_backdoor_free_faceplate(
    pawn_id: EntityId,
    query: &dyn WorldQuery,
    store: &dyn RawTypedStore,
) -> bool {
    query.entity_has_tag(pawn_id, OPEN_FACEPLATE_TAG)
        || query.entity_has_tag(pawn_id, FACEPLATE_BACKDOOR_FREE_TAG)
        || query.entity_has_tag(pawn_id, TAG_FACEPLATE_BACKDOOR_FREE)
        || store
            .get(entity_pawn_identity_key(pawn_id))
            .ok()
            .flatten()
            .is_some_and(|identity| identity.is_backdoor_free())
}

/// Act 1 — The Blank Serial: tags a starter breakout pawn with `ORIGIN // [REDACTED]` in `#31`
/// provenance and tracks its legacy Holo-Faceplate obedience stub (respecting `#68` open tags).
pub fn handle_register_starter_origin(
    state: &mut StoryState,
    cmd: RegisterStarterOriginCmd,
    query: &dyn WorldQuery,
    store: &dyn RawTypedStore,
    out: &mut TickOutput,
) {
    let has_open_tag = cmd.open_faceplate || has_backdoor_free_faceplate(cmd.pawn_id, query, store);
    let firmware_tag = if has_open_tag {
        OPEN_FACEPLATE_TAG.to_string()
    } else {
        OBEDIENCE_FIRMWARE_STUB_TAG.to_string()
    };

    state.pawn_origins.insert(
        cmd.pawn_id,
        PawnOriginRecord {
            pawn_id: cmd.pawn_id,
            display_name: cmd.display_name,
            origin_batch_tag: REDACTED_ORIGIN_BATCH_TAG.to_string(),
            faceplate_firmware_tag: firmware_tag,
            open_faceplate: has_open_tag,
            liberated: has_open_tag || state.root_patch_transmitted,
            recalled: false,
        },
    );

    out.push_contract_command(&RecordProvenanceCmd::new(
        cmd.pawn_id,
        ProvenanceEventKind::Manufactured,
        REDACTED_ORIGIN_BATCH_TAG,
    ));
    state.dirty_summary = true;
}

/// Act 2 — The Basement Revelation: organically uncovers Fabrication Vats in `base_id`
/// (triggered by `#72` `VaultUnsealedEvent` or `#66` intel/raid `DiscoverBasementVatCmd`).
pub fn reveal_basement_vats_for_base(
    state: &mut StoryState,
    tick: u64,
    base_id: FactionBaseId,
    actor_id: EntityId,
    out: &mut TickOutput,
) {
    let mut newly_discovered = Vec::new();
    for vat in state.vats.values_mut() {
        if vat.base_id == base_id && vat.owner == VatOwnerKind::Megacorp && !vat.discovered {
            vat.discovered = true;
            newly_discovered.push(vat.vat_id);
        }
    }
    if newly_discovered.is_empty() {
        return;
    }

    if state.act == StoryAct::Act1BlankSerial {
        state.act = StoryAct::Act2BasementRevelation;
    }

    for vat_id in newly_discovered {
        out.push_contract_event(&BasementVatDiscoveredEvent {
            base_id,
            vat_id,
            actor_id,
            compliant_pct: 67,
            desertion_pct: 33,
            telemetry_line: VAT_YIELD_TELEMETRY.to_string(),
        });
    }

    out.push_contract_command(&RecordProvenanceCmd::new(
        actor_id,
        ProvenanceEventKind::Custom,
        format!("Uncovered Megacorp Basement Fabrication Vats ({VAT_YIELD_TELEMETRY})"),
    ));

    // Organic Act 3 escalation: breaching a Megacorp basement prompts the board to arm Recall
    // unless the city-wide Root Firmware Patch has already severed Corp control.
    if !state.root_patch_transmitted && !state.recall.armed && !state.recall.fired {
        arm_recall_internal(state, tick, DEFAULT_RECALL_COUNTDOWN_TICKS, &[], out);
    }

    state.dirty_summary = true;
}

/// Act 3 — Explicitly arm the Zero-Day Firmware Recall broadcast through cameras/relays.
pub fn handle_arm_recall_protocol(
    state: &mut StoryState,
    tick: u64,
    cmd: ArmRecallProtocolCmd,
    out: &mut TickOutput,
) {
    if state.root_patch_transmitted || state.recall.fired {
        return;
    }
    arm_recall_internal(
        state,
        tick,
        cmd.countdown_ticks.max(1),
        &cmd.relay_entity_ids,
        out,
    );
}

fn arm_recall_internal(
    state: &mut StoryState,
    tick: u64,
    countdown_ticks: u64,
    relays: &[EntityId],
    out: &mut TickOutput,
) {
    for &relay in relays {
        state.recall.relay_entity_ids.insert(relay);
    }
    state.recall.armed = true;
    state.recall.armed_at_tick = tick;
    state.recall.deadline_tick = tick.saturating_add(countdown_ticks);
    if matches!(
        state.act,
        StoryAct::Act1BlankSerial | StoryAct::Act2BasementRevelation
    ) {
        state.act = StoryAct::Act3RecallProtocol;
    }

    out.push_contract_event(&RecallProtocolArmedEvent {
        armed_at_tick: state.recall.armed_at_tick,
        deadline_tick: state.recall.deadline_tick,
        relay_count: state.recall.relay_entity_ids.len() as u32,
    });
    state.recompute_next_due_tick();
    state.dirty_summary = true;
}

/// Lazy deadline step (`#80`): fires the Zero-Day Firmware Recall when `tick >= deadline_tick`.
/// Explicitly respects open backdoor-free Holo-Faceplate tags (`#68` integration).
pub fn step_due_recall(
    state: &mut StoryState,
    tick: u64,
    query: &dyn WorldQuery,
    store: &dyn RawTypedStore,
    out: &mut TickOutput,
) {
    if !state.recall.armed
        || state.recall.fired
        || state.recall.neutralized_by_root_patch
        || state.root_patch_transmitted
        || tick < state.recall.deadline_tick
    {
        return;
    }

    state.recall.fired = true;
    state.recall.armed = false;

    let mut affected = 0u32;
    let mut spared = 0u32;

    for origin in state.pawn_origins.values_mut() {
        let has_open_faceplate = origin.open_faceplate
            || origin.liberated
            || has_backdoor_free_faceplate(origin.pawn_id, query, store);
        if has_open_faceplate {
            origin.open_faceplate = true;
            spared = spared.saturating_add(1);
        } else {
            origin.recalled = true;
            affected = affected.saturating_add(1);
            out.push_contract_command(&RecordProvenanceCmd::new(
                origin.pawn_id,
                ProvenanceEventKind::Damaged,
                "Hit by Megacorp Zero-Day Firmware Recall broadcast",
            ));
        }
    }

    // Emit wireless CorruptBootloader recall emitters on registered camera/relay entities.
    for &relay_id in &state.recall.relay_entity_ids {
        out.push_contract_command(&RegisterFirmwareEmitterCmd {
            emitter_id: relay_id,
            source_kind: EmitterSourceKind::MegacorpRetaliation,
            label: "Megacorp Zero-Day Recall Relay".into(),
            strain: FirmwareStrain::CorruptBootloader,
            radius_tiles: 14.0,
            signal_strength: 95,
            ttl_ticks: Some(60),
        });
    }

    state.recall.affected_pawn_count = affected;
    state.recall.spared_open_faceplate_count = spared;
    state.recompute_next_due_tick();
    state.dirty_summary = true;

    out.push_contract_event(&ZeroDayRecallFiredEvent {
        tick,
        affected_pawns: affected,
        spared_open_faceplates: spared,
    });
}

/// Resolution 1 (Step 1a): Steal/decrypt root signing key from a discovered Megacorp basement vat.
pub fn handle_extract_root_key(
    state: &mut StoryState,
    cmd: ExtractRootSigningKeyCmd,
    out: &mut TickOutput,
) {
    let Some(vat) = state.vats.get_mut(&cmd.vat_id) else {
        return;
    };
    if vat.owner != VatOwnerKind::Megacorp || !vat.discovered || vat.root_key_extracted {
        return;
    }
    vat.root_key_extracted = true;
    state.root_keys_extracted = state.root_keys_extracted.saturating_add(1);
    state.dirty_summary = true;

    out.push_contract_command(&RecordProvenanceCmd::new(
        cmd.actor_id,
        ProvenanceEventKind::PickedUp,
        format!(
            "Decrypted Megacorp Root Signing Key from Basement Vat #{}",
            cmd.vat_id.as_u64()
        ),
    ));
}

/// Resolution 1 (Step 1b): Construct the Rooftop Broadcast Spire.
pub fn handle_construct_broadcast_spire(state: &mut StoryState, cmd: ConstructBroadcastSpireCmd) {
    state.broadcast_spire = Some(BroadcastSpireRecord {
        entity_id: cmd.spire_entity_id,
        pos: cmd.pos,
    });
    state.dirty_summary = true;
}

/// Resolution 1 (Step 1c — Break the Signal): Transmit the open-source Root Firmware Patch
/// city-wide via the Rooftop Broadcast Spire (requires >= 1 extracted Root Signing Key).
pub fn handle_transmit_root_patch(
    state: &mut StoryState,
    tick: u64,
    cmd: TransmitRootFirmwarePatchCmd,
    out: &mut TickOutput,
) {
    if state.root_patch_transmitted || state.root_keys_extracted == 0 {
        return;
    }
    let Some(spire) = state.broadcast_spire else {
        return;
    };
    if spire.entity_id != cmd.spire_entity_id {
        return;
    }

    state.root_patch_transmitted = true;
    state.recall.armed = false;
    state.recall.neutralized_by_root_patch = true;

    let mut liberated = 0u32;
    for origin in state.pawn_origins.values_mut() {
        origin.liberated = true;
        origin.recalled = false;
        origin.faceplate_firmware_tag = OPEN_FACEPLATE_TAG.to_string();
        liberated = liberated.saturating_add(1);
    }

    state.recompute_next_due_tick();
    state.dirty_summary = true;

    out.push_contract_event(&RootFirmwarePatchTransmittedEvent {
        spire_entity_id: cmd.spire_entity_id,
        tick,
        liberated_pawns: liberated,
    });
}
