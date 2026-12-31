//! Uniform vertical slice: `slice-doors` (GitHub Issue #56).
//!
//! Owns interactive door state (`Closed | Open`), voxel passability blocking,
//! pawn-ordered toggle jobs via `slice-jobs`, instant fog-of-war zone reveal via
//! `slice-worldgen`, lossless binary persistence, and vertical HUD projection.

use lib_render_desc::{MaterialDef, MaterialId, SurfacePattern};

mod sim;
mod state;
mod ui;

pub use state::{DoorRecord, DoorsSlice, PendingDoorOrder};

/// Canonical slice ID matching `manifest.toml`.
pub const SLICE_ID: &str = "slice-doors";

/// Registered element ID for an interactive exterior bulkhead door.
pub const ELEMENT_EXTERIOR_DOOR: &str = "slice_doors:exterior_door";

/// Material ID for a closed armored door bulkhead slab (blocks passage).
pub use lib_render_desc::slots::MAT_DOOR_BULKHEAD;

/// Material ID for the closed-door amber/red lock indicator strip.
pub use lib_render_desc::slots::MAT_DOOR_LOCKED_GLOW;

/// Material ID for the open-door emerald/cyan clearance indicator strip.
pub use lib_render_desc::slots::MAT_DOOR_OPEN_GLOW;

/// Returns slice-owned [`MaterialDef`] entries for interactive door rendering.
pub fn material_defs() -> Vec<(MaterialId, MaterialDef)> {
    vec![
        (
            MAT_DOOR_BULKHEAD,
            MaterialDef {
                albedo: [0.16, 0.20, 0.28],
                emissive_rgb: [0.0, 0.0, 0.0],
                emissive_strength: 0.0,
                roughness: 0.35,
                specular: 0.90,
                shininess: 84.0,
                pattern: SurfacePattern::BrushedSteel,
                neon_white_mix: 0.0,
            },
        ),
        (
            MAT_DOOR_LOCKED_GLOW,
            MaterialDef {
                albedo: [1.0, 0.36, 0.10],
                emissive_rgb: [1.0, 0.32, 0.08],
                emissive_strength: 2.8,
                roughness: 0.30,
                specular: 0.60,
                shininess: 48.0,
                pattern: SurfacePattern::NeonTube,
                neon_white_mix: 0.28,
            },
        ),
        (
            MAT_DOOR_OPEN_GLOW,
            MaterialDef {
                albedo: [0.10, 0.96, 0.62],
                emissive_rgb: [0.12, 1.0, 0.66],
                emissive_strength: 2.6,
                roughness: 0.30,
                specular: 0.60,
                shininess: 48.0,
                pattern: SurfacePattern::NeonTube,
                neon_white_mix: 0.30,
            },
        ),
    ]
}

#[cfg(test)]
#[path = "doors_tests.rs"]
mod tests;

mod content;
