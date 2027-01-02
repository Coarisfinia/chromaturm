//! Contract command dispatch routing for `slice-factions`.

use chromaturm_slice_sdk::{
    CoreEvent, RawTypedStore, TickOutput, WorldQuery, decode_contract_commands,
};
use lib_factions_contract::{
    AmbushRescueInTransitCmd, AttemptVaultBruteHackCmd, BreakoutCutFreeCmd, CancelBountyCmd,
    CaptureBountyTargetCmd, CompleteRescueQuestCmd, DemoteNpcToAbstractSimCmd, EvaluateCameraIdCmd,
    GenerateMegacorpWorldCmd, LootBossKeystickCmd, PostBountyCmd, PromoteNpcToFullSimCmd,
    RegisterBossArchetypeCmd, RegisterBountyKioskCmd, RegisterFactionBaseCmd, RegisterFactionCmd,
    ReportStarterThugCallInCmd, RequestBaseHydrationCmd, SubmitBountyAtKioskCmd,
    UnlockVaultWithKeystickCmd,
};

use super::{FactionsSlice, bounty, hydration, megacorp};

pub(super) fn dispatch_contract_commands(
    slice: &mut FactionsSlice,
    tick: u64,
    events: &[CoreEvent],
    query: &dyn WorldQuery,
    store: &dyn RawTypedStore,
    out: &mut TickOutput,
) {
    for cmd in decode_contract_commands::<RegisterFactionCmd>(events)
        .into_iter()
        .flatten()
    {
        slice.handle_register_faction(cmd);
    }
    for cmd in decode_contract_commands::<RegisterFactionBaseCmd>(events)
        .into_iter()
        .flatten()
    {
        slice.handle_register_base(cmd);
    }
    for cmd in decode_contract_commands::<RegisterBossArchetypeCmd>(events)
        .into_iter()
        .flatten()
    {
        megacorp::handle_register_boss_archetype(&mut slice.state, cmd);
    }
    for cmd in decode_contract_commands::<GenerateMegacorpWorldCmd>(events)
        .into_iter()
        .flatten()
    {
        megacorp::handle_generate_megacorp_world(&mut slice.state, cmd);
    }
    for cmd in decode_contract_commands::<BreakoutCutFreeCmd>(events)
        .into_iter()
        .flatten()
    {
        slice.handle_breakout_cut_free(cmd, query, out);
    }
    for cmd in decode_contract_commands::<ReportStarterThugCallInCmd>(events)
        .into_iter()
        .flatten()
    {
        bounty::handle_starter_thug_callin(&mut slice.state, tick, cmd, store, out);
    }
    for cmd in decode_contract_commands::<PostBountyCmd>(events)
        .into_iter()
        .flatten()
    {
        bounty::handle_post_bounty(&mut slice.state, tick, cmd, store, out);
    }
    for cmd in decode_contract_commands::<CancelBountyCmd>(events)
        .into_iter()
        .flatten()
    {
        bounty::handle_cancel_bounty(&mut slice.state, cmd);
    }
    for cmd in decode_contract_commands::<RegisterBountyKioskCmd>(events)
        .into_iter()
        .flatten()
    {
        bounty::handle_register_kiosk(&mut slice.state, cmd);
    }
    for cmd in decode_contract_commands::<CaptureBountyTargetCmd>(events)
        .into_iter()
        .flatten()
    {
        bounty::handle_capture_target(&mut slice.state, cmd, out);
    }
    for cmd in decode_contract_commands::<AmbushRescueInTransitCmd>(events)
        .into_iter()
        .flatten()
    {
        bounty::handle_ambush_rescue_in_transit(&mut slice.state, cmd, out);
    }
    for cmd in decode_contract_commands::<SubmitBountyAtKioskCmd>(events)
        .into_iter()
        .flatten()
    {
        bounty::handle_submit_bounty_at_kiosk(&mut slice.state, tick, cmd, store, out);
    }
    for cmd in decode_contract_commands::<CompleteRescueQuestCmd>(events)
        .into_iter()
        .flatten()
    {
        bounty::handle_complete_rescue_quest(&mut slice.state, cmd, out);
    }
    for cmd in decode_contract_commands::<EvaluateCameraIdCmd>(events)
        .into_iter()
        .flatten()
    {
        bounty::handle_evaluate_camera_id(cmd, query, out);
    }
    for cmd in decode_contract_commands::<AttemptVaultBruteHackCmd>(events)
        .into_iter()
        .flatten()
    {
        megacorp::handle_attempt_vault_brute_hack(&mut slice.state, tick, cmd, store, out);
    }
    for cmd in decode_contract_commands::<LootBossKeystickCmd>(events)
        .into_iter()
        .flatten()
    {
        megacorp::handle_loot_boss_keystick(&mut slice.state, cmd, out);
    }
    for cmd in decode_contract_commands::<UnlockVaultWithKeystickCmd>(events)
        .into_iter()
        .flatten()
    {
        megacorp::handle_unlock_vault_with_keystick(&mut slice.state, cmd, out);
    }
    for cmd in decode_contract_commands::<RequestBaseHydrationCmd>(events)
        .into_iter()
        .flatten()
    {
        hydration::hydrate_base_to(&mut slice.state, cmd.base_id, cmd.target_state, out);
    }
    for cmd in decode_contract_commands::<PromoteNpcToFullSimCmd>(events)
        .into_iter()
        .flatten()
    {
        hydration::handle_promote_npc(&mut slice.state, cmd, out);
    }
    for cmd in decode_contract_commands::<DemoteNpcToAbstractSimCmd>(events)
        .into_iter()
        .flatten()
    {
        hydration::handle_demote_npc(&mut slice.state, cmd, out);
    }
}
