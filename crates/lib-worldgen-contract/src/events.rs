//! Tier 4 [`SliceContractEvent`] types and Tier 3 [`SchemaTyped`] snapshots published by `slice-worldgen`.

use chromaturm_slice_sdk::{
    ChunkCoord, CodecError, SchemaTyped, SliceContractEvent, VoxelPos, fnv1a_64_str,
};

use crate::codec::{
    ByteReader, write_chunk_coord, write_i32, write_u16, write_u32, write_u64, write_voxel_pos,
};
use crate::{BiomeId, FOG_CELL_SIZE, StratumLayer, WorldGenMode, WorldSeed};

/// Published on the Central Event Bus whenever `slice-worldgen` generates a chunk.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChunkGeneratedEvent {
    pub chunk: ChunkCoord,
    pub seed: WorldSeed,
    pub primary_biome_id: BiomeId,
    pub stratum: StratumLayer,
    pub voxels_written: u32,
    pub prefabs_stamped: u16,
}

impl SliceContractEvent for ChunkGeneratedEvent {
    const INTERFACE_ID: &'static str = "chromaturm:worldgen/chunk-generated@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:worldgen/chunk-generated@0.1.0|ChunkGeneratedEvent(chunk:i32x3,seed:u64,biome:u64,stratum:u8,voxels:u32,prefabs:u16)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(35);
        write_chunk_coord(&mut out, self.chunk);
        write_u64(&mut out, self.seed.as_u64());
        write_u64(&mut out, self.primary_biome_id.as_u64());
        out.push(self.stratum.as_u8());
        write_u32(&mut out, self.voxels_written);
        write_u16(&mut out, self.prefabs_stamped);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let chunk = r.read_chunk_coord()?;
        let seed = r.read_world_seed()?;
        let primary_biome_id = BiomeId::from_u64(r.read_u64()?);
        let stratum = StratumLayer::from_u8(r.read_u8()?)?;
        let voxels_written = r.read_u32()?;
        let prefabs_stamped = r.read_u16()?;
        r.finish()?;
        Ok(Self {
            chunk,
            seed,
            primary_biome_id,
            stratum,
            voxels_written,
            prefabs_stamped,
        })
    }
}

/// Published on the Central Event Bus when 2.5D fog-of-war reveals newly explored cells.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FogRevealedEvent {
    pub chunk: ChunkCoord,
    pub center: VoxelPos,
    pub newly_revealed_cells: u32,
    pub total_revealed_cells: u32,
    pub biome_id: BiomeId,
}

impl SliceContractEvent for FogRevealedEvent {
    const INTERFACE_ID: &'static str = "chromaturm:worldgen/fog-revealed@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:worldgen/fog-revealed@0.1.0|FogRevealedEvent(chunk:i32x3,center:i32x3,new:u32,total:u32,biome:u64)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(40);
        write_chunk_coord(&mut out, self.chunk);
        write_voxel_pos(&mut out, self.center);
        write_u32(&mut out, self.newly_revealed_cells);
        write_u32(&mut out, self.total_revealed_cells);
        write_u64(&mut out, self.biome_id.as_u64());
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let chunk = r.read_chunk_coord()?;
        let center = r.read_voxel_pos()?;
        let newly_revealed_cells = r.read_u32()?;
        let total_revealed_cells = r.read_u32()?;
        let biome_id = BiomeId::from_u64(r.read_u64()?);
        r.finish()?;
        Ok(Self {
            chunk,
            center,
            newly_revealed_cells,
            total_revealed_cells,
            biome_id,
        })
    }
}

/// Tier 3 `TypedStore` summary snapshot published at [`crate::WORLDGEN_STATUS_KEY`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct WorldgenSummarySnapshot {
    pub seed: WorldSeed,
    pub mode: WorldGenMode,
    pub registered_biomes: u32,
    pub registered_prefabs: u32,
    pub generated_chunks: u32,
    pub modified_chunks: u32,
    pub revealed_cells: u32,
}

impl SchemaTyped for WorldgenSummarySnapshot {
    const SCHEMA_NAME: &'static str =
        "chromaturm:worldgen/WorldgenSummarySnapshot@0.2.0(u64,u8,u32,u32,u32,u32,u32)";

    fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(29);
        write_u64(&mut out, self.seed.as_u64());
        out.push(self.mode.as_u8());
        write_u32(&mut out, self.registered_biomes);
        write_u32(&mut out, self.registered_prefabs);
        write_u32(&mut out, self.generated_chunks);
        write_u32(&mut out, self.modified_chunks);
        write_u32(&mut out, self.revealed_cells);
        out
    }

    fn decode(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let seed = r.read_world_seed()?;
        let mode = WorldGenMode::from_u8(r.read_u8()?)?;
        let registered_biomes = r.read_u32()?;
        let registered_prefabs = r.read_u32()?;
        let generated_chunks = r.read_u32()?;
        let modified_chunks = r.read_u32()?;
        let revealed_cells = r.read_u32()?;
        r.finish()?;
        Ok(Self {
            seed,
            mode,
            registered_biomes,
            registered_prefabs,
            generated_chunks,
            modified_chunks,
            revealed_cells,
        })
    }
}

/// Tier 3 `TypedStore` per-chunk metadata published at [`crate::chunk_metadata_key`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChunkWorldgenSnapshot {
    pub chunk: ChunkCoord,
    pub primary_biome_id: BiomeId,
    pub stratum: StratumLayer,
    pub modified: bool,
    pub revealed_cells: u32,
    pub prefabs_stamped: u16,
}

impl SchemaTyped for ChunkWorldgenSnapshot {
    const SCHEMA_NAME: &'static str =
        "chromaturm:worldgen/ChunkWorldgenSnapshot@0.1.0(i32x3,u64,u8,u8,u32,u16)";

    fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(28);
        write_chunk_coord(&mut out, self.chunk);
        write_u64(&mut out, self.primary_biome_id.as_u64());
        out.push(self.stratum.as_u8());
        out.push(u8::from(self.modified));
        write_u32(&mut out, self.revealed_cells);
        write_u16(&mut out, self.prefabs_stamped);
        out
    }

    fn decode(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let chunk = r.read_chunk_coord()?;
        let primary_biome_id = BiomeId::from_u64(r.read_u64()?);
        let stratum = StratumLayer::from_u8(r.read_u8()?)?;
        let modified = r.read_bool()?;
        let revealed_cells = r.read_u32()?;
        let prefabs_stamped = r.read_u16()?;
        r.finish()?;
        Ok(Self {
            chunk,
            primary_biome_id,
            stratum,
            modified,
            revealed_cells,
            prefabs_stamped,
        })
    }
}

/// Maximum revealed 2.5D fog cells serialized in a single [`FogVisibilitySnapshot`].
pub const MAX_FOG_VISIBILITY_CELLS: usize = 65_536;

/// Tier 3 `TypedStore` snapshot publishing all explored 2.5D fog-of-war macro cells
/// (`(x.div_euclid(FOG_CELL_SIZE), y.div_euclid(FOG_CELL_SIZE))`) at
/// [`crate::WORLDGEN_FOG_VISIBILITY_KEY`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FogVisibilitySnapshot {
    pub revealed_cells: Vec<(i32, i32)>,
}

impl FogVisibilitySnapshot {
    /// Returns `true` if `pos` falls inside an explored 2.5D fog-of-war macro cell.
    pub fn is_voxel_revealed(&self, pos: VoxelPos) -> bool {
        let target = (
            pos.x.div_euclid(FOG_CELL_SIZE),
            pos.y.div_euclid(FOG_CELL_SIZE),
        );
        self.revealed_cells.binary_search(&target).is_ok()
    }
}

impl SchemaTyped for FogVisibilitySnapshot {
    const SCHEMA_NAME: &'static str =
        "chromaturm:worldgen/FogVisibilitySnapshot@0.1.0(vec<(i32,i32)>)";

    fn encode(&self) -> Vec<u8> {
        let len = self.revealed_cells.len().min(MAX_FOG_VISIBILITY_CELLS);
        let mut out = Vec::with_capacity(4 + len * 8);
        write_u32(&mut out, u32::try_from(len).unwrap_or(0));
        for &(cx, cy) in self.revealed_cells.iter().take(len) {
            write_i32(&mut out, cx);
            write_i32(&mut out, cy);
        }
        out
    }

    fn decode(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let len = r.read_u32()? as usize;
        if len > MAX_FOG_VISIBILITY_CELLS {
            return Err(CodecError::InvalidValue(
                "FogVisibilitySnapshot cell count exceeds maximum",
            ));
        }
        let mut revealed_cells = Vec::with_capacity(len);
        for _ in 0..len {
            let cx = r.read_i32()?;
            let cy = r.read_i32()?;
            revealed_cells.push((cx, cy));
        }
        r.finish()?;
        revealed_cells.sort_unstable();
        revealed_cells.dedup();
        Ok(Self { revealed_cells })
    }
}

/// Published on the Central Event Bus whenever `slice-worldgen` expands the 1-room
/// pre-generated fogged halo buffer around newly revealed frontier cells.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HaloBufferUpdatedEvent {
    pub frontier_center: VoxelPos,
    pub newly_pregenerated_cells: u32,
    pub total_halo_cells: u32,
}

impl SliceContractEvent for HaloBufferUpdatedEvent {
    const INTERFACE_ID: &'static str = "chromaturm:worldgen/halo-buffer-updated@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:worldgen/halo-buffer-updated@0.1.0|HaloBufferUpdatedEvent(center:i32x3,new:u32,total:u32)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(20);
        write_voxel_pos(&mut out, self.frontier_center);
        write_u32(&mut out, self.newly_pregenerated_cells);
        write_u32(&mut out, self.total_halo_cells);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let frontier_center = r.read_voxel_pos()?;
        let newly_pregenerated_cells = r.read_u32()?;
        let total_halo_cells = r.read_u32()?;
        r.finish()?;
        Ok(Self {
            frontier_center,
            newly_pregenerated_cells,
            total_halo_cells,
        })
    }
}

/// Tier 3 `TypedStore` snapshot publishing all 1-room pre-generated halo cells immediately
/// surrounding the explored frontier (shrouded in fog visually, active at full-fidelity sim).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HaloBufferSnapshot {
    pub halo_cells: Vec<(i32, i32)>,
}

impl HaloBufferSnapshot {
    /// Returns `true` if `pos` falls inside the pre-generated (still fogged) 1-room halo.
    pub fn is_voxel_in_halo(&self, pos: VoxelPos) -> bool {
        let target = (
            pos.x.div_euclid(FOG_CELL_SIZE),
            pos.y.div_euclid(FOG_CELL_SIZE),
        );
        self.halo_cells.binary_search(&target).is_ok()
    }

    /// Returns `true` if `pos` is either visually revealed OR inside the 1-room halo buffer.
    pub fn is_voxel_active_sim(&self, pos: VoxelPos, fog: &FogVisibilitySnapshot) -> bool {
        fog.is_voxel_revealed(pos) || self.is_voxel_in_halo(pos)
    }
}

impl SchemaTyped for HaloBufferSnapshot {
    const SCHEMA_NAME: &'static str =
        "chromaturm:worldgen/HaloBufferSnapshot@0.1.0(vec<(i32,i32)>)";

    fn encode(&self) -> Vec<u8> {
        let len = self.halo_cells.len().min(MAX_FOG_VISIBILITY_CELLS);
        let mut out = Vec::with_capacity(4 + len * 8);
        write_u32(&mut out, u32::try_from(len).unwrap_or(0));
        for &(cx, cy) in self.halo_cells.iter().take(len) {
            write_i32(&mut out, cx);
            write_i32(&mut out, cy);
        }
        out
    }

    fn decode(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let len = r.read_u32()? as usize;
        if len > MAX_FOG_VISIBILITY_CELLS {
            return Err(CodecError::InvalidValue(
                "HaloBufferSnapshot cell count exceeds maximum",
            ));
        }
        let mut halo_cells = Vec::with_capacity(len);
        for _ in 0..len {
            let cx = r.read_i32()?;
            let cy = r.read_i32()?;
            halo_cells.push((cx, cy));
        }
        r.finish()?;
        halo_cells.sort_unstable();
        halo_cells.dedup();
        Ok(Self { halo_cells })
    }
}
