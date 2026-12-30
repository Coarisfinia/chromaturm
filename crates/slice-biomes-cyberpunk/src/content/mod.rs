//! Strictly typed cyberpunk biomes across all 5 vertical strata + horizontal districts,
//! and 5 modular stylized-voxel room prefabs with back-wall windows and open doorways.

use chromaturm_slice_sdk::VoxelMaterialId;

mod biomes;
mod prefabs;

// Shared palette material IDs matching `slice-voxel-build`:
pub(crate) const MAT_CONCRETE: VoxelMaterialId = 1;
pub(crate) const MAT_CATWALK: VoxelMaterialId = 2;
pub(crate) const MAT_CYAN: VoxelMaterialId = 3;
pub(crate) const MAT_MAGENTA: VoxelMaterialId = 4;
pub(crate) const MAT_CHROME: VoxelMaterialId = 5;
pub(crate) const MAT_AMBER: VoxelMaterialId = 6;

pub use biomes::{
    CORP_DISTRICT_STREET, GEOTHERMAL_DARKNET_CORE, SKYLINE_PENTHOUSE, SKYLINE_SPIRE,
    SLUM_SPRAWL_STREET, SUNKEN_OLD_CITY_RUINS, SUNKEN_SERVER_VAULT, UNDERCITY_FLOODED_CISTERN,
    UNDERCITY_SERVICE_TUNNELS, cyberpunk_biomes,
};
pub use prefabs::{
    PREFAB_MAINTENANCE_SHAFT, PREFAB_RIPPERDOC_CLINIC, PREFAB_STREET_STOREFRONT,
    PREFAB_SUNKEN_SERVER_VAULT, PREFAB_UNDERCITY_SUBWAY, cyberpunk_prefabs,
};
