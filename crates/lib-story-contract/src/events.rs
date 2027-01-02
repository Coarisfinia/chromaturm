//! Tier 4 [`SliceContractEvent`] types published by `slice-story`.

use chromaturm_slice_sdk::{CodecError, EntityId, SliceContractEvent, VoxelPos, fnv1a_64_str};
use lib_factions_contract::{FactionBaseId, FactionId};
use lib_worldgen_contract::WorldSeed;

use crate::codec::{ByteReader, write_entity, write_str, write_u32, write_u64, write_voxel_pos};
use crate::types::{ExodusDestination, ShuttleId, StoryResolution, VatId};

/// Published when a Fabrication Vat prints a new pawn (~1/3 desertion supplies independent factions).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PawnFabricatedEvent {
    pub vat_id: VatId,
    pub source_faction_id: FactionId,
    pub recipient_faction_id: FactionId,
    pub is_deserter: bool,
    pub batch_number: u32,
}

impl SliceContractEvent for PawnFabricatedEvent {
    const INTERFACE_ID: &'static str = "chromaturm:story/pawn-fabricated@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:story/pawn-fabricated@0.1.0|PawnFabricatedEvent(vat,src,dst,deserter,batch)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(29);
        write_u64(&mut out, self.vat_id.as_u64());
        write_u64(&mut out, self.source_faction_id.as_u64());
        write_u64(&mut out, self.recipient_faction_id.as_u64());
        out.push(u8::from(self.is_deserter));
        write_u32(&mut out, self.batch_number);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let ev = Self {
            vat_id: VatId::new(r.read_u64()?),
            source_faction_id: FactionId::from_u64(r.read_u64()?),
            recipient_faction_id: FactionId::from_u64(r.read_u64()?),
            is_deserter: r.read_bool()?,
            batch_number: r.read_u32()?,
        };
        r.finish()?;
        Ok(ev)
    }
}

/// Published when a faction exceeds its soft population cap and launches an excess-burning
/// assault against a hostile Megacorp.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SoftCapProxyWarEvent {
    pub attacker_faction_id: FactionId,
    pub target_megacorp_id: FactionId,
    pub excess_burned: u32,
    pub remaining_population: u32,
}

impl SliceContractEvent for SoftCapProxyWarEvent {
    const INTERFACE_ID: &'static str = "chromaturm:story/soft-cap-proxy-war@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:story/soft-cap-proxy-war@0.1.0|SoftCapProxyWarEvent(atk,tgt,burned,rem)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(24);
        write_u64(&mut out, self.attacker_faction_id.as_u64());
        write_u64(&mut out, self.target_megacorp_id.as_u64());
        write_u32(&mut out, self.excess_burned);
        write_u32(&mut out, self.remaining_population);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let ev = Self {
            attacker_faction_id: FactionId::from_u64(r.read_u64()?),
            target_megacorp_id: FactionId::from_u64(r.read_u64()?),
            excess_burned: r.read_u32()?,
            remaining_population: r.read_u32()?,
        };
        r.finish()?;
        Ok(ev)
    }
}

/// Act 2: Published when the player organically uncovers Megacorp basement Fabrication Vats.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BasementVatDiscoveredEvent {
    pub base_id: FactionBaseId,
    pub vat_id: VatId,
    pub actor_id: EntityId,
    pub compliant_pct: u8,
    pub desertion_pct: u8,
    pub telemetry_line: String,
}

impl SliceContractEvent for BasementVatDiscoveredEvent {
    const INTERFACE_ID: &'static str = "chromaturm:story/basement-vat-discovered@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:story/basement-vat-discovered@0.1.0|BasementVatDiscoveredEvent(base,vat,actor,c,d,tel)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::new();
        write_u64(&mut out, self.base_id.as_u64());
        write_u64(&mut out, self.vat_id.as_u64());
        write_entity(&mut out, self.actor_id);
        out.push(self.compliant_pct);
        out.push(self.desertion_pct);
        write_str(&mut out, &self.telemetry_line);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let ev = Self {
            base_id: FactionBaseId::from_u64(r.read_u64()?),
            vat_id: VatId::new(r.read_u64()?),
            actor_id: r.read_entity()?,
            compliant_pct: r.read_u8()?,
            desertion_pct: r.read_u8()?,
            telemetry_line: r.read_str()?,
        };
        r.finish()?;
        Ok(ev)
    }
}

/// Act 3: Published when the Megacorp board arms the sector-wide Zero-Day Firmware Recall.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RecallProtocolArmedEvent {
    pub armed_at_tick: u64,
    pub deadline_tick: u64,
    pub relay_count: u32,
}

impl SliceContractEvent for RecallProtocolArmedEvent {
    const INTERFACE_ID: &'static str = "chromaturm:story/recall-armed@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:story/recall-armed@0.1.0|RecallProtocolArmedEvent(armed,deadline,relays)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(20);
        write_u64(&mut out, self.armed_at_tick);
        write_u64(&mut out, self.deadline_tick);
        write_u32(&mut out, self.relay_count);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let ev = Self {
            armed_at_tick: r.read_u64()?,
            deadline_tick: r.read_u64()?,
            relay_count: r.read_u32()?,
        };
        r.finish()?;
        Ok(ev)
    }
}

/// Act 3: Published when the Zero-Day Firmware Recall fires across relays/cameras.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ZeroDayRecallFiredEvent {
    pub tick: u64,
    pub affected_pawns: u32,
    pub spared_open_faceplates: u32,
}

impl SliceContractEvent for ZeroDayRecallFiredEvent {
    const INTERFACE_ID: &'static str = "chromaturm:story/recall-fired@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:story/recall-fired@0.1.0|ZeroDayRecallFiredEvent(tick,affected,spared)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(16);
        write_u64(&mut out, self.tick);
        write_u32(&mut out, self.affected_pawns);
        write_u32(&mut out, self.spared_open_faceplates);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let ev = Self {
            tick: r.read_u64()?,
            affected_pawns: r.read_u32()?,
            spared_open_faceplates: r.read_u32()?,
        };
        r.finish()?;
        Ok(ev)
    }
}

/// Resolution 1 (Step 1): Published when the Rooftop Broadcast Spire transmits the open-source
/// Root Firmware Patch city-wide.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RootFirmwarePatchTransmittedEvent {
    pub spire_entity_id: EntityId,
    pub tick: u64,
    pub liberated_pawns: u32,
}

impl SliceContractEvent for RootFirmwarePatchTransmittedEvent {
    const INTERFACE_ID: &'static str = "chromaturm:story/root-patch-transmitted@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:story/root-patch-transmitted@0.1.0|RootFirmwarePatchTransmittedEvent(spire,tick,lib)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(20);
        write_entity(&mut out, self.spire_entity_id);
        write_u64(&mut out, self.tick);
        write_u32(&mut out, self.liberated_pawns);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let ev = Self {
            spire_entity_id: r.read_entity()?,
            tick: r.read_u64()?,
            liberated_pawns: r.read_u32()?,
        };
        r.finish()?;
        Ok(ev)
    }
}

/// Resolution 2: Published when a Fabrication Vat is physically destroyed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FabricationVatDestroyedEvent {
    pub vat_id: VatId,
    pub actor_id: EntityId,
    pub remaining_megacorp_vats: u32,
}

impl SliceContractEvent for FabricationVatDestroyedEvent {
    const INTERFACE_ID: &'static str = "chromaturm:story/vat-destroyed@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:story/vat-destroyed@0.1.0|FabricationVatDestroyedEvent(vat,actor,rem)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(20);
        write_u64(&mut out, self.vat_id.as_u64());
        write_entity(&mut out, self.actor_id);
        write_u32(&mut out, self.remaining_megacorp_vats);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let ev = Self {
            vat_id: VatId::new(r.read_u64()?),
            actor_id: r.read_entity()?,
            remaining_megacorp_vats: r.read_u32()?,
        };
        r.finish()?;
        Ok(ev)
    }
}

/// Resolution 3: Published when a hijacked Sky-Liner punches through the acid-rain cloud deck.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExodusLaunchedEvent {
    pub shuttle_id: ShuttleId,
    pub destination: ExodusDestination,
    pub next_seed: WorldSeed,
    pub landing_pos: VoxelPos,
    pub boarded_pawns: u32,
    pub shrunk_cargo_items: u32,
    pub world_generation_index: u32,
}

impl SliceContractEvent for ExodusLaunchedEvent {
    const INTERFACE_ID: &'static str = "chromaturm:story/exodus-launched@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:story/exodus-launched@0.1.0|ExodusLaunchedEvent(shuttle,dest,seed,land,pawns,cargo,gen)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(45);
        write_u64(&mut out, self.shuttle_id.as_u64());
        self.destination.encode_into(&mut out);
        write_u64(&mut out, self.next_seed.as_u64());
        write_voxel_pos(&mut out, self.landing_pos);
        write_u32(&mut out, self.boarded_pawns);
        write_u32(&mut out, self.shrunk_cargo_items);
        write_u32(&mut out, self.world_generation_index);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let ev = Self {
            shuttle_id: ShuttleId::new(r.read_u64()?),
            destination: ExodusDestination::decode_from(&mut r)?,
            next_seed: WorldSeed::new(r.read_u64()?),
            landing_pos: r.read_voxel_pos()?,
            boarded_pawns: r.read_u32()?,
            shrunk_cargo_items: r.read_u32()?,
            world_generation_index: r.read_u32()?,
        };
        r.finish()?;
        Ok(ev)
    }
}

/// Published when one of the three systemic story resolutions is reached (zero cutscenes).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StoryResolvedEvent {
    pub resolution: StoryResolution,
    pub is_continuation: bool,
    pub tick: u64,
}

impl SliceContractEvent for StoryResolvedEvent {
    const INTERFACE_ID: &'static str = "chromaturm:story/resolved@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:story/resolved@0.1.0|StoryResolvedEvent(resolution,continuation,tick)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(10);
        out.push(self.resolution.as_u8());
        out.push(u8::from(self.is_continuation));
        write_u64(&mut out, self.tick);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let ev = Self {
            resolution: StoryResolution::from_u8(r.read_u8()?)?,
            is_continuation: r.read_bool()?,
            tick: r.read_u64()?,
        };
        r.finish()?;
        Ok(ev)
    }
}
