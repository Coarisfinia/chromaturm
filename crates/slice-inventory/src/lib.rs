//! Uniform vertical slice: `slice-inventory`.
//!
//! Owns Chromaturm's zero-clone `EntityId` storage & material system (GitHub Issue #29):
//! - Tracks every movable entity's exact universe-scoped [`EntityLocation`] (`Placed`,
//!   `CarriedBy`, `ContainedIn`, `EquippedOn`) with zero cloning or re-serialization.
//! - Gives every pawn default starter pockets / utility sling, supports worn containers
//!   (e.g. `CourierPack`), and chrome storage upgrades (`SubdermalStashCavity`, `MagLockDermalPads`).
//! - Derives equipment weight, armor rating, and multi-material scrap yield from `N`-material
//!   `%` composition, physical thickness, item multipliers, and explicit `PartCoverage`.
//! - Projects equipped items onto the pawn's procedural rig via `SetRigAttachmentCmd` and syncs
//!   `CargoClass` to `slice-movement` via `SetPawnCargoCmd`.
//! - Publishes a pure stateless vertical `INVENTORY` HUD panel (`ui`) displaying transparent
//!   Weight (`kg`) + Volume (`L`) usage.

pub mod content;
mod sim;
mod state;
pub mod ui;

#[cfg(test)]
mod inventory_tests;

pub use content::{
    ELEMENT_BALLISTIC_VEST, ELEMENT_COURIER_PACK, ELEMENT_CYBER_EARRING, ELEMENT_FINGERLESS_GLOVES,
    ELEMENT_MAG_LOCK_DERMAL_PADS, ELEMENT_SUBDERMAL_STASH_CAVITY, MAT_BALLISTIC_STEEL,
    MAT_COURIER_PACK, MAT_SYNTHWEAVE_FABRIC, MAT_TACTICAL_GLOVE, ballistic_vest_equipment_spec,
    builtin_materials, courier_pack_equipment_spec, cyber_earring_equipment_spec,
    default_starter_pockets_spec, equipment_to_rig_attachment, fingerless_gloves_equipment_spec,
    mag_lock_dermal_pads_spec, material_defs, padded_jacket_equipment_spec,
    subdermal_stash_cavity_spec,
};
pub use state::{InventorySlice, ItemRecord, default_pockets_entity_id};
pub use ui::INVENTORY_PANEL_ID;

use chromaturm_slice_sdk::{
    ContractTopic, CoreEvent, EventTopic, RawTypedStore, Slice, SliceError, Snapshot, TickOutput,
    WorldQuery,
};
use lib_inventory_contract::{
    ApplyShrinkCmd, DropEntityCmd, EquipItemCmd, PickUpEntityCmd, RegisterContainerCmd,
    RegisterItemCmd, RegisterMaterialCmd, StoreInContainerCmd, UnequipItemCmd,
};
use lib_ui_contract::UiTreeUpdatedEvent;

pub const SLICE_ID: &str = "slice-inventory";

impl Slice for InventorySlice {
    fn visuals(&self) -> lib_render_desc::Visuals {
        lib_render_desc::Visuals {
            materials: crate::material_defs(),
            ..Default::default()
        }
    }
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
        const SUBS: &[ContractTopic] = &[ContractTopic::of::<UiTreeUpdatedEvent>()];
        SUBS
    }

    fn handled_contract_commands(&self) -> &[ContractTopic] {
        const CMDS: &[ContractTopic] = &[
            ContractTopic::of_command::<RegisterMaterialCmd>(),
            ContractTopic::of_command::<RegisterItemCmd>(),
            ContractTopic::of_command::<RegisterContainerCmd>(),
            ContractTopic::of_command::<PickUpEntityCmd>(),
            ContractTopic::of_command::<StoreInContainerCmd>(),
            ContractTopic::of_command::<DropEntityCmd>(),
            ContractTopic::of_command::<EquipItemCmd>(),
            ContractTopic::of_command::<UnequipItemCmd>(),
            ContractTopic::of_command::<ApplyShrinkCmd>(),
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
