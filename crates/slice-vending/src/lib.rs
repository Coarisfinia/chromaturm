//! Uniform vertical slice: `slice-vending` (22nd workspace slice, GitHub Issue #35).
//!
//! Implements **Ancient** (pre-megablock ruin) and **Living Megacorp** vending machines:
//! - Universal haulable loot containers (`#29`) preserving exact `EntityId`, stock, prices,
//!   and provenance history (`#31`)
//! - Dead-corp credit sinks (`dead_ledger_credits_lost`) and manual `Allow Buying` toggle
//!   (default `false` for ancient machines)
//! - Deterministic hacking (`CriticalFail`, `Fail` 1-day lockout, `PartialSuccess`,
//!   `FullSuccess`) scaled by `Bandwidth` + `HACKING_CHROME_BONUS`
//! - Living Megacorp permanent restock disabling & `MegacorpRetaliationEvent`
//! - Dynamic field disassembly (`#28`) with co-occurring independent outcomes and strict
//!   stat-gated probability curves (`blow_up == 0%` & `free_items == 0%` for healthy vanilla
//!   pawns), surfaced live in the stateless `VENDING` HUD panel.

pub mod content;
mod sim;
mod state;
pub mod ui;

#[cfg(test)]
mod tests;

pub const SLICE_ID: &str = "slice-vending";

pub use content::{
    ELEMENT_ANCIENT_VENDING_MACHINE, ELEMENT_LIVING_MEGACORP_VENDING_MACHINE,
    vending_chassis_composition,
};
pub use lib_vending_contract::{
    BuyVendingItemCmd, DEFAULT_VENDING_CHASSIS_KG, DesignateVendingDisassembleCmd,
    DesignateVendingHackCmd, HACKING_CHROME_BONUS, HackingChromeBonus, LockState,
    MegacorpRetaliationEvent, RegisterVendingMachineCmd, RetaliationKind, SelectVendingMachineCmd,
    SetPawnCreditsCmd, SetVendingBuyAllowedCmd, TICKS_PER_LOCKOUT_DAY, VENDING_NAMESPACE,
    VENDING_SUMMARY_KEY, VendingActionRejectReason, VendingActionRejectedEvent,
    VendingDisassemblyCompletedEvent, VendingDisassemblyInput, VendingDisassemblyPreview,
    VendingHackCompletedEvent, VendingHackInput, VendingHackPreview, VendingMachineKind,
    VendingMachineSnapshot, VendingPurchaseCompletedEvent, VendingStockItem,
    VendingSummarySnapshot, compute_vending_disassembly_chances,
    compute_vending_disassembly_chances_from_stats, compute_vending_hack_chances,
    compute_vending_hack_chances_from_stats, entity_vending_machine_key, roll_hack_outcome,
};
pub use state::VendingSlice;
pub use ui::{VENDING_PANEL_ID, project_vending_panel};
