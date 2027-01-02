//! Uniform vertical slice: `slice-story` (GitHub Issue #67).
//!
//! Implements Overarching Story & City Ecology:
//! - Secret Megacorp basement Pawn Fabrication Vats (~1/3 desertion supplying street factions)
//! - Self-balancing soft population caps & excess-burning proxy wars
//! - Three-act story spine (*"The Batch & The Basement"*: Blank Serial, Basement Revelation via
//!   `#72` vault breach, Zero-Day Firmware Recall respecting `#68` open backdoor-free faceplates)
//! - Three systemic resolutions with zero cutscenes: Liberation -> Usurpation, Scorched Earth,
//!   and Ascension / Exodus (multi-world continuation to Different City or Different Planet with
//!   lossless Shuttle Manifest serialization).

mod sim;
mod state;
pub mod ui;

#[cfg(test)]
mod tests;

use chromaturm_slice_sdk::{
    ContractTopic, CoreEvent, CorePrimitive, ElementRegistration, EventTopic, FallbackChain,
    RawTypedStore, Slice, SliceError, Snapshot, TickOutput, WorldQuery,
};
use lib_factions_contract::{BreakoutCompletedEvent, VaultUnsealedEvent};
use lib_story_contract::{
    ArmRecallProtocolCmd, BasementVatDiscoveredEvent, BoardSkyLinerCmd, CaptureOrRebuildVatCmd,
    ConstructBroadcastSpireCmd, DestroyFabricationVatCmd, DiscoverBasementVatCmd,
    ExodusLaunchedEvent, ExtractRootSigningKeyCmd, FabricationVatDestroyedEvent, HijackSkyLinerCmd,
    LaunchExodusCmd, PawnFabricatedEvent, RecallProtocolArmedEvent, RegisterFabricationVatCmd,
    RegisterFactionEcologyCmd, RegisterSkyLinerCmd, RegisterStarterOriginCmd,
    RootFirmwarePatchTransmittedEvent, SetVatBlueprintCmd, SoftCapProxyWarEvent,
    StoryResolvedEvent, TransmitRootFirmwarePatchCmd, ZeroDayRecallFiredEvent,
};

pub use state::{
    BroadcastSpireRecord, FabricationVatRecord, FactionEcologyRecord, PawnOriginRecord,
    RecallProtocolState, ShuttleRecord, StoryState,
};
pub use ui::{STORY_PANEL_ID, project_story_panel};

pub const SLICE_ID: &str = "slice-story";

/// Uniform WASI 0.3 vertical slice owning overarching story & city population ecology.
#[derive(Debug, Default)]
pub struct StorySlice {
    state: StoryState,
}

impl StorySlice {
    pub fn new() -> Self {
        Self {
            state: StoryState::new(),
        }
    }

    pub fn state(&self) -> &StoryState {
        &self.state
    }
}

impl Slice for StorySlice {
    fn id(&self) -> &'static str {
        SLICE_ID
    }

    fn subscriptions(&self) -> &[EventTopic] {
        &[EventTopic::TickStarted]
    }

    fn contract_subscriptions(&self) -> &[ContractTopic] {
        const SUBS: &[ContractTopic] = &[
            ContractTopic::of::<BreakoutCompletedEvent>(),
            ContractTopic::of::<VaultUnsealedEvent>(),
        ];
        SUBS
    }

    fn published_contracts(&self) -> &[ContractTopic] {
        const PUBLISHED: &[ContractTopic] = &[
            ContractTopic::of::<PawnFabricatedEvent>(),
            ContractTopic::of::<SoftCapProxyWarEvent>(),
            ContractTopic::of::<BasementVatDiscoveredEvent>(),
            ContractTopic::of::<RecallProtocolArmedEvent>(),
            ContractTopic::of::<ZeroDayRecallFiredEvent>(),
            ContractTopic::of::<RootFirmwarePatchTransmittedEvent>(),
            ContractTopic::of::<FabricationVatDestroyedEvent>(),
            ContractTopic::of::<ExodusLaunchedEvent>(),
            ContractTopic::of::<StoryResolvedEvent>(),
        ];
        PUBLISHED
    }

    fn handled_contract_commands(&self) -> &[ContractTopic] {
        const COMMANDS: &[ContractTopic] = &[
            ContractTopic::of_command::<RegisterStarterOriginCmd>(),
            ContractTopic::of_command::<RegisterFabricationVatCmd>(),
            ContractTopic::of_command::<RegisterFactionEcologyCmd>(),
            ContractTopic::of_command::<DiscoverBasementVatCmd>(),
            ContractTopic::of_command::<ArmRecallProtocolCmd>(),
            ContractTopic::of_command::<ExtractRootSigningKeyCmd>(),
            ContractTopic::of_command::<ConstructBroadcastSpireCmd>(),
            ContractTopic::of_command::<TransmitRootFirmwarePatchCmd>(),
            ContractTopic::of_command::<CaptureOrRebuildVatCmd>(),
            ContractTopic::of_command::<SetVatBlueprintCmd>(),
            ContractTopic::of_command::<DestroyFabricationVatCmd>(),
            ContractTopic::of_command::<RegisterSkyLinerCmd>(),
            ContractTopic::of_command::<HijackSkyLinerCmd>(),
            ContractTopic::of_command::<BoardSkyLinerCmd>(),
            ContractTopic::of_command::<LaunchExodusCmd>(),
        ];
        COMMANDS
    }

    fn registered_elements(&self) -> Vec<ElementRegistration> {
        vec![
            ElementRegistration::new(
                "slice_story:fabrication_vat",
                FallbackChain::builder()
                    .prefer_tag("powered_electronic")
                    .floor(CorePrimitive::PropStatic),
            )
            .with_tag("fabrication_vat")
            .with_tag("megacorp_basement")
            .with_tag("powered_electronic"),
            ElementRegistration::new(
                "slice_story:broadcast_spire",
                FallbackChain::builder()
                    .prefer_tag("powered_electronic")
                    .floor(CorePrimitive::PropStatic),
            )
            .with_tag("broadcast_spire")
            .with_tag("rooftop_relay")
            .with_tag("powered_electronic"),
            ElementRegistration::new(
                "slice_story:orbital_shuttle",
                FallbackChain::builder().floor(CorePrimitive::PropStatic),
            )
            .with_tag("orbital_shuttle")
            .with_tag("sky_liner")
            .with_tag("rooftop_vehicle"),
            ElementRegistration::new(
                "slice_story:root_signing_key",
                FallbackChain::builder().floor(CorePrimitive::ItemGeneric),
            )
            .with_tag("root_signing_key")
            .with_tag("keystick")
            .with_tag("encrypted_data"),
        ]
    }

    fn on_tick(
        &mut self,
        tick: u64,
        events: &[CoreEvent],
        query: &dyn WorldQuery,
        store: &mut dyn RawTypedStore,
    ) -> TickOutput {
        sim::step_tick(&mut self.state, tick, events, query, store)
    }

    fn save(&self) -> Result<Snapshot, SliceError> {
        self.state.save_state()
    }

    fn load(&mut self, snapshot: Snapshot) -> Result<(), SliceError> {
        self.state.load_state(snapshot)
    }
}
