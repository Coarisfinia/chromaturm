//! Persistent state and deterministic binary snapshot codec for `slice-worldgen`.

use std::collections::{BTreeMap, BTreeSet};

use chromaturm_slice_sdk::{
    ChunkCoord, CodecError, SliceError, Snapshot, VoxelMaterialId, VoxelPos,
};
use lib_worldgen_contract::codec::{
    ByteReader, write_chunk_coord, write_i32, write_u16, write_u32, write_u64,
};
use lib_worldgen_contract::{
    BiomeId, BiomeSpec, DEFAULT_SUPERFLAT_STONE_MATERIAL, DEFAULT_SUPERFLAT_SURFACE_MATERIAL,
    DEFAULT_SUPERFLAT_SURFACE_Y, FOG_CELL_SIZE, PrefabId, RoomPrefabDesc, StratumLayer,
    WorldGenMode, WorldSeed,
};

pub const SNAPSHOT_VERSION: u32 = 2;
const LEGACY_SNAPSHOT_VERSION_V1: u32 = 1;
const MAX_SNAPSHOT_BIOMES: usize = 512;
const MAX_SNAPSHOT_PREFABS: usize = 512;
const MAX_SNAPSHOT_CHUNKS: usize = 65_536;
const MAX_SNAPSHOT_FOG_CELLS: usize = 262_144;

/// Coarse 2.5D fog-of-war cell coordinate (`x / FOG_CELL_SIZE`, `y / FOG_CELL_SIZE`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FogCellCoord {
    pub cell_x: i32,
    pub cell_y: i32,
}

impl FogCellCoord {
    pub const fn from_voxel(pos: VoxelPos) -> Self {
        Self {
            cell_x: pos.x.div_euclid(FOG_CELL_SIZE),
            cell_y: pos.y.div_euclid(FOG_CELL_SIZE),
        }
    }

    pub const fn chunk_xy(self) -> (i32, i32) {
        let vx = self.cell_x.saturating_mul(FOG_CELL_SIZE);
        let vy = self.cell_y.saturating_mul(FOG_CELL_SIZE);
        (vx.div_euclid(32), vy.div_euclid(32))
    }
}

/// Authoritative record of a procedurally generated chunk.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GeneratedChunkRecord {
    pub primary_biome_id: BiomeId,
    pub stratum: StratumLayer,
    pub voxels_written: u32,
    pub prefabs_stamped: u16,
}

/// Complete authoritative state owned by [`crate::WorldgenSlice`].
#[derive(Debug, Clone)]
pub struct WorldgenState {
    pub seed: WorldSeed,
    pub mode: WorldGenMode,
    pub surface_y: i32,
    pub surface_material: VoxelMaterialId,
    pub subsurface_material: VoxelMaterialId,
    /// When `true` (after an Exodus world transition), air voxels (`0`) are explicitly written
    /// so previous-world solid blocks do not float in the new world's open sky/clearance.
    pub force_clear_air: bool,
    pub biomes: BTreeMap<BiomeId, BiomeSpec>,
    pub prefabs: BTreeMap<PrefabId, RoomPrefabDesc>,
    pub generated_chunks: BTreeMap<ChunkCoord, GeneratedChunkRecord>,
    /// Lazy modified-chunk set: unmodified chunks can be regenerated deterministically from `seed`.
    pub modified_chunks: BTreeSet<ChunkCoord>,
    /// Explored 2.5D fog-of-war macro cells.
    pub revealed_fog_cells: BTreeSet<FogCellCoord>,
    /// Pre-generated 1-room halo cells surrounding the explored frontier (fogged visually,
    /// active at full-fidelity simulation so neighboring-room NPCs can patrol & open doors).
    pub halo_fog_cells: BTreeSet<FogCellCoord>,
    /// Voxel positions written by `slice-worldgen` itself so self-emitted `VoxelChanged` events
    /// do not falsely mark fresh generated chunks as player-modified.
    pub suppress_self_voxel_events: BTreeSet<VoxelPos>,
    pub last_suppress_tick: Option<u64>,
    pub dirty_summary: bool,
    pub dirty_chunks: BTreeSet<ChunkCoord>,
}

impl WorldgenState {
    pub fn new(seed: WorldSeed) -> Self {
        Self {
            seed,
            mode: WorldGenMode::CyberpunkCity,
            surface_y: DEFAULT_SUPERFLAT_SURFACE_Y,
            surface_material: DEFAULT_SUPERFLAT_SURFACE_MATERIAL,
            subsurface_material: DEFAULT_SUPERFLAT_STONE_MATERIAL,
            force_clear_air: false,
            biomes: BTreeMap::new(),
            prefabs: BTreeMap::new(),
            generated_chunks: BTreeMap::new(),
            modified_chunks: BTreeSet::new(),
            revealed_fog_cells: BTreeSet::new(),
            halo_fog_cells: BTreeSet::new(),
            suppress_self_voxel_events: BTreeSet::new(),
            last_suppress_tick: None,
            dirty_summary: true,
            dirty_chunks: BTreeSet::new(),
        }
    }

    pub fn revealed_cells_in_chunk(&self, chunk: ChunkCoord) -> u32 {
        self.revealed_fog_cells
            .iter()
            .filter(|cell| cell.chunk_xy() == (chunk.x, chunk.y))
            .count() as u32
    }

    pub fn encode_snapshot(&self) -> Result<Snapshot, SliceError> {
        let mut out = Vec::new();
        write_u64(&mut out, self.seed.as_u64());

        let biome_count = u32::try_from(self.biomes.len())
            .map_err(|_| SliceError::new("too many biomes for snapshot"))?;
        write_u32(&mut out, biome_count);
        for spec in self.biomes.values() {
            spec.encode_bytes(&mut out);
        }

        let prefab_count = u32::try_from(self.prefabs.len())
            .map_err(|_| SliceError::new("too many prefabs for snapshot"))?;
        write_u32(&mut out, prefab_count);
        for prefab in self.prefabs.values() {
            prefab.encode_bytes(&mut out);
        }

        let gen_count = u32::try_from(self.generated_chunks.len())
            .map_err(|_| SliceError::new("too many generated chunks for snapshot"))?;
        write_u32(&mut out, gen_count);
        for (&chunk, rec) in &self.generated_chunks {
            write_chunk_coord(&mut out, chunk);
            write_u64(&mut out, rec.primary_biome_id.as_u64());
            out.push(rec.stratum.as_u8());
            write_u32(&mut out, rec.voxels_written);
            write_u16(&mut out, rec.prefabs_stamped);
        }

        let mod_count = u32::try_from(self.modified_chunks.len())
            .map_err(|_| SliceError::new("too many modified chunks for snapshot"))?;
        write_u32(&mut out, mod_count);
        for &chunk in &self.modified_chunks {
            write_chunk_coord(&mut out, chunk);
        }

        let fog_count = u32::try_from(self.revealed_fog_cells.len())
            .map_err(|_| SliceError::new("too many revealed fog cells for snapshot"))?;
        write_u32(&mut out, fog_count);
        for cell in &self.revealed_fog_cells {
            write_i32(&mut out, cell.cell_x);
            write_i32(&mut out, cell.cell_y);
        }

        out.push(self.mode.as_u8());
        write_i32(&mut out, self.surface_y);
        write_u16(&mut out, self.surface_material);
        write_u16(&mut out, self.subsurface_material);

        Ok(Snapshot::new(SNAPSHOT_VERSION, out))
    }

    pub fn decode_snapshot(&mut self, snapshot: Snapshot) -> Result<(), SliceError> {
        if snapshot.schema_version != SNAPSHOT_VERSION
            && snapshot.schema_version != LEGACY_SNAPSHOT_VERSION_V1
        {
            return Err(SliceError::new(format!(
                "unsupported slice-worldgen snapshot version {}",
                snapshot.schema_version
            )));
        }
        decode_payload(&snapshot.payload, snapshot.schema_version).map(|restored| *self = restored)
    }
}

fn decode_payload(bytes: &[u8], version: u32) -> Result<WorldgenState, SliceError> {
    let map_err = |e: CodecError| SliceError::new(format!("corrupt slice-worldgen snapshot: {e}"));
    let mut r = ByteReader::new(bytes);

    let seed = r.read_world_seed().map_err(map_err)?;
    let mut state = WorldgenState::new(seed);

    let biome_count = r.read_u32().map_err(map_err)? as usize;
    if biome_count > MAX_SNAPSHOT_BIOMES {
        return Err(SliceError::new("snapshot biome count exceeds limit"));
    }
    for _ in 0..biome_count {
        let spec = BiomeSpec::decode_from(&mut r).map_err(map_err)?;
        state.biomes.insert(spec.biome_id, spec);
    }

    let prefab_count = r.read_u32().map_err(map_err)? as usize;
    if prefab_count > MAX_SNAPSHOT_PREFABS {
        return Err(SliceError::new("snapshot prefab count exceeds limit"));
    }
    for _ in 0..prefab_count {
        let prefab = RoomPrefabDesc::decode_from(&mut r).map_err(map_err)?;
        state.prefabs.insert(prefab.prefab_id, prefab);
    }

    let gen_count = r.read_u32().map_err(map_err)? as usize;
    if gen_count > MAX_SNAPSHOT_CHUNKS {
        return Err(SliceError::new(
            "snapshot generated chunk count exceeds limit",
        ));
    }
    for _ in 0..gen_count {
        let chunk = r.read_chunk_coord().map_err(map_err)?;
        let primary_biome_id = BiomeId::from_u64(r.read_u64().map_err(map_err)?);
        let stratum = StratumLayer::from_u8(r.read_u8().map_err(map_err)?).map_err(map_err)?;
        let voxels_written = r.read_u32().map_err(map_err)?;
        let prefabs_stamped = r.read_u16().map_err(map_err)?;
        state.generated_chunks.insert(
            chunk,
            GeneratedChunkRecord {
                primary_biome_id,
                stratum,
                voxels_written,
                prefabs_stamped,
            },
        );
        state.dirty_chunks.insert(chunk);
    }

    let mod_count = r.read_u32().map_err(map_err)? as usize;
    if mod_count > MAX_SNAPSHOT_CHUNKS {
        return Err(SliceError::new(
            "snapshot modified chunk count exceeds limit",
        ));
    }
    for _ in 0..mod_count {
        let chunk = r.read_chunk_coord().map_err(map_err)?;
        state.modified_chunks.insert(chunk);
        state.dirty_chunks.insert(chunk);
    }

    let fog_count = r.read_u32().map_err(map_err)? as usize;
    if fog_count > MAX_SNAPSHOT_FOG_CELLS {
        return Err(SliceError::new("snapshot fog cell count exceeds limit"));
    }
    for _ in 0..fog_count {
        let cell_x = r.read_i32().map_err(map_err)?;
        let cell_y = r.read_i32().map_err(map_err)?;
        state
            .revealed_fog_cells
            .insert(FogCellCoord { cell_x, cell_y });
    }
    state.rebuild_halo_from_revealed();

    if version >= SNAPSHOT_VERSION {
        state.mode = WorldGenMode::from_u8(r.read_u8().map_err(map_err)?).map_err(map_err)?;
        state.surface_y = r.read_i32().map_err(map_err)?;
        state.surface_material = r.read_u16().map_err(map_err)?;
        state.subsurface_material = r.read_u16().map_err(map_err)?;
    }

    r.finish().map_err(map_err)?;
    state.dirty_summary = true;
    Ok(state)
}

/// Horizontal 1-room halo radius in fog macro cells (`2 * 4 = 8` voxels = 1 room width).
pub const HALO_RADIUS_CELLS_X: i32 = 2;

/// Vertical 1-story halo radius in fog macro cells (`1 * 4 = 4` voxels = 1 story height).
pub const HALO_RADIUS_CELLS_Y: i32 = 1;

impl WorldgenState {
    /// Recomputes the 1-room pre-generated fogged halo buffer from all revealed cells.
    pub fn rebuild_halo_from_revealed(&mut self) {
        self.halo_fog_cells.clear();
        for &cell in &self.revealed_fog_cells {
            for dy in -HALO_RADIUS_CELLS_Y..=HALO_RADIUS_CELLS_Y {
                for dx in -HALO_RADIUS_CELLS_X..=HALO_RADIUS_CELLS_X {
                    let neighbor = FogCellCoord {
                        cell_x: cell.cell_x.saturating_add(dx),
                        cell_y: cell.cell_y.saturating_add(dy),
                    };
                    if !self.revealed_fog_cells.contains(&neighbor) {
                        self.halo_fog_cells.insert(neighbor);
                    }
                }
            }
        }
    }
}
