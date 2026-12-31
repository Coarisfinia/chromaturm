use lib_render_desc::{MaterialDef, MaterialId, SurfacePattern};

/// Material palette IDs owned by `slice-acid-rain`.
pub use lib_render_desc::slots::MAT_ACID_GREEN;
pub use lib_render_desc::slots::MAT_ACID_RAIN_STREAK;

/// Returns data-driven [`MaterialDef`] descriptors owned by `slice-acid-rain`.
pub fn material_defs() -> Vec<(MaterialId, MaterialDef)> {
    vec![
        (
            MAT_ACID_GREEN,
            MaterialDef {
                albedo: [0.06, 0.95, 0.22],
                emissive_rgb: [0.08, 0.98, 0.24],
                emissive_strength: 1.95,
                roughness: 0.15,
                specular: 0.85,
                shininess: 72.0,
                pattern: SurfacePattern::AcidLiquid,
                neon_white_mix: 0.0,
            },
        ),
        (
            MAT_ACID_RAIN_STREAK,
            MaterialDef {
                albedo: [0.12, 1.0, 0.42],
                emissive_rgb: [0.12, 0.98, 0.36],
                emissive_strength: 1.85,
                roughness: 0.40,
                specular: 0.5,
                shininess: 48.0,
                pattern: SurfacePattern::AcidRainStreak,
                neon_white_mix: 0.0,
            },
        ),
    ]
}

/// Canonical element ID for the rooftop rainwater collector utility prop.
pub const ELEMENT_RAIN_COLLECTOR: &str = "slice_acid_rain:rain_collector";

/// Canonical element ID for the acid-rain puddle environmental hazard prop.
pub const ELEMENT_ACID_PUDDLE: &str = "slice_acid_rain:acid_puddle";

pub(crate) mod visuals;
