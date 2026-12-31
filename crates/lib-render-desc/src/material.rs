//! Data-driven voxel material definitions and palettes.

use std::collections::BTreeMap;

/// Numeric voxel material palette index (`0` = empty/air).
pub type MaterialId = u16;

/// Procedural surface shading pattern applied by the voxel renderer.
#[derive(
    serde::Serialize, serde::Deserialize, Debug, Clone, Copy, PartialEq, Eq, Hash, Default,
)]
pub enum SurfacePattern {
    /// Matte beveled voxel block.
    #[default]
    Plain,
    /// Wet architectural concrete with subtle rain-puddle specular patches.
    WetConcrete,
    /// Industrial metal catwalk crosshatch grate with steel ribs and dark slots.
    CatwalkGrate,
    /// Brushed dark gunmetal structural beams with chamfer edge sheen.
    BrushedSteel,
    /// Glowing cyberpunk neon light housing with dark frame and hot HDR core.
    NeonTube,
    /// Incandescent high-bloom spark core voxel.
    SparkCore,
    /// Shimmering emissive liquid/puddle voxel.
    AcidLiquid,
    /// Falling atmospheric rain streak voxel brighter toward the leading tip.
    AcidRainStreak,
    /// Translucent framed acrylic glass for back-wall windows, shaft doors, and pneumatic tubes.
    AcrylicGlass,
    /// Dark holographic 2.5D fog-of-war scanline shroud veiling unexplored areas.
    FogShroud,
    /// Translucent wireframe/scanline ghosting for depth-faded foreground `+Z` vehicles.
    DepthFadedGhost,
}

/// Complete surface appearance descriptor for a single voxel [`MaterialId`].
#[derive(serde::Serialize, serde::Deserialize, Debug, Clone, Copy, PartialEq)]
pub struct MaterialDef {
    /// Linear RGB base diffuse albedo.
    pub albedo: [f32; 3],
    /// Linear RGB emissive radiance tint.
    pub emissive_rgb: [f32; 3],
    /// Multiplier applied to `emissive_rgb` (0.0 = non-emissive).
    pub emissive_strength: f32,
    /// Surface roughness in `[0.0, 1.0]` (`0.0` = mirror glossy, `1.0` = fully diffuse).
    pub roughness: f32,
    /// Blinn-Phong specular strength used by the software renderer.
    pub specular: f32,
    /// Blinn-Phong specular exponent used by the software renderer.
    pub shininess: f32,
    /// Procedural surface pattern selector.
    pub pattern: SurfacePattern,
    /// Optional white-core mix factor `[0.0, 1.0]` for [`SurfacePattern::NeonTube`].
    pub neon_white_mix: f32,
}

impl MaterialDef {
    /// Neutral matte fallback material returned when an unregistered material ID is sampled.
    pub const fn fallback() -> Self {
        Self {
            albedo: [0.35, 0.35, 0.40],
            emissive_rgb: [0.0, 0.0, 0.0],
            emissive_strength: 0.0,
            roughness: 0.75,
            specular: 0.25,
            shininess: 24.0,
            pattern: SurfacePattern::Plain,
            neon_white_mix: 0.0,
        }
    }

    /// Returns `true` when this material emits HDR light.
    pub fn is_emissive(&self) -> bool {
        self.emissive_strength > 0.0
    }

    /// Returns `true` when this material is translucent/see-through (does not occlude solid faces behind it).
    pub const fn is_transparent(&self) -> bool {
        matches!(
            self.pattern,
            SurfacePattern::AcrylicGlass
                | SurfacePattern::FogShroud
                | SurfacePattern::DepthFadedGhost
        )
    }
}

impl Default for MaterialDef {
    fn default() -> Self {
        Self::fallback()
    }
}

/// Semantic material ID bindings used by the renderer for procedural VFX (sparks & rain).
#[derive(serde::Serialize, serde::Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub struct EffectMaterials {
    pub spark_core: MaterialId,
    pub spark_trail: MaterialId,
    pub rain_streak_primary: MaterialId,
    pub rain_streak_secondary: MaterialId,
    pub rain_splash: MaterialId,
}

/// Built-in default VFX material slots in the upper reserved range so slices can
/// register low IDs (`1..=1000`) freely without collisions unless overridden.
pub const DEFAULT_MAT_SPARK_CORE: MaterialId = 65_001;
pub const DEFAULT_MAT_SPARK_TRAIL: MaterialId = 65_002;
pub const DEFAULT_MAT_RAIN_STREAK_PRIMARY: MaterialId = 65_003;
pub const DEFAULT_MAT_RAIN_STREAK_SECONDARY: MaterialId = 65_004;
pub const DEFAULT_MAT_RAIN_SPLASH: MaterialId = 65_005;
pub const DEFAULT_MAT_FOG_SHROUD: MaterialId = 65_006;
pub const DEFAULT_MAT_SELECTION_RING: MaterialId = 65_007;
pub const DEFAULT_MAT_BOULEVARD_ASPHALT: MaterialId = 65_010;
pub const DEFAULT_MAT_BOULEVARD_CURB: MaterialId = 65_011;
pub const DEFAULT_MAT_BOULEVARD_LANE_GLOW: MaterialId = 65_012;
pub const DEFAULT_MAT_BOULEVARD_CROSSWALK: MaterialId = 65_013;
pub const DEFAULT_MAT_TRANSIT_HEADLIGHT: MaterialId = 65_014;
pub const DEFAULT_MAT_TRANSIT_TAILLIGHT: MaterialId = 65_015;
pub const DEFAULT_MAT_TRANSIT_SPINNER: MaterialId = 65_016;
pub const DEFAULT_MAT_TRANSIT_DELIVERY: MaterialId = 65_017;
pub const DEFAULT_MAT_TRANSIT_RAIDER: MaterialId = 65_018;
pub const DEFAULT_MAT_TRANSIT_MEGACORP: MaterialId = 65_019;
pub const DEFAULT_MAT_TRANSIT_SHUTTLE: MaterialId = 65_020;
pub const DEFAULT_MAT_TRANSIT_GHOST: MaterialId = 65_021;

impl Default for EffectMaterials {
    fn default() -> Self {
        Self {
            spark_core: DEFAULT_MAT_SPARK_CORE,
            spark_trail: DEFAULT_MAT_SPARK_TRAIL,
            rain_streak_primary: DEFAULT_MAT_RAIN_STREAK_PRIMARY,
            rain_streak_secondary: DEFAULT_MAT_RAIN_STREAK_SECONDARY,
            rain_splash: DEFAULT_MAT_RAIN_SPLASH,
        }
    }
}

/// Data-driven voxel material registry queried by the mesher and renderer.
#[derive(serde::Serialize, serde::Deserialize, Debug, Clone, PartialEq)]
pub struct MaterialPalette {
    materials: BTreeMap<MaterialId, MaterialDef>,
    fallback: MaterialDef,
    effects: EffectMaterials,
}

impl Default for MaterialPalette {
    fn default() -> Self {
        Self::new()
    }
}

impl MaterialPalette {
    /// Creates a palette seeded only with neutral fallback and default procedural VFX materials.
    pub fn new() -> Self {
        let mut palette = Self {
            materials: BTreeMap::new(),
            fallback: MaterialDef::fallback(),
            effects: EffectMaterials::default(),
        };
        palette.register_default_vfx_materials();
        palette
    }

    fn register_default_vfx_materials(&mut self) {
        self.register(
            DEFAULT_MAT_SPARK_CORE,
            MaterialDef {
                albedo: [1.0, 0.94, 0.72],
                emissive_rgb: [1.0, 0.86, 0.45],
                emissive_strength: 3.5,
                roughness: 0.20,
                specular: 0.8,
                shininess: 64.0,
                pattern: SurfacePattern::SparkCore,
                neon_white_mix: 0.0,
            },
        );
        self.register(
            DEFAULT_MAT_SPARK_TRAIL,
            MaterialDef {
                albedo: [1.0, 0.60, 0.10],
                emissive_rgb: [1.0, 0.54, 0.08],
                emissive_strength: 2.7,
                roughness: 0.45,
                specular: 0.45,
                shininess: 40.0,
                pattern: SurfacePattern::NeonTube,
                neon_white_mix: 0.42,
            },
        );
        self.register(
            DEFAULT_MAT_RAIN_STREAK_PRIMARY,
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
        );
        self.register(
            DEFAULT_MAT_RAIN_STREAK_SECONDARY,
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
        );
        self.register(
            DEFAULT_MAT_RAIN_SPLASH,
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
        );
        self.register(
            DEFAULT_MAT_FOG_SHROUD,
            MaterialDef {
                albedo: [0.012, 0.018, 0.036],
                emissive_rgb: [0.08, 0.36, 0.56],
                emissive_strength: 0.65,
                roughness: 0.85,
                specular: 0.25,
                shininess: 24.0,
                pattern: SurfacePattern::FogShroud,
                neon_white_mix: 0.0,
            },
        );
        self.register(
            DEFAULT_MAT_SELECTION_RING,
            MaterialDef {
                albedo: [0.06, 0.96, 1.0],
                emissive_rgb: [0.06, 0.98, 1.0],
                emissive_strength: 3.1,
                roughness: 0.25,
                specular: 0.70,
                shininess: 64.0,
                pattern: SurfacePattern::NeonTube,
                neon_white_mix: 0.35,
            },
        );
        self.register_foreground_transit_materials();
    }

    fn register_foreground_transit_materials(&mut self) {
        self.register(
            DEFAULT_MAT_BOULEVARD_ASPHALT,
            MaterialDef {
                albedo: [0.055, 0.062, 0.088],
                emissive_rgb: [0.0, 0.0, 0.0],
                emissive_strength: 0.0,
                roughness: 0.30,
                specular: 0.85,
                shininess: 68.0,
                pattern: SurfacePattern::WetConcrete,
                neon_white_mix: 0.0,
            },
        );
        self.register(
            DEFAULT_MAT_BOULEVARD_CURB,
            MaterialDef {
                albedo: [0.16, 0.19, 0.25],
                emissive_rgb: [0.0, 0.0, 0.0],
                emissive_strength: 0.0,
                roughness: 0.40,
                specular: 0.75,
                shininess: 56.0,
                pattern: SurfacePattern::BrushedSteel,
                neon_white_mix: 0.0,
            },
        );
        self.register(
            DEFAULT_MAT_BOULEVARD_LANE_GLOW,
            MaterialDef {
                albedo: [1.0, 0.72, 0.12],
                emissive_rgb: [1.0, 0.66, 0.10],
                emissive_strength: 2.3,
                roughness: 0.28,
                specular: 0.65,
                shininess: 48.0,
                pattern: SurfacePattern::NeonTube,
                neon_white_mix: 0.30,
            },
        );
        self.register(
            DEFAULT_MAT_BOULEVARD_CROSSWALK,
            MaterialDef {
                albedo: [0.14, 0.92, 1.0],
                emissive_rgb: [0.10, 0.88, 1.0],
                emissive_strength: 1.7,
                roughness: 0.30,
                specular: 0.60,
                shininess: 48.0,
                pattern: SurfacePattern::NeonTube,
                neon_white_mix: 0.25,
            },
        );
        self.register(
            DEFAULT_MAT_TRANSIT_HEADLIGHT,
            MaterialDef {
                albedo: [0.85, 0.98, 1.0],
                emissive_rgb: [0.72, 0.96, 1.0],
                emissive_strength: 3.6,
                roughness: 0.15,
                specular: 0.90,
                shininess: 96.0,
                pattern: SurfacePattern::NeonTube,
                neon_white_mix: 0.65,
            },
        );
        self.register(
            DEFAULT_MAT_TRANSIT_TAILLIGHT,
            MaterialDef {
                albedo: [1.0, 0.08, 0.14],
                emissive_rgb: [1.0, 0.06, 0.16],
                emissive_strength: 3.4,
                roughness: 0.20,
                specular: 0.80,
                shininess: 72.0,
                pattern: SurfacePattern::NeonTube,
                neon_white_mix: 0.20,
            },
        );
        self.register(
            DEFAULT_MAT_TRANSIT_SPINNER,
            MaterialDef {
                albedo: [0.11, 0.22, 0.34],
                emissive_rgb: [0.06, 0.78, 0.98],
                emissive_strength: 0.45,
                roughness: 0.28,
                specular: 0.90,
                shininess: 84.0,
                pattern: SurfacePattern::BrushedSteel,
                neon_white_mix: 0.0,
            },
        );
        self.register(
            DEFAULT_MAT_TRANSIT_DELIVERY,
            MaterialDef {
                albedo: [0.24, 0.20, 0.16],
                emissive_rgb: [0.95, 0.56, 0.12],
                emissive_strength: 0.22,
                roughness: 0.42,
                specular: 0.70,
                shininess: 52.0,
                pattern: SurfacePattern::BrushedSteel,
                neon_white_mix: 0.0,
            },
        );
        self.register(
            DEFAULT_MAT_TRANSIT_RAIDER,
            MaterialDef {
                albedo: [0.30, 0.09, 0.10],
                emissive_rgb: [0.98, 0.18, 0.12],
                emissive_strength: 0.42,
                roughness: 0.38,
                specular: 0.78,
                shininess: 64.0,
                pattern: SurfacePattern::BrushedSteel,
                neon_white_mix: 0.0,
            },
        );
        self.register(
            DEFAULT_MAT_TRANSIT_MEGACORP,
            MaterialDef {
                albedo: [0.36, 0.38, 0.46],
                emissive_rgb: [0.96, 0.18, 0.74],
                emissive_strength: 0.55,
                roughness: 0.22,
                specular: 0.94,
                shininess: 96.0,
                pattern: SurfacePattern::BrushedSteel,
                neon_white_mix: 0.0,
            },
        );
        self.register(
            DEFAULT_MAT_TRANSIT_SHUTTLE,
            MaterialDef {
                albedo: [0.10, 0.32, 0.28],
                emissive_rgb: [0.12, 0.96, 0.68],
                emissive_strength: 0.50,
                roughness: 0.24,
                specular: 0.92,
                shininess: 88.0,
                pattern: SurfacePattern::BrushedSteel,
                neon_white_mix: 0.0,
            },
        );
        self.register(
            DEFAULT_MAT_TRANSIT_GHOST,
            MaterialDef {
                albedo: [0.08, 0.24, 0.34],
                emissive_rgb: [0.12, 0.85, 1.0],
                emissive_strength: 0.95,
                roughness: 0.35,
                specular: 0.70,
                shininess: 64.0,
                pattern: SurfacePattern::DepthFadedGhost,
                neon_white_mix: 0.0,
            },
        );
    }

    /// Registers or replaces the [`MaterialDef`] for `id`.
    pub fn register(&mut self, id: MaterialId, def: MaterialDef) {
        self.materials.insert(id, def);
    }

    /// Bulk-registers material definitions from slices or catalogs.
    pub fn extend(&mut self, entries: impl IntoIterator<Item = (MaterialId, MaterialDef)>) {
        self.materials.extend(entries);
    }

    /// Resolves `id` to its registered [`MaterialDef`], or returns the fallback material.
    pub fn get(&self, id: MaterialId) -> MaterialDef {
        self.materials.get(&id).copied().unwrap_or(self.fallback)
    }

    pub fn contains(&self, id: MaterialId) -> bool {
        self.materials.contains_key(&id)
    }

    pub fn len(&self) -> usize {
        self.materials.len()
    }

    pub fn is_empty(&self) -> bool {
        self.materials.is_empty()
    }

    pub const fn fallback(&self) -> MaterialDef {
        self.fallback
    }

    pub fn set_fallback(&mut self, def: MaterialDef) {
        self.fallback = def;
    }

    pub const fn effects(&self) -> EffectMaterials {
        self.effects
    }

    pub fn set_effects(&mut self, effects: EffectMaterials) {
        self.effects = effects;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn palette_returns_registered_def_and_fallback_for_unknown() {
        let mut palette = MaterialPalette::new();
        let neon = MaterialDef {
            albedo: [0.04, 0.85, 1.0],
            emissive_rgb: [0.04, 0.92, 1.0],
            emissive_strength: 3.0,
            roughness: 0.35,
            specular: 0.5,
            shininess: 48.0,
            pattern: SurfacePattern::NeonTube,
            neon_white_mix: 0.42,
        };
        palette.register(3, neon);

        assert_eq!(palette.get(3), neon);
        assert!(palette.get(3).is_emissive());
        assert_eq!(palette.get(999), MaterialDef::fallback());
        assert!(!palette.get(999).is_emissive());
    }
}
