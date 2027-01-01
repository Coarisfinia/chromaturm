//! Pure Tier 3 / Tier 4 typed contract crate for **Firmware & Signal Ecology**
//! (GitHub Issue #32).
//!
//! Defines wireless rogue firmware emitter descriptors, contagion strains, live Netrunner
//! patching & friendly chrome overclocking commands/events, deterministic firewall/patch
//! formulas, and read-only Tier 3 `TypedStore` snapshots.

pub mod codec;
pub mod commands;
pub mod events;
pub mod formulas;
pub mod snapshots;
pub mod types;

#[cfg(test)]
mod tests;

use chromaturm_slice_sdk::{EntityId, TypedKey};

pub use commands::{
    BlindCmd, DeactivateFirmwareEmitterCmd, OverclockChromeCmd, PatchFirmwareCmd,
    RegisterFirmwareEmitterCmd, SelectFirmwareTargetCmd,
};
pub use events::{
    ChromeGlitchEvent, ChromeOverclockExpiredEvent, ChromeOverclockedEvent,
    FirmwareActionRejectedEvent, FirmwareInfectedEvent, FirmwarePatchedEvent,
};
pub use formulas::{
    DEFAULT_BANDWIDTH, MAX_NETRUNNER_LINK_RANGE, MIN_OVERCLOCK_BANDWIDTH, MIN_PATCH_BANDWIDTH,
    OverclockProfile, REPEATER_RADIUS_TILES, REPEATER_SIGNAL_STRENGTH, compute_firewall_resistance,
    compute_infection_chance_pct, compute_overclock_profile, compute_patch_immunity_ticks,
    compute_patch_success_pct, effective_bandwidth,
};
pub use snapshots::{EntityFirmwareSnapshot, FirmwareSummarySnapshot};
pub use types::{
    ActiveInfection, ActiveOverclock, EmitterSourceKind, FirmwareActionRejectReason,
    FirmwareEmitterSnapshot, FirmwareStrain, StrainImmunity,
};

/// Canonical Tier 3 `TypedStore` namespace owned by `slice-firmware`.
pub const FIRMWARE_NAMESPACE: &str = "slice_firmware";

/// Global Tier 3 summary snapshot key published by `slice-firmware` for HUD & telemetry consumers.
pub const FIRMWARE_SUMMARY_KEY: TypedKey<FirmwareSummarySnapshot> =
    TypedKey::new(FIRMWARE_NAMESPACE, 1);

/// Per-entity Tier 3 firmware state snapshot key (`TypedStore` namespace `slice_firmware`).
pub const fn entity_firmware_state_key(entity: EntityId) -> TypedKey<EntityFirmwareSnapshot> {
    TypedKey::new(FIRMWARE_NAMESPACE, entity.to_u64() ^ 0x4649_524D_0000_0000)
}
