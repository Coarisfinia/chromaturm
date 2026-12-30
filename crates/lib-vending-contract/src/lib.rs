//! Pure shared Tier 3 / Tier 4 contract library for Ancient & Living Megacorp
//! Vending Machines (GitHub Issue #35).
//!
//! Zero `core-*`, `slice-*`, or `app-*` dependencies — strictly pure Rust data
//! types, deterministic hack & field-disassembly probability previews, bounds-checked
//! binary codecs, and typed Central Event Bus commands & events.

pub mod codec;
pub mod commands;
pub mod events;
pub mod formulas;
pub mod tags;
pub mod types;

#[cfg(test)]
mod tests;

use chromaturm_slice_sdk::{EntityId, TypedKey};

pub use commands::{
    BuyVendingItemCmd, DesignateVendingDisassembleCmd, DesignateVendingHackCmd,
    RegisterVendingMachineCmd, SelectVendingMachineCmd, SetPawnCreditsCmd, SetVendingBuyAllowedCmd,
};
pub use events::{
    MegacorpRetaliationEvent, VendingActionRejectedEvent, VendingDisassemblyCompletedEvent,
    VendingHackCompletedEvent, VendingPurchaseCompletedEvent,
};
pub use formulas::{
    DEFAULT_VENDING_CHASSIS_KG, VendingDisassemblyInput, VendingDisassemblyPreview,
    VendingHackInput, VendingHackPreview, compute_vending_disassembly_chances,
    compute_vending_disassembly_chances_from_stats, compute_vending_hack_chances,
    compute_vending_hack_chances_from_stats, roll_hack_outcome,
};
pub use tags::{HACKING_CHROME_BONUS, HackingChromeBonus};
pub use types::{
    LockState, RetaliationKind, VendingActionRejectReason, VendingMachineKind,
    VendingMachineSnapshot, VendingStockItem, VendingSummarySnapshot,
};

/// Canonical Tier 3 `TypedStore` namespace owned by `slice-vending`.
pub const VENDING_NAMESPACE: &str = "slice_vending";

/// Duration in simulation ticks of a 1 in-game day vending hack lockout.
pub const TICKS_PER_LOCKOUT_DAY: u64 = lib_provenance_contract::TICKS_PER_CYBER_DAY;

/// Global summary snapshot key published by `slice-vending` for HUD & telemetry consumers.
pub const VENDING_SUMMARY_KEY: TypedKey<VendingSummarySnapshot> =
    TypedKey::new(VENDING_NAMESPACE, 1);

/// Per-machine Tier 3 snapshot key (`TypedStore` namespace `slice_vending`).
pub const fn entity_vending_machine_key(machine_id: EntityId) -> TypedKey<VendingMachineSnapshot> {
    TypedKey::new(
        VENDING_NAMESPACE,
        machine_id.to_u64() ^ 0x5645_4E44_0000_0000,
    )
}
