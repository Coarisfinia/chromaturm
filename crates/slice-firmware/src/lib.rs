//! Uniform vertical slice: `slice-firmware` (23rd workspace slice, GitHub Issue #32).
//!
//! Implements **Firmware & Signal Ecology**:
//! - Wireless rogue firmware emitters (darknet vaults, malfunctioning machines, shady chrome,
//!   and `MegacorpRetaliationEvent::SignalInterference` from `slice-vending`)
//! - Deterministic proximity contagion mitigated by `Bandwidth` firewall resistance and
//!   post-patch strain immunity, with secondary short-range repeaters for severe strains
//! - Visible OLED Holo-Faceplate corruption (`SetRigAttachmentCmd` + `CyberpsychosisTwitch`),
//!   `Stability`/`Bandwidth` penalties, and periodic `ChromeGlitchEvent` twitches
//! - Live Netrunner patching (`PatchFirmwareCmd`) restoring faceplate visuals, granting
//!   strain immunity, and recording provenance (`lib-provenance-contract`)
//! - Friendly chrome overclocking (`OverclockChromeCmd`) granting timed `+Tempo` at a
//!   `-Stability` cost, surfaced live in the stateless `SIGNAL / FIRMWARE` HUD panel.

pub mod content;
mod sim;
mod state;
pub mod ui;

#[cfg(test)]
mod tests;

pub const SLICE_ID: &str = "slice-firmware";

pub use content::{
    ATTACHMENT_CHROME_OVERCLOCK_GLOW, ATTACHMENT_FACEPLATE_POPUP_AD, ELEMENT_ROGUE_SIGNAL_BEACON,
    MODIFIER_FIRMWARE_BANDWIDTH, MODIFIER_FIRMWARE_STABILITY, MODIFIER_OVERCLOCK_STABILITY,
    MODIFIER_OVERCLOCK_TEMPO, chrome_overclock_attachment, faceplate_corruption_attachment,
};
pub use lib_firmware_contract::{
    ActiveInfection, ActiveOverclock, ChromeGlitchEvent, ChromeOverclockExpiredEvent,
    ChromeOverclockedEvent, DEFAULT_BANDWIDTH, DeactivateFirmwareEmitterCmd, EmitterSourceKind,
    EntityFirmwareSnapshot, FIRMWARE_NAMESPACE, FIRMWARE_SUMMARY_KEY, FirmwareActionRejectReason,
    FirmwareActionRejectedEvent, FirmwareEmitterSnapshot, FirmwareInfectedEvent,
    FirmwarePatchedEvent, FirmwareStrain, FirmwareSummarySnapshot, MAX_NETRUNNER_LINK_RANGE,
    MIN_OVERCLOCK_BANDWIDTH, MIN_PATCH_BANDWIDTH, OverclockChromeCmd, OverclockProfile,
    PatchFirmwareCmd, REPEATER_RADIUS_TILES, REPEATER_SIGNAL_STRENGTH, RegisterFirmwareEmitterCmd,
    SelectFirmwareTargetCmd, StrainImmunity, compute_firewall_resistance,
    compute_infection_chance_pct, compute_overclock_profile, compute_patch_immunity_ticks,
    compute_patch_success_pct, effective_bandwidth, entity_firmware_state_key,
};
pub use state::FirmwareSlice;
pub use ui::{FIRMWARE_PANEL_ID, project_firmware_panel};
