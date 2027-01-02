//! Uniform vertical slice: `slice-anatomy`.
//!
//! Owns Chromaturm's hierarchical pawn anatomy tree (42 strictly typed [`BodyPartId`] durability
//! HP stats rooted at `Torso`, including internal organs, `HoloFaceplate`, and 20 individual
//! fingers & toes):
//! - Registers every body part with `slice-pawn-stats` including parent-child topology metadata.
//! - Computes live stat contributions (`Tempo`, `Bandwidth`, `Stability`) for intact parts
//!   (`HP > 0` with all ancestors intact) and cascades `HP == 0` missing state down subtrees.
//! - Projects a pure stateless vertical `ANATOMY` HUD panel (`ui`) following Approach B's
//!   damaged-only durability rule and smart subtree collapse for missing limbs/hands/feet/head.

pub mod content;
mod sim;
mod state;
pub mod ui;

pub use content::{
    BodyPartContribution, NANOMESH_DERMAL_OFFSET_METERS, body_part_contribution, project_pawn_rig,
    subtree_full_contribution,
};
pub use state::{AnatomySlice, AppliedAnatomyBonuses};
pub use ui::ANATOMY_PANEL_ID;

use chromaturm_slice_sdk::{
    ContractTopic, CoreEvent, EventTopic, RawTypedStore, Slice, SliceError, Snapshot, TickOutput,
    WorldQuery,
};
use lib_identity_contract::PawnIdentityChangedEvent;
use lib_stat_contract::{RemoveRigAttachmentCmd, SetRigAttachmentCmd, StatChangedEvent};
use lib_ui_contract::UiTreeUpdatedEvent;

pub const SLICE_ID: &str = "slice-anatomy";
pub const MODIFIER_ANATOMY_INTEGRITY: &str = "anatomy_integrity";

impl Slice for AnatomySlice {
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

    fn contract_subscriptions(&self) -> &[ContractTopic] {
        const SUBS: &[ContractTopic] = &[
            ContractTopic::of::<StatChangedEvent>(),
            ContractTopic::of::<UiTreeUpdatedEvent>(),
            ContractTopic::of::<PawnIdentityChangedEvent>(),
        ];
        SUBS
    }

    fn handled_contract_commands(&self) -> &[ContractTopic] {
        const CMDS: &[ContractTopic] = &[
            ContractTopic::of_command::<SetRigAttachmentCmd>(),
            ContractTopic::of_command::<RemoveRigAttachmentCmd>(),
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
