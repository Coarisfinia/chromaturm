//! Uniform vertical slice: `slice-factions` (GitHub Issue #57).
//!
//! Owns:
//! - Captive Breakout starter scenario (3 captive pawns + 2-durability `ElbowBlade` implant).
//! - Emergent faction reputation & escalating Raid Doctrine (Tier 1 non-lethal vs Tier 2 lethal).
//! - Peaceful fallback ruin ecology (`RogueBots` / `WildCyberfauna`) when zero factions are hostile.
//! - Persistent world-generated faction bases with separate-core deterministic `AsyncFactionPool`
//!   and lazy hydration on fog reveal.
//! - Bidirectional NPC fidelity boundary crossing (`AbstractAsync <-> FullFidelity`) preserving
//!   exact `EntityId`, anatomy, inventory, and provenance.
//! - Compact vertical `FACTIONS` HUD panel projected via `lib-ui-contract`.

mod sim;
mod state;
mod ui;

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

#[cfg(test)]
#[path = "factions_tests.rs"]
mod tests;
