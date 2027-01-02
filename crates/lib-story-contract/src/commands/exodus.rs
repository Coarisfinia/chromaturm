//! Resolution 3 (Ascension / Exodus) Corp Sky-Liner & multi-world launch commands.

use chromaturm_slice_sdk::{CodecError, EntityId, SliceContractCommand, VoxelPos, fnv1a_64_str};
use lib_factions_contract::FactionBaseId;
use lib_worldgen_contract::WorldSeed;

use crate::codec::{
    ByteReader, write_entity, write_str_list, write_u32, write_u64, write_voxel_pos,
};
use crate::shuttle::{
    MAX_SHUTTLE_ANATOMY_PARTS, MAX_SHUTTLE_CARGO_PER_PAWN, MAX_SHUTTLE_PROVENANCE_LINES,
    ShuttleAnatomyPartState, ShuttleCargoEntry,
};
use crate::types::{ExodusDestination, ShuttleId};

/// Resolution 3 (Ascension / Exodus): Registers a heavy Corp Sky-Liner / Orbital Shuttle at a
/// Megacorp rooftop sky-dock (`#59`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RegisterSkyLinerCmd {
    pub shuttle_id: ShuttleId,
    pub base_id: FactionBaseId,
    pub rooftop_pos: VoxelPos,
    pub max_passengers: u8,
}

impl SliceContractCommand for RegisterSkyLinerCmd {
    const INTERFACE_ID: &'static str = "chromaturm:story/register-skyliner@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:story/register-skyliner@0.1.0|RegisterSkyLinerCmd(shuttle,base,pos,max)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(29);
        write_u64(&mut out, self.shuttle_id.as_u64());
        write_u64(&mut out, self.base_id.as_u64());
        write_voxel_pos(&mut out, self.rooftop_pos);
        out.push(self.max_passengers);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let cmd = Self {
            shuttle_id: ShuttleId::new(r.read_u64()?),
            base_id: FactionBaseId::from_u64(r.read_u64()?),
            rooftop_pos: r.read_voxel_pos()?,
            max_passengers: r.read_u8()?,
        };
        r.finish()?;
        Ok(cmd)
    }
}

/// Resolution 3: Hijacks a docked Corp Sky-Liner from a Megacorp rooftop sky-dock.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HijackSkyLinerCmd {
    pub shuttle_id: ShuttleId,
    pub actor_id: EntityId,
}

impl SliceContractCommand for HijackSkyLinerCmd {
    const INTERFACE_ID: &'static str = "chromaturm:story/hijack-skyliner@0.1.0";
    const SCHEMA_HASH: u64 =
        fnv1a_64_str("chromaturm:story/hijack-skyliner@0.1.0|HijackSkyLinerCmd(shuttle,actor)");

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(16);
        write_u64(&mut out, self.shuttle_id.as_u64());
        write_entity(&mut out, self.actor_id);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let cmd = Self {
            shuttle_id: ShuttleId::new(r.read_u64()?),
            actor_id: r.read_entity()?,
        };
        r.finish()?;
        Ok(cmd)
    }
}

/// Resolution 3: Loads a chosen pawn (plus shrunk pocket cargo `#34`, 42-part anatomy `#18`, and
/// `#31` provenance) onto a hijacked Sky-Liner. Live `TypedStore` snapshots also enrich the record.
#[derive(Debug, Clone, PartialEq)]
pub struct BoardSkyLinerCmd {
    pub shuttle_id: ShuttleId,
    pub pawn_id: EntityId,
    pub anatomy_parts: Vec<ShuttleAnatomyPartState>,
    pub extra_pocket_cargo: Vec<ShuttleCargoEntry>,
    pub extra_provenance_lines: Vec<String>,
}

impl SliceContractCommand for BoardSkyLinerCmd {
    const INTERFACE_ID: &'static str = "chromaturm:story/board-skyliner@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:story/board-skyliner@0.1.0|BoardSkyLinerCmd(shuttle,pawn,parts,cargo,prov)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::new();
        write_u64(&mut out, self.shuttle_id.as_u64());
        write_entity(&mut out, self.pawn_id);
        let p_len = self.anatomy_parts.len().min(MAX_SHUTTLE_ANATOMY_PARTS);
        write_u32(&mut out, p_len as u32);
        for part in self.anatomy_parts.iter().take(p_len) {
            part.encode_into(&mut out);
        }
        let c_len = self
            .extra_pocket_cargo
            .len()
            .min(MAX_SHUTTLE_CARGO_PER_PAWN);
        write_u32(&mut out, c_len as u32);
        for item in self.extra_pocket_cargo.iter().take(c_len) {
            item.encode_into(&mut out);
        }
        write_str_list(
            &mut out,
            &self.extra_provenance_lines,
            MAX_SHUTTLE_PROVENANCE_LINES,
        );
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let shuttle_id = ShuttleId::new(r.read_u64()?);
        let pawn_id = r.read_entity()?;
        let p_len = r.read_u32()? as usize;
        if p_len > MAX_SHUTTLE_ANATOMY_PARTS {
            return Err(CodecError::InvalidValue("board anatomy parts exceed cap"));
        }
        let mut anatomy_parts = Vec::with_capacity(p_len);
        for _ in 0..p_len {
            anatomy_parts.push(ShuttleAnatomyPartState::decode_from(&mut r)?);
        }
        let c_len = r.read_u32()? as usize;
        if c_len > MAX_SHUTTLE_CARGO_PER_PAWN {
            return Err(CodecError::InvalidValue("board pocket cargo exceeds cap"));
        }
        let mut extra_pocket_cargo = Vec::with_capacity(c_len);
        for _ in 0..c_len {
            extra_pocket_cargo.push(ShuttleCargoEntry::decode_from(&mut r)?);
        }
        let extra_provenance_lines = r.read_str_list(MAX_SHUTTLE_PROVENANCE_LINES)?;
        r.finish()?;
        Ok(Self {
            shuttle_id,
            pawn_id,
            anatomy_parts,
            extra_pocket_cargo,
            extra_provenance_lines,
        })
    }
}

/// Resolution 3: Punch through the acid-rain cloud deck to a Different City or Different Planet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LaunchExodusCmd {
    pub shuttle_id: ShuttleId,
    pub destination: ExodusDestination,
    pub next_seed: WorldSeed,
}

impl SliceContractCommand for LaunchExodusCmd {
    const INTERFACE_ID: &'static str = "chromaturm:story/launch-exodus@0.1.0";
    const SCHEMA_HASH: u64 =
        fnv1a_64_str("chromaturm:story/launch-exodus@0.1.0|LaunchExodusCmd(shuttle,dest,seed)");

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(21);
        write_u64(&mut out, self.shuttle_id.as_u64());
        self.destination.encode_into(&mut out);
        write_u64(&mut out, self.next_seed.as_u64());
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let shuttle_id = ShuttleId::new(r.read_u64()?);
        let destination = ExodusDestination::decode_from(&mut r)?;
        let next_seed = WorldSeed::new(r.read_u64()?);
        r.finish()?;
        Ok(Self {
            shuttle_id,
            destination,
            next_seed,
        })
    }
}
