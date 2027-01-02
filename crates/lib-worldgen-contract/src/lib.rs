//! Pure shared Tier 3 / Tier 4 contract library for Chromaturm's procedural worldgen slices.
//!
//! Zero `core-*`, `slice-*`, or `app-*` dependencies by design:
//! - Strictly typed [`WorldSeed`], [`WorldChunkId`], [`StratumLayer`], compile-time
//!   [`BiomeId`] / [`BiomeKey`] (`define_biome_tag!`), and [`PrefabId`] / [`PrefabKey`]
//!   (`define_prefab_tag!`).
//! - Pure data [`BiomeSpec`] and [`RoomPrefabDesc`] descriptors.
//! - Tier 4 contract commands ([`SetWorldSeedCmd`], [`RegisterBiomeCmd`], [`UnregisterBiomeCmd`],
//!   [`RegisterPrefabCmd`], [`UnregisterPrefabCmd`], [`GenerateRegionCmd`], [`RevealFogCmd`],
//!   [`MarkChunkModifiedCmd`]) and events ([`ChunkGeneratedEvent`], [`FogRevealedEvent`]).
//! - Tier 3 `TypedStore` summary snapshots ([`WORLDGEN_STATUS_KEY`], [`chunk_metadata_key`]).

use chromaturm_slice_sdk::{ChunkCoord, TypedKey, fnv1a_64_pair};

/// Canonical Tier 3 `TypedStore` namespace owned by `slice-worldgen`.
pub const WORLDGEN_NAMESPACE: &str = "slice_worldgen";

/// Voxel edge length of a standard Chromaturm chunk (`32x32x32`).
pub const CHUNK_SIZE: i32 = 32;

/// Coarse 2.5D fog-of-war cell size in voxels (`4x4` in X/Y).
pub const FOG_CELL_SIZE: i32 = 4;

/// Maximum UTF-8 byte length permitted for canonical names, display names, and slice IDs.
pub const MAX_IDENTIFIER_LEN: usize = 512;

/// Maximum number of weighted prefab entries permitted on a single [`BiomeSpec`].
pub const MAX_BIOME_PREFAB_WEIGHTS: usize = 64;

/// Maximum number of voxel cells permitted in a single [`RoomPrefabDesc`].
pub const MAX_PREFAB_VOXELS: usize = 2048;

/// Maximum number of markers permitted in a single [`RoomPrefabDesc`].
pub const MAX_PREFAB_MARKERS: usize = 64;

/// Maximum side dimension (in voxels) for a single modular [`RoomPrefabDesc`].
pub const MAX_PREFAB_DIM: u8 = 24;

pub mod codec;
mod commands;
mod events;
mod mode;
mod prefab;
mod types;

pub use codec::ByteReader;
pub use commands::{
    GenerateRegionCmd, MarkChunkModifiedCmd, RegisterBiomeCmd, RegisterPrefabCmd, RevealFogCmd,
    RevealZoneCmd, SetWorldSeedCmd, UnregisterBiomeCmd, UnregisterPrefabCmd,
};
pub use events::{
    ChunkGeneratedEvent, ChunkWorldgenSnapshot, FogRevealedEvent, FogVisibilitySnapshot,
    HaloBufferSnapshot, HaloBufferUpdatedEvent, WorldgenSummarySnapshot,
};
pub use mode::{
    DEFAULT_ROOFTOP_LANDING_Y, DEFAULT_ROOFTOP_PAD_MATERIAL, DEFAULT_SUPERFLAT_STONE_MATERIAL,
    DEFAULT_SUPERFLAT_SURFACE_MATERIAL, DEFAULT_SUPERFLAT_SURFACE_Y, SetWorldGenModeCmd,
    WorldGenMode, WorldGenModeChangedEvent,
};
pub use prefab::{
    PrefabId, PrefabKey, PrefabMarker, PrefabMarkerKind, PrefabTag, PrefabVoxel, RoomPrefabDesc,
};
pub use types::{
    AmbientHazardKind, BiomeId, BiomeKey, BiomeSpec, BiomeTag, PrefabWeight, StratumLayer,
    WorldChunkId, WorldSeed, chunk_coord_for_voxel, chunk_origin_voxel,
};

/// Tier 3 summary key publishing overall [`WorldgenSummarySnapshot`] metrics.
pub const WORLDGEN_STATUS_KEY: TypedKey<WorldgenSummarySnapshot> =
    TypedKey::new(WORLDGEN_NAMESPACE, 1);

/// Tier 3 fog-of-war visibility snapshot key publishing explored 2.5D fog cells.
pub const WORLDGEN_FOG_VISIBILITY_KEY: TypedKey<FogVisibilitySnapshot> =
    TypedKey::new(WORLDGEN_NAMESPACE, 2);

/// Tier 3 1-room pre-generated halo buffer key publishing fogged-but-simulated frontier cells.
pub const WORLDGEN_HALO_BUFFER_KEY: TypedKey<HaloBufferSnapshot> =
    TypedKey::new(WORLDGEN_NAMESPACE, 3);

/// Returns the Tier 3 [`TypedKey`] publishing metadata for a generated chunk.
pub const fn chunk_metadata_key(chunk: ChunkCoord) -> TypedKey<ChunkWorldgenSnapshot> {
    let xy = ((chunk.x as u32 as u64) << 32) | (chunk.y as u32 as u64);
    let z = chunk.z as u32 as u64;
    // Ensure key ID never collides with low reserved summary keys (1..=16).
    let id = fnv1a_64_pair(xy, z) | 0x8000_0000_0000_0000;
    TypedKey::new(WORLDGEN_NAMESPACE, id)
}

#[cfg(test)]
mod tests;
