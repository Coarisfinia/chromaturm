//! Shared render slot IDs for palettes, prefabs and scenario commands.
use crate::MaterialId;
pub const MAT_NEON_CONCRETE: MaterialId = 1;
pub const MAT_CATWALK_GRATE: MaterialId = 2;
pub const MAT_NEON_CYAN: MaterialId = 3;
pub const MAT_NEON_MAGENTA: MaterialId = 4;
pub const MAT_CHROME_STEEL: MaterialId = 5;
pub const MAT_NEON_AMBER: MaterialId = 6;
pub const MAT_ACID_GREEN: MaterialId = 9;
pub const MAT_ACID_RAIN_STREAK: MaterialId = 10;
pub const MAT_ACRYLIC_GLASS: MaterialId = 11;
pub const MAT_MAG_RAIL_GLOW: MaterialId = 12;
pub const MAT_FREIGHT_HAZARD: MaterialId = 13;
pub const MAT_DOOR_BULKHEAD: MaterialId = 40;
pub const MAT_DOOR_LOCKED_GLOW: MaterialId = 41;
pub const MAT_DOOR_OPEN_GLOW: MaterialId = 42;

pub const MAT_NEON_RED: MaterialId = 7;
pub const MAT_SPARK_WHITE: MaterialId = 8;

/// Solid walk barriers with open sight lines and projectile gaps.
pub const MAT_RUIN_GAP: MaterialId = 43;
pub const MAT_SHATTERED_SLAT: MaterialId = 44;
pub const MAT_BROKEN_GRATE: MaterialId = 45;
pub fn permeable(material: MaterialId) -> bool {
    matches!(
        material,
        MAT_ACRYLIC_GLASS | MAT_RUIN_GAP | MAT_SHATTERED_SLAT | MAT_BROKEN_GRATE
    )
}
