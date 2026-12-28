//! Abstract, domain-agnostic pawn stats ledger vertical slice (`slice-pawn-stats`).
//!
//! Owns per-entity numeric stat instances, named/TTL modifiers, threshold event emission,
//! Tier 3 read-only [`lib_stat_contract::StatTableSnapshot`] publishing, and vertical HUD
//! projection via [`ui`].

mod sim;
mod state;
pub mod ui;

pub use state::{PawnStatsSlice, StatInstance, StatModifier};

use chromaturm_slice_sdk::{
    ContractTopic, CoreEvent, EventTopic, RawTypedStore, Slice, SliceError, Snapshot, TickOutput,
    WorldQuery,
};
use lib_stat_contract::{
    ApplyStatModifierCmd, ModifyStatCmd, RegisterStatCmd, RemoveStatModifierCmd, SetStatCmd,
    StatChangedEvent, StatThresholdCrossedEvent, UnregisterStatCmd,
};
use lib_ui_contract::UiTreeUpdatedEvent;

impl Slice for PawnStatsSlice {
    fn id(&self) -> &'static str {
        "slice-pawn-stats"
    }

    fn subscriptions(&self) -> &[EventTopic] {
        &[
            EventTopic::TickStarted,
            EventTopic::EntityLifecycle,
            EventTopic::SliceLifecycle,
        ]
    }

    fn contract_subscriptions(&self) -> &[ContractTopic] {
        const SUBS: &[ContractTopic] = &[ContractTopic::of::<UiTreeUpdatedEvent>()];
        SUBS
    }

    fn published_contracts(&self) -> &[ContractTopic] {
        const PUBLISHED: &[ContractTopic] = &[
            ContractTopic::of::<StatChangedEvent>(),
            ContractTopic::of::<StatThresholdCrossedEvent>(),
        ];
        PUBLISHED
    }

    fn handled_contract_commands(&self) -> &[ContractTopic] {
        const COMMANDS: &[ContractTopic] = &[
            ContractTopic::of_command::<RegisterStatCmd>(),
            ContractTopic::of_command::<UnregisterStatCmd>(),
            ContractTopic::of_command::<ModifyStatCmd>(),
            ContractTopic::of_command::<SetStatCmd>(),
            ContractTopic::of_command::<ApplyStatModifierCmd>(),
            ContractTopic::of_command::<RemoveStatModifierCmd>(),
        ];
        COMMANDS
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
