//! Lossless cross-world Shuttle Manifest serialization (`#67` Ascension / Exodus).
//!
//! Preserves full pawn roster, 42-part anatomy (`#18`), inventory & shrunk pocket furniture /
//! vending machines (`#34`), and `#31` provenance ledger across world transitions
//! (`DifferentCity` and `DifferentPlanet`).

use chromaturm_slice_sdk::{CodecError, EntityId, SchemaTyped, VoxelPos};
use lib_factions_contract::FactionBaseId;
use lib_worldgen_contract::WorldSeed;

use crate::codec::{
    ByteReader, MAX_LIST_LEN, write_entity, write_f32, write_opt_entity, write_str, write_str_list,
    write_u32, write_u64, write_voxel_pos,
};
use crate::types::{ExodusDestination, ShuttleId};

/// Maximum anatomy part records serialized per boarded pawn (`#18` has 42 parts; cap at 64).
pub const MAX_SHUTTLE_ANATOMY_PARTS: usize = 64;

/// Maximum pocket/inventory cargo entries serialized per boarded pawn.
pub const MAX_SHUTTLE_CARGO_PER_PAWN: usize = 64;

/// Maximum provenance lines serialized per boarded pawn.
pub const MAX_SHUTTLE_PROVENANCE_LINES: usize = 32;

/// Maximum boarded pawns serialized in a single [`ShuttleManifestSnapshot`].
pub const MAX_SHUTTLE_PAWNS: usize = 32;

/// Preserved state of one anatomical body part (`#18`) inside a shuttle manifest.
#[derive(Debug, Clone, PartialEq)]
pub struct ShuttleAnatomyPartState {
    pub part_id: u8,
    pub hp: f32,
    pub max_hp: f32,
    pub cyber_tag: String,
}

impl ShuttleAnatomyPartState {
    pub fn encode_into(&self, out: &mut Vec<u8>) {
        out.push(self.part_id);
        write_f32(out, self.hp);
        write_f32(out, self.max_hp);
        write_str(out, &self.cyber_tag);
    }

    pub fn decode_from(r: &mut ByteReader<'_>) -> Result<Self, CodecError> {
        Ok(Self {
            part_id: r.read_u8()?,
            hp: r.read_f32()?,
            max_hp: r.read_f32()?,
            cyber_tag: r.read_str()?,
        })
    }
}

/// Preserved inventory item or shrunk furniture/vending machine (`#34`) carried in a pawn's pockets.
#[derive(Debug, Clone, PartialEq)]
pub struct ShuttleCargoEntry {
    pub item_id: EntityId,
    pub label: String,
    pub is_shrunk: bool,
    pub shrink_factor: f32,
    pub mass_kg: f32,
    pub tags: Vec<String>,
}

impl ShuttleCargoEntry {
    pub fn encode_into(&self, out: &mut Vec<u8>) {
        write_entity(out, self.item_id);
        write_str(out, &self.label);
        out.push(u8::from(self.is_shrunk));
        write_f32(out, self.shrink_factor);
        write_f32(out, self.mass_kg);
        write_str_list(out, &self.tags, MAX_LIST_LEN);
    }

    pub fn decode_from(r: &mut ByteReader<'_>) -> Result<Self, CodecError> {
        Ok(Self {
            item_id: r.read_entity()?,
            label: r.read_str()?,
            is_shrunk: r.read_bool()?,
            shrink_factor: r.read_f32()?,
            mass_kg: r.read_f32()?,
            tags: r.read_str_list(MAX_LIST_LEN)?,
        })
    }
}

/// Lossless serialized snapshot of one pawn boarding a Corp Sky-Liner / Orbital Shuttle.
#[derive(Debug, Clone, PartialEq)]
pub struct ShuttlePawnManifest {
    pub pawn_id: EntityId,
    pub display_name: String,
    pub origin_batch_tag: String,
    pub faceplate_firmware_tag: String,
    pub open_faceplate: bool,
    pub bandwidth: f32,
    pub tempo: f32,
    pub stability: f32,
    pub anatomy_parts: Vec<ShuttleAnatomyPartState>,
    pub pocket_cargo: Vec<ShuttleCargoEntry>,
    pub provenance_lines: Vec<String>,
}

impl ShuttlePawnManifest {
    pub fn encode_into(&self, out: &mut Vec<u8>) {
        write_entity(out, self.pawn_id);
        write_str(out, &self.display_name);
        write_str(out, &self.origin_batch_tag);
        write_str(out, &self.faceplate_firmware_tag);
        out.push(u8::from(self.open_faceplate));
        write_f32(out, self.bandwidth);
        write_f32(out, self.tempo);
        write_f32(out, self.stability);

        let part_count = self.anatomy_parts.len().min(MAX_SHUTTLE_ANATOMY_PARTS);
        write_u32(out, part_count as u32);
        for part in self.anatomy_parts.iter().take(part_count) {
            part.encode_into(out);
        }

        let cargo_count = self.pocket_cargo.len().min(MAX_SHUTTLE_CARGO_PER_PAWN);
        write_u32(out, cargo_count as u32);
        for item in self.pocket_cargo.iter().take(cargo_count) {
            item.encode_into(out);
        }

        write_str_list(out, &self.provenance_lines, MAX_SHUTTLE_PROVENANCE_LINES);
    }

    pub fn decode_from(r: &mut ByteReader<'_>) -> Result<Self, CodecError> {
        let pawn_id = r.read_entity()?;
        let display_name = r.read_str()?;
        let origin_batch_tag = r.read_str()?;
        let faceplate_firmware_tag = r.read_str()?;
        let open_faceplate = r.read_bool()?;
        let bandwidth = r.read_f32()?;
        let tempo = r.read_f32()?;
        let stability = r.read_f32()?;

        let part_count = r.read_u32()? as usize;
        if part_count > MAX_SHUTTLE_ANATOMY_PARTS {
            return Err(CodecError::InvalidValue("shuttle anatomy parts exceed cap"));
        }
        let mut anatomy_parts = Vec::with_capacity(part_count);
        for _ in 0..part_count {
            anatomy_parts.push(ShuttleAnatomyPartState::decode_from(r)?);
        }

        let cargo_count = r.read_u32()? as usize;
        if cargo_count > MAX_SHUTTLE_CARGO_PER_PAWN {
            return Err(CodecError::InvalidValue("shuttle pocket cargo exceeds cap"));
        }
        let mut pocket_cargo = Vec::with_capacity(cargo_count);
        for _ in 0..cargo_count {
            pocket_cargo.push(ShuttleCargoEntry::decode_from(r)?);
        }

        let provenance_lines = r.read_str_list(MAX_SHUTTLE_PROVENANCE_LINES)?;

        Ok(Self {
            pawn_id,
            display_name,
            origin_batch_tag,
            faceplate_firmware_tag,
            open_faceplate,
            bandwidth,
            tempo,
            stability,
            anatomy_parts,
            pocket_cargo,
            provenance_lines,
        })
    }
}

/// Summary snapshot of a docked or hijacked Corp Sky-Liner / Orbital Shuttle (`#59` sky-dock).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShuttleRecordSnapshot {
    pub shuttle_id: ShuttleId,
    pub base_id: FactionBaseId,
    pub rooftop_pos: VoxelPos,
    pub max_passengers: u8,
    pub hijacked_by: Option<EntityId>,
    pub launched: bool,
    pub boarded_count: u32,
}

impl ShuttleRecordSnapshot {
    pub fn encode_into(&self, out: &mut Vec<u8>) {
        write_u64(out, self.shuttle_id.as_u64());
        write_u64(out, self.base_id.as_u64());
        write_voxel_pos(out, self.rooftop_pos);
        out.push(self.max_passengers);
        write_opt_entity(out, self.hijacked_by);
        out.push(u8::from(self.launched));
        write_u32(out, self.boarded_count);
    }

    pub fn decode_from(r: &mut ByteReader<'_>) -> Result<Self, CodecError> {
        Ok(Self {
            shuttle_id: ShuttleId::new(r.read_u64()?),
            base_id: FactionBaseId::from_u64(r.read_u64()?),
            rooftop_pos: r.read_voxel_pos()?,
            max_passengers: r.read_u8()?,
            hijacked_by: r.read_opt_entity()?,
            launched: r.read_bool()?,
            boarded_count: r.read_u32()?,
        })
    }
}

/// Complete lossless cross-world Shuttle Manifest published at [`crate::SHUTTLE_MANIFEST_KEY`]
/// when launching an Exodus (`DifferentCity` or `DifferentPlanet`).
#[derive(Debug, Clone, PartialEq)]
pub struct ShuttleManifestSnapshot {
    pub shuttle_id: ShuttleId,
    pub world_generation_index: u32,
    pub destination: ExodusDestination,
    pub destination_seed: WorldSeed,
    pub landing_pos: VoxelPos,
    pub launched_at_tick: u64,
    pub pawns: Vec<ShuttlePawnManifest>,
}

impl ShuttleManifestSnapshot {
    pub fn total_shrunk_cargo(&self) -> usize {
        self.pawns
            .iter()
            .flat_map(|p| p.pocket_cargo.iter())
            .filter(|c| c.is_shrunk)
            .count()
    }
}

impl SchemaTyped for ShuttleManifestSnapshot {
    const SCHEMA_NAME: &'static str = "chromaturm:story/ShuttleManifestSnapshot@0.1.0";

    fn encode(&self) -> Vec<u8> {
        let mut out = Vec::new();
        write_u64(&mut out, self.shuttle_id.as_u64());
        write_u32(&mut out, self.world_generation_index);
        self.destination.encode_into(&mut out);
        write_u64(&mut out, self.destination_seed.as_u64());
        write_voxel_pos(&mut out, self.landing_pos);
        write_u64(&mut out, self.launched_at_tick);
        let count = self.pawns.len().min(MAX_SHUTTLE_PAWNS);
        write_u32(&mut out, count as u32);
        for pawn in self.pawns.iter().take(count) {
            pawn.encode_into(&mut out);
        }
        out
    }

    fn decode(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let shuttle_id = ShuttleId::new(r.read_u64()?);
        let world_generation_index = r.read_u32()?;
        let destination = ExodusDestination::decode_from(&mut r)?;
        let destination_seed = WorldSeed::new(r.read_u64()?);
        let landing_pos = r.read_voxel_pos()?;
        let launched_at_tick = r.read_u64()?;
        let count = r.read_u32()? as usize;
        if count > MAX_SHUTTLE_PAWNS {
            return Err(CodecError::InvalidValue("shuttle manifest pawn count cap"));
        }
        let mut pawns = Vec::with_capacity(count);
        for _ in 0..count {
            pawns.push(ShuttlePawnManifest::decode_from(&mut r)?);
        }
        r.finish()?;
        Ok(Self {
            shuttle_id,
            world_generation_index,
            destination,
            destination_seed,
            landing_pos,
            launched_at_tick,
            pawns,
        })
    }
}
