//! Pure, zero-dependency visual & rendering descriptors for Chromaturm.
//!
//! Shared across both `core-*` (engine/shell) and `slice-*` (gameplay slices)
//! so the Thin Wrapper renderer stays 100% data-driven with zero compile-time
//! imports of any concrete `slice-*` crate.
//!
//! Strictly adheres to Chromaturm's simple-voxel-shapes rule: prefabs describe
//! assemblies of axis-aligned blocky voxel boxes only.

pub mod material;
pub mod prefab;
pub mod weather;

pub use material::{EffectMaterials, MaterialDef, MaterialId, MaterialPalette, SurfacePattern};
pub use prefab::{
    BoxMaterial, ExpressionVisorTable, ExpressionVisual, LightColorSource, PrefabLightSpec,
    VisorStyle, VoxelBoxSpec, VoxelPrefab, VoxelPrefabRegistry,
};
pub use weather::{
    WEATHER_VISUAL_KEY_ID, WEATHER_VISUAL_KEY_NAMESPACE, WeatherVisualPhase, WeatherVisualState,
};
