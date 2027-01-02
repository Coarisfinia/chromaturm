//! Uniform vertical slice: `slice-factions` (GitHub Issues #57 & #72).
//!
//! Owns:
//! - Public Bounty Network (replaces numeric reputation): universal Bounty Board, highest-bounty
//!   doctrine, mid-transit captures & ambush rescues, Bounty Vending Machine turn-ins, holding
//!   cells (never deleting alive targets), `"Rescue <Pawn>"` quests, and faceplate camera ID.
//! - Two-Path Megacorp Basement Breaches (Path A high-risk Brute Hack w/ Faction Bounty Pulse vs
//!   Path B Top-Floor Keystick Heist guarded by chromed-out Megaguards).
//! - Starter Ring (3 nearby Megacorps, never next door, zero initial boss repetition) & Outer Ring
//!   placement drawing from an open, data-driven pool of 4+ Megacorp Boss Archetypes.
//! - Captive Breakout starter scenario + persistent async faction bases + NPC boundary crossing.

mod content;
mod sim;
mod state;
mod ui;

pub use content::{
    ARCHETYPE_BRAIN_IN_A_VAT, ARCHETYPE_LEGACY_MAINFRAME_CEO, ARCHETYPE_MEGAGUARD_CEO,
    ARCHETYPE_SYMBIONT_MOGUL, builtin_boss_archetypes,
};
pub use sim::{AbstractBaseSnapshot, AsyncFactionPool, FactionsSlice};
pub use state::{FactionBaseRecord, FactionRecord, FactionsState, NpcTierRecord};
pub use ui::{FACTIONS_PANEL_ID, project_factions_panel};

/// Canonical slice ID matching `manifest.toml`.
pub const SLICE_ID: &str = "slice-factions";

/// Element ID for a gang thug NPC.
pub const ELEMENT_GANG_THUG: &str = "slice_factions:gang_thug";

/// Element ID for a ruin-ecology rogue bot raider.
pub const ELEMENT_ROGUE_BOT: &str = "slice_factions:rogue_bot";

/// Element ID for a ruin-ecology wild cyberfauna raider.
pub const ELEMENT_CYBERFAUNA: &str = "slice_factions:cyberfauna";

/// Element ID for a chromed-out Megaguard penthouse enforcer.
pub const ELEMENT_MEGAGUARD: &str = "slice_factions:megaguard";

/// Element ID for a Megacorp penthouse Boss carrying the physical Keystick.
pub const ELEMENT_MEGACORP_BOSS: &str = "slice_factions:megacorp_boss";

/// Element ID for a Bounty Vending Machine drop-chute kiosk.
pub const ELEMENT_BOUNTY_KIOSK: &str = "slice_factions:bounty_kiosk";

#[cfg(test)]
#[path = "factions_tests.rs"]
mod tests;
