//! Pure Tier 3 / Tier 4 typed contract library for Visual Pawn Identity
//! (GitHub Issue #68): Faceplate Lineages, Personal OLED Signatures,
//! Configurable 3-Color Palettes, Silhouettes, and Open Role Pips.
//!
//! Strictly `lib-*` only: zero `core-*`, `slice-*`, or `app-*` dependencies.

mod commands;
pub mod presets;
mod types;

#[cfg(test)]
mod tests;

pub use commands::{
    CraftWorkshopFaceplateCmd, PawnIdentityChangedEvent, RegisterRolePipCmd, SetPawnCallsignCmd,
    SetPawnFaceplateCmd, SetPawnPaletteCmd, SetPawnSilhouetteCmd, ToggleCallsignOverlayCmd,
    WorkshopFaceplateCraftedEvent,
};
pub use presets::{
    MEGACORP_VAT_PALETTE, PLAYER_CREW_PALETTES, STREET_GANG_PALETTE, default_role_pips,
    player_crew_palette_for_slot,
};
pub use types::{
    CalloutDisplayMode, MAX_CALLSIGN_LEN, MAX_METADATA_TAGS, MAX_TAG_LEN, PAWN_IDENTITY_NAMESPACE,
    PAWN_IDENTITY_SUMMARY_KEY, PawnIdentitySnapshot, PawnIdentitySummarySnapshot, RolePipDef,
    TAG_FACEPLATE_BACKDOOR_FREE, TAG_FACEPLATE_CONSUMER_STREET, TAG_FACEPLATE_FACTORY_BACKDOOR,
    TAG_FACEPLATE_MEGACORP_VAT, TAG_FACEPLATE_WORKSHOP_DIY, entity_pawn_identity_key,
};
