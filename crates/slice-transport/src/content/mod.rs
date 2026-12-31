use lib_render_desc::{MaterialDef, MaterialId, SurfacePattern};

/// Material palette IDs owned by `slice-transport`.
pub use lib_render_desc::slots::MAT_ACRYLIC_GLASS;
pub use lib_render_desc::slots::MAT_FREIGHT_HAZARD;
pub use lib_render_desc::slots::MAT_MAG_RAIL_GLOW;

/// Canonical element ID for the 1-tile powered Mag-Rail / Bidirectional Grav-Pole spine.
pub const ELEMENT_MAG_RAIL_SPINE: &str = "slice_transport:mag_rail_spine";

/// Canonical element ID for the translucent acrylic Pneumatic Transit Tube with neon rings.
pub const ELEMENT_PNEUMATIC_TUBE: &str = "slice_transport:pneumatic_tube";

/// Canonical element ID for the open industrial Freight Lift / Counterweight Cage.
pub const ELEMENT_FREIGHT_LIFT_CAGE: &str = "slice_transport:freight_lift_cage";

/// Returns data-driven [`MaterialDef`] descriptors owned by `slice-transport`.
pub fn material_defs() -> Vec<(MaterialId, MaterialDef)> {
    vec![
        (
            MAT_ACRYLIC_GLASS,
            MaterialDef {
                albedo: [0.22, 0.72, 0.88],
                emissive_rgb: [0.14, 0.78, 1.0],
                emissive_strength: 0.75,
                roughness: 0.08,
                specular: 0.96,
                shininess: 112.0,
                pattern: SurfacePattern::AcrylicGlass,
                neon_white_mix: 0.30,
            },
        ),
        (
            MAT_MAG_RAIL_GLOW,
            MaterialDef {
                albedo: [0.14, 0.62, 1.0],
                emissive_rgb: [0.18, 0.72, 1.0],
                emissive_strength: 2.8,
                roughness: 0.28,
                specular: 0.72,
                shininess: 64.0,
                pattern: SurfacePattern::NeonTube,
                neon_white_mix: 0.45,
            },
        ),
        (
            MAT_FREIGHT_HAZARD,
            MaterialDef {
                albedo: [0.76, 0.50, 0.08],
                emissive_rgb: [0.85, 0.52, 0.06],
                emissive_strength: 0.55,
                roughness: 0.26,
                specular: 0.78,
                shininess: 64.0,
                pattern: SurfacePattern::BrushedSteel,
                neon_white_mix: 0.0,
            },
        ),
    ]
}

pub(crate) mod visuals;
