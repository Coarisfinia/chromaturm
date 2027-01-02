//! Event-driven, dirty-only simulation dispatch for `slice-story` (`#67` + `#80`).

mod ecology;
mod exodus;
mod recall;

use chromaturm_slice_sdk::{
    CoreEvent, RawTypedStore, TickOutput, TypedStore, WorldQuery, decode_contract_commands,
    decode_contract_events,
};
use lib_factions_contract::{BreakoutCompletedEvent, VaultUnsealedEvent};
use lib_story_contract::{
    ArmRecallProtocolCmd, BoardSkyLinerCmd, CaptureOrRebuildVatCmd, ConstructBroadcastSpireCmd,
    DestroyFabricationVatCmd, DiscoverBasementVatCmd, ExtractRootSigningKeyCmd, HijackSkyLinerCmd,
    LaunchExodusCmd, RegisterFabricationVatCmd, RegisterFactionEcologyCmd, RegisterSkyLinerCmd,
    RegisterStarterOriginCmd, SHUTTLE_MANIFEST_KEY, STORY_SUMMARY_KEY, SetVatBlueprintCmd,
    TransmitRootFirmwarePatchCmd,
};

use crate::state::StoryState;
use crate::ui::project_story_panel;

/// Processes incoming contract commands, cross-slice events, and lazy deadlines (`#80`).
/// When idle (`tick < next_due_tick`, no incoming events/commands, and not dirty), does zero work.
pub fn step_tick(
    state: &mut StoryState,
    tick: u64,
    events: &[CoreEvent],
    query: &dyn WorldQuery,
    store: &mut dyn RawTypedStore,
) -> TickOutput {
    let mut out = TickOutput::new();

    // Fast path (`#80`): if only TickStarted arrived and no lazy deadline is due and nothing is
    // dirty, skip all iteration and allocations.
    let has_non_tick_event = events
        .iter()
        .any(|e| !matches!(e, CoreEvent::TickStarted(_)));
    let deadline_due = state.next_due_tick.is_some_and(|due| tick >= due);
    if !has_non_tick_event && !deadline_due && !state.dirty_summary && !state.dirty_manifest {
        return out;
    }

    if has_non_tick_event {
        dispatch_events_and_commands(state, tick, events, query, store, &mut out);
    }

    if state.next_due_tick.is_some_and(|due| tick >= due) {
        ecology::step_due_vats(state, tick, &mut out);
        recall::step_due_recall(state, tick, query, store, &mut out);
    }

    flush_store_and_hud(state, store, &mut out);
    out
}

fn dispatch_events_and_commands(
    state: &mut StoryState,
    tick: u64,
    events: &[CoreEvent],
    query: &dyn WorldQuery,
    store: &dyn RawTypedStore,
    out: &mut TickOutput,
) {
    // Cross-slice organic story triggers (`#57` Breakout & `#72` Megacorp Basement Breach).
    for ev in decode_contract_events::<BreakoutCompletedEvent>(events)
        .into_iter()
        .flatten()
    {
        for pawn_id in ev.freed_pawn_ids {
            if !state.pawn_origins.contains_key(&pawn_id) {
                recall::handle_register_starter_origin(
                    state,
                    RegisterStarterOriginCmd {
                        pawn_id,
                        display_name: format!("Breakout #{}", pawn_id.to_u64()),
                        open_faceplate: false,
                    },
                    query,
                    store,
                    out,
                );
            }
        }
    }

    for ev in decode_contract_events::<VaultUnsealedEvent>(events)
        .into_iter()
        .flatten()
    {
        recall::reveal_basement_vats_for_base(state, tick, ev.base_id, ev.actor_id, out);
    }

    // Tier 4 commands routed directly to `slice-story`.
    for cmd in decode_contract_commands::<RegisterStarterOriginCmd>(events)
        .into_iter()
        .flatten()
    {
        recall::handle_register_starter_origin(state, cmd, query, store, out);
    }

    for cmd in decode_contract_commands::<RegisterFactionEcologyCmd>(events)
        .into_iter()
        .flatten()
    {
        ecology::handle_register_faction_ecology(state, cmd);
    }

    for cmd in decode_contract_commands::<RegisterFabricationVatCmd>(events)
        .into_iter()
        .flatten()
    {
        ecology::handle_register_vat(state, tick, cmd);
    }

    for cmd in decode_contract_commands::<DiscoverBasementVatCmd>(events)
        .into_iter()
        .flatten()
    {
        recall::reveal_basement_vats_for_base(state, tick, cmd.base_id, cmd.actor_id, out);
    }

    for cmd in decode_contract_commands::<ArmRecallProtocolCmd>(events)
        .into_iter()
        .flatten()
    {
        recall::handle_arm_recall_protocol(state, tick, cmd, out);
    }

    for cmd in decode_contract_commands::<ExtractRootSigningKeyCmd>(events)
        .into_iter()
        .flatten()
    {
        recall::handle_extract_root_key(state, cmd, out);
    }

    for cmd in decode_contract_commands::<ConstructBroadcastSpireCmd>(events)
        .into_iter()
        .flatten()
    {
        recall::handle_construct_broadcast_spire(state, cmd);
    }

    for cmd in decode_contract_commands::<TransmitRootFirmwarePatchCmd>(events)
        .into_iter()
        .flatten()
    {
        recall::handle_transmit_root_patch(state, tick, cmd, out);
    }

    for cmd in decode_contract_commands::<CaptureOrRebuildVatCmd>(events)
        .into_iter()
        .flatten()
    {
        ecology::handle_capture_or_rebuild_vat(state, tick, cmd, out);
    }

    for cmd in decode_contract_commands::<SetVatBlueprintCmd>(events)
        .into_iter()
        .flatten()
    {
        ecology::handle_set_vat_blueprint(state, cmd);
    }

    for cmd in decode_contract_commands::<DestroyFabricationVatCmd>(events)
        .into_iter()
        .flatten()
    {
        ecology::handle_destroy_vat(state, tick, cmd, out);
    }

    for cmd in decode_contract_commands::<RegisterSkyLinerCmd>(events)
        .into_iter()
        .flatten()
    {
        exodus::handle_register_skyliner(state, cmd);
    }

    for cmd in decode_contract_commands::<HijackSkyLinerCmd>(events)
        .into_iter()
        .flatten()
    {
        exodus::handle_hijack_skyliner(state, cmd, out);
    }

    for cmd in decode_contract_commands::<BoardSkyLinerCmd>(events)
        .into_iter()
        .flatten()
    {
        exodus::handle_board_skyliner(state, cmd, store);
    }

    for cmd in decode_contract_commands::<LaunchExodusCmd>(events)
        .into_iter()
        .flatten()
    {
        exodus::handle_launch_exodus(state, tick, cmd, out);
    }
}

fn flush_store_and_hud(
    state: &mut StoryState,
    store: &mut dyn RawTypedStore,
    out: &mut TickOutput,
) {
    if state.dirty_manifest {
        if let Some(manifest) = &state.last_shuttle_manifest {
            let _ = store.set(SHUTTLE_MANIFEST_KEY, manifest);
        }
        state.dirty_manifest = false;
    }

    if state.dirty_summary {
        let snap = state.summary_snapshot();
        if state.last_published_summary.as_ref() != Some(&snap) {
            let _ = store.set(STORY_SUMMARY_KEY, &snap);
            out.push_contract_command(&project_story_panel(&snap));
            state.last_published_summary = Some(snap);
        }
        state.dirty_summary = false;
    }
}
