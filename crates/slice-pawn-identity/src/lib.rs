//! Uniform vertical slice implementing GitHub Issue #68:
//! Visual Pawn Identity — Faceplate Lineages (Megacorp Vat, Consumer/Street, DIY Workshop),
//! Personal OLED Signatures, Configurable 3-Color Palettes, Silhouettes & Open Role Pips.

mod content;
mod sim;
mod state;
mod ui;

#[cfg(test)]
mod tests;

pub use state::PawnIdentitySlice;

/// Canonical slice identifier matching `manifest.toml`.
pub const SLICE_ID: &str = "slice-pawn-identity";

/// Canonical element ID for the craftable DIY Colony Workshop faceplate.
pub const ELEMENT_WORKSHOP_FACEPLATE: &str = "slice_pawn_identity:workshop_faceplate";

/// Canonical element ID for a sterile Megacorp factory-vat grunt.
pub const ELEMENT_MEGACORP_VAT_GRUNT: &str = "slice_pawn_identity:megacorp_vat_grunt";
