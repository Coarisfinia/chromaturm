//! Data-driven voxel material definitions and palettes.

use std::collections::BTreeMap;

/// Numeric voxel material palette index (`0` = empty/air).
pub type MaterialId = u16;

/// Procedural surface shading pattern applied by the voxel renderer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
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
}

/// Complete surface appearance descriptor for a single voxel [`MaterialId`].
#[derive(Debug, Clone, Copy, PartialEq)]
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
            SurfacePattern::AcrylicGlass | SurfacePattern::FogShroud
        )
    }
}

impl Default for MaterialDef {
    fn default() -> Self {
        Self::fallback()
    }
}

/// Semantic material ID bindings used by the renderer for procedural VFX (sparks & rain).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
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
#[derive(Debug, Clone, PartialEq)]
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
