//! Tier 4 [`SliceContractCommand`] types routed to `slice-worldgen`.

use chromaturm_slice_sdk::{ChunkCoord, CodecError, SliceContractCommand, VoxelPos, fnv1a_64_str};

use crate::codec::{
    ByteReader, write_chunk_coord, write_str, write_u16, write_u64, write_voxel_pos,
};
use crate::{
    BiomeId, BiomeKey, BiomeSpec, BiomeTag, CHUNK_SIZE, PrefabId, PrefabKey, PrefabTag,
    RoomPrefabDesc, WorldSeed, chunk_origin_voxel,
};

/// Updates the active deterministic [`WorldSeed`] used by `slice-worldgen`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SetWorldSeedCmd {
    pub seed: WorldSeed,
}

impl SetWorldSeedCmd {
    pub const fn new(seed: WorldSeed) -> Self {
        Self { seed }
    }
}

impl SliceContractCommand for SetWorldSeedCmd {
    const INTERFACE_ID: &'static str = "chromaturm:worldgen/set-seed@0.1.0";
    const SCHEMA_HASH: u64 =
        fnv1a_64_str("chromaturm:worldgen/set-seed@0.1.0|SetWorldSeedCmd(seed:u64)");

    fn encode_contract(&self) -> Vec<u8> {
        self.seed.as_u64().to_le_bytes().to_vec()
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let seed = r.read_world_seed()?;
        r.finish()?;
        Ok(Self { seed })
    }
}

/// Registers (or updates) a [`BiomeSpec`] with `slice-worldgen`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegisterBiomeCmd {
    pub spec: BiomeSpec,
}

impl RegisterBiomeCmd {
    pub fn new(spec: BiomeSpec) -> Self {
        Self { spec }
    }
}

impl SliceContractCommand for RegisterBiomeCmd {
    const INTERFACE_ID: &'static str = "chromaturm:worldgen/register-biome@0.1.0";
    const SCHEMA_HASH: u64 =
        fnv1a_64_str("chromaturm:worldgen/register-biome@0.1.0|RegisterBiomeCmd(BiomeSpec:v1)");

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::new();
        self.spec.encode_bytes(&mut out);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let spec = BiomeSpec::decode_from(&mut r)?;
        r.finish()?;
        Ok(Self { spec })
    }
}

/// Unregisters a previously registered biome owned by `owner_slice`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnregisterBiomeCmd {
    pub biome_id: BiomeId,
    pub owner_slice: String,
}

impl UnregisterBiomeCmd {
    pub fn for_key<B: BiomeTag>(key: BiomeKey<B>, owner_slice: impl Into<String>) -> Self {
        Self {
            biome_id: key.id(),
            owner_slice: owner_slice.into(),
        }
    }
}

impl SliceContractCommand for UnregisterBiomeCmd {
    const INTERFACE_ID: &'static str = "chromaturm:worldgen/unregister-biome@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:worldgen/unregister-biome@0.1.0|UnregisterBiomeCmd(biome_id:u64,owner:str)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::new();
        write_u64(&mut out, self.biome_id.as_u64());
        write_str(&mut out, &self.owner_slice);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let biome_id = r.read_biome_id()?;
        let owner_slice = r.read_non_empty_str()?;
        r.finish()?;
        Ok(Self {
            biome_id,
            owner_slice,
        })
    }
}

/// Registers (or updates) a modular [`RoomPrefabDesc`] with `slice-worldgen`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegisterPrefabCmd {
    pub prefab: RoomPrefabDesc,
}

impl RegisterPrefabCmd {
    pub fn new(prefab: RoomPrefabDesc) -> Self {
        Self { prefab }
    }
}

impl SliceContractCommand for RegisterPrefabCmd {
    const INTERFACE_ID: &'static str = "chromaturm:worldgen/register-prefab@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:worldgen/register-prefab@0.1.0|RegisterPrefabCmd(RoomPrefabDesc:v1)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::new();
        self.prefab.encode_bytes(&mut out);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let prefab = RoomPrefabDesc::decode_from(&mut r)?;
        r.finish()?;
        Ok(Self { prefab })
    }
}

/// Unregisters a previously registered modular room prefab owned by `owner_slice`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnregisterPrefabCmd {
    pub prefab_id: PrefabId,
    pub owner_slice: String,
}

impl UnregisterPrefabCmd {
    pub fn for_key<P: PrefabTag>(key: PrefabKey<P>, owner_slice: impl Into<String>) -> Self {
        Self {
            prefab_id: key.id(),
            owner_slice: owner_slice.into(),
        }
    }
}

impl SliceContractCommand for UnregisterPrefabCmd {
    const INTERFACE_ID: &'static str = "chromaturm:worldgen/unregister-prefab@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:worldgen/unregister-prefab@0.1.0|UnregisterPrefabCmd(prefab_id:u64,owner:str)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::new();
        write_u64(&mut out, self.prefab_id.as_u64());
        write_str(&mut out, &self.owner_slice);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let prefab_id = r.read_prefab_id()?;
        let owner_slice = r.read_non_empty_str()?;
        r.finish()?;
        Ok(Self {
            prefab_id,
            owner_slice,
        })
    }
}

/// Requests deterministic procedural generation of an inclusive voxel region `[min_pos, max_pos]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GenerateRegionCmd {
    pub min_pos: VoxelPos,
    pub max_pos: VoxelPos,
    /// When `false`, chunks already generated are skipped; when `true`, unmodified chunks may be regenerated.
    pub force_regenerate: bool,
}

impl GenerateRegionCmd {
    pub const fn new(min_pos: VoxelPos, max_pos: VoxelPos) -> Self {
        Self {
            min_pos,
            max_pos,
            force_regenerate: false,
        }
    }

    /// Generates an entire `32x32x32` chunk at `chunk` (capped to a 2.5D depth band `z_min..=z_max`).
    pub const fn for_chunk_band(chunk: ChunkCoord, z_min: i32, z_max: i32) -> Self {
        let origin = chunk_origin_voxel(chunk);
        Self {
            min_pos: VoxelPos::new(origin.x, origin.y, z_min),
            max_pos: VoxelPos::new(origin.x + CHUNK_SIZE - 1, origin.y + CHUNK_SIZE - 1, z_max),
            force_regenerate: false,
        }
    }

    pub const fn with_force_regenerate(mut self, force: bool) -> Self {
        self.force_regenerate = force;
        self
    }
}

impl SliceContractCommand for GenerateRegionCmd {
    const INTERFACE_ID: &'static str = "chromaturm:worldgen/generate-region@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:worldgen/generate-region@0.1.0|GenerateRegionCmd(min:i32x3,max:i32x3,force:u8)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(25);
        write_voxel_pos(&mut out, self.min_pos);
        write_voxel_pos(&mut out, self.max_pos);
        out.push(u8::from(self.force_regenerate));
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let min_pos = r.read_voxel_pos()?;
        let max_pos = r.read_voxel_pos()?;
        let force_regenerate = r.read_bool()?;
        r.finish()?;
        if min_pos.x > max_pos.x || min_pos.y > max_pos.y || min_pos.z > max_pos.z {
            return Err(CodecError::InvalidValue(
                "GenerateRegionCmd min_pos must be <= max_pos on all axes",
            ));
        }
        Ok(Self {
            min_pos,
            max_pos,
            force_regenerate,
        })
    }
}

/// Reveals 2.5D fog-of-war cells within `radius` voxels of `center`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RevealFogCmd {
    pub center: VoxelPos,
    pub radius: u16,
}

impl RevealFogCmd {
    pub const fn new(center: VoxelPos, radius: u16) -> Self {
        Self { center, radius }
    }
}

impl SliceContractCommand for RevealFogCmd {
    const INTERFACE_ID: &'static str = "chromaturm:worldgen/reveal-fog@0.1.0";
    const SCHEMA_HASH: u64 =
        fnv1a_64_str("chromaturm:worldgen/reveal-fog@0.1.0|RevealFogCmd(center:i32x3,radius:u16)");

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(14);
        write_voxel_pos(&mut out, self.center);
        write_u16(&mut out, self.radius);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let center = r.read_voxel_pos()?;
        let radius = r.read_u16()?;
        r.finish()?;
        Ok(Self { center, radius })
    }
}

/// Reveals all 2.5D fog-of-war macro cells intersecting the inclusive voxel bounds `[min_pos, max_pos]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RevealZoneCmd {
    pub min_pos: VoxelPos,
    pub max_pos: VoxelPos,
}

impl RevealZoneCmd {
    pub const fn new(min_pos: VoxelPos, max_pos: VoxelPos) -> Self {
        Self { min_pos, max_pos }
    }
}

impl SliceContractCommand for RevealZoneCmd {
    const INTERFACE_ID: &'static str = "chromaturm:worldgen/reveal-zone@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:worldgen/reveal-zone@0.1.0|RevealZoneCmd(min_pos:i32x3,max_pos:i32x3)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(24);
        write_voxel_pos(&mut out, self.min_pos);
        write_voxel_pos(&mut out, self.max_pos);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let min_pos = r.read_voxel_pos()?;
        let max_pos = r.read_voxel_pos()?;
        r.finish()?;
        if min_pos.x > max_pos.x || min_pos.y > max_pos.y || min_pos.z > max_pos.z {
            return Err(CodecError::InvalidValue(
                "RevealZoneCmd min_pos must be <= max_pos on all axes",
            ));
        }
        Ok(Self { min_pos, max_pos })
    }
}

/// Explicitly marks `chunk` as player-modified so lazy save compaction retains its deltas.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MarkChunkModifiedCmd {
    pub chunk: ChunkCoord,
}

impl MarkChunkModifiedCmd {
    pub const fn new(chunk: ChunkCoord) -> Self {
        Self { chunk }
    }
}

impl SliceContractCommand for MarkChunkModifiedCmd {
    const INTERFACE_ID: &'static str = "chromaturm:worldgen/mark-chunk-modified@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:worldgen/mark-chunk-modified@0.1.0|MarkChunkModifiedCmd(chunk:i32x3)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(12);
        write_chunk_coord(&mut out, self.chunk);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let chunk = r.read_chunk_coord()?;
        r.finish()?;
        Ok(Self { chunk })
    }
}
