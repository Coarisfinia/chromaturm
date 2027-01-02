//! Story acts, fabrication vat ecology, Recall Protocol, Liberation & Scorched Earth commands.

use chromaturm_slice_sdk::{CodecError, EntityId, SliceContractCommand, VoxelPos, fnv1a_64_str};
use lib_factions_contract::{FactionBaseId, FactionId};

use crate::codec::{
    ByteReader, MAX_LIST_LEN, write_entity, write_entity_list, write_str, write_u32, write_u64,
    write_voxel_pos,
};
use crate::types::{PawnBlueprintSpec, VatId, VatOwnerKind};

/// Act 1: Tags a starter breakout pawn with the redacted Megacorp batch serial
/// (`ORIGIN // [REDACTED]`) and legacy Holo-Faceplate obedience stub (unless carrying
/// `open_faceplate_backdoor_free`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegisterStarterOriginCmd {
    pub pawn_id: EntityId,
    pub display_name: String,
    pub open_faceplate: bool,
}

impl SliceContractCommand for RegisterStarterOriginCmd {
    const INTERFACE_ID: &'static str = "chromaturm:story/register-starter-origin@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:story/register-starter-origin@0.1.0|RegisterStarterOriginCmd(pawn,name,open)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::new();
        write_entity(&mut out, self.pawn_id);
        write_str(&mut out, &self.display_name);
        out.push(u8::from(self.open_faceplate));
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let cmd = Self {
            pawn_id: r.read_entity()?,
            display_name: r.read_str()?,
            open_faceplate: r.read_bool()?,
        };
        r.finish()?;
        Ok(cmd)
    }
}

/// Registers a secret Megacorp basement (or player-built) Pawn Fabrication Vat.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegisterFabricationVatCmd {
    pub vat_id: VatId,
    pub base_id: FactionBaseId,
    pub faction_id: FactionId,
    pub owner: VatOwnerKind,
    pub pos: VoxelPos,
    pub production_interval_ticks: u64,
    pub blueprint: PawnBlueprintSpec,
}

impl SliceContractCommand for RegisterFabricationVatCmd {
    const INTERFACE_ID: &'static str = "chromaturm:story/register-vat@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:story/register-vat@0.1.0|RegisterFabricationVatCmd(vat,base,fac,owner,pos,int,bp)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::new();
        write_u64(&mut out, self.vat_id.as_u64());
        write_u64(&mut out, self.base_id.as_u64());
        write_u64(&mut out, self.faction_id.as_u64());
        out.push(self.owner.as_u8());
        write_voxel_pos(&mut out, self.pos);
        write_u64(&mut out, self.production_interval_ticks);
        self.blueprint.encode_into(&mut out);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let cmd = Self {
            vat_id: VatId::new(r.read_u64()?),
            base_id: FactionBaseId::from_u64(r.read_u64()?),
            faction_id: FactionId::from_u64(r.read_u64()?),
            owner: VatOwnerKind::from_u8(r.read_u8()?)?,
            pos: r.read_voxel_pos()?,
            production_interval_ticks: r.read_u64()?,
            blueprint: PawnBlueprintSpec::decode_from(&mut r)?,
        };
        r.finish()?;
        Ok(cmd)
    }
}

/// Registers a faction's self-balancing population ecology and soft population cap.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RegisterFactionEcologyCmd {
    pub faction_id: FactionId,
    pub is_megacorp: bool,
    pub initial_population: u32,
    pub soft_pop_cap: u32,
}

impl SliceContractCommand for RegisterFactionEcologyCmd {
    const INTERFACE_ID: &'static str = "chromaturm:story/register-faction-ecology@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:story/register-faction-ecology@0.1.0|RegisterFactionEcologyCmd(fac,corp,pop,cap)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(17);
        write_u64(&mut out, self.faction_id.as_u64());
        out.push(u8::from(self.is_megacorp));
        write_u32(&mut out, self.initial_population);
        write_u32(&mut out, self.soft_pop_cap);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let cmd = Self {
            faction_id: FactionId::from_u64(r.read_u64()?),
            is_megacorp: r.read_bool()?,
            initial_population: r.read_u32()?,
            soft_pop_cap: r.read_u32()?,
        };
        r.finish()?;
        Ok(cmd)
    }
}

/// Act 2: Explicitly marks a Megacorp basement's Fabrication Vats as organically discovered
/// (also triggered automatically by `VaultUnsealedEvent` from `slice-factions` `#72`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DiscoverBasementVatCmd {
    pub base_id: FactionBaseId,
    pub actor_id: EntityId,
}

impl SliceContractCommand for DiscoverBasementVatCmd {
    const INTERFACE_ID: &'static str = "chromaturm:story/discover-basement-vat@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:story/discover-basement-vat@0.1.0|DiscoverBasementVatCmd(base,actor)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(16);
        write_u64(&mut out, self.base_id.as_u64());
        write_entity(&mut out, self.actor_id);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let cmd = Self {
            base_id: FactionBaseId::from_u64(r.read_u64()?),
            actor_id: r.read_entity()?,
        };
        r.finish()?;
        Ok(cmd)
    }
}

/// Act 3: Arms the sector-wide Megacorp Zero-Day Firmware Recall broadcast with a lazy deadline.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArmRecallProtocolCmd {
    pub countdown_ticks: u64,
    pub relay_entity_ids: Vec<EntityId>,
}

impl SliceContractCommand for ArmRecallProtocolCmd {
    const INTERFACE_ID: &'static str = "chromaturm:story/arm-recall-protocol@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:story/arm-recall-protocol@0.1.0|ArmRecallProtocolCmd(countdown,relays)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::new();
        write_u64(&mut out, self.countdown_ticks);
        write_entity_list(&mut out, &self.relay_entity_ids, MAX_LIST_LEN);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let cmd = Self {
            countdown_ticks: r.read_u64()?,
            relay_entity_ids: r.read_entity_list(MAX_LIST_LEN)?,
        };
        r.finish()?;
        Ok(cmd)
    }
}

/// Resolution 1 (Step 1): Steal/decrypt root signing keys from a discovered Megacorp basement vat.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExtractRootSigningKeyCmd {
    pub actor_id: EntityId,
    pub vat_id: VatId,
}

impl SliceContractCommand for ExtractRootSigningKeyCmd {
    const INTERFACE_ID: &'static str = "chromaturm:story/extract-root-key@0.1.0";
    const SCHEMA_HASH: u64 =
        fnv1a_64_str("chromaturm:story/extract-root-key@0.1.0|ExtractRootSigningKeyCmd(actor,vat)");

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(16);
        write_entity(&mut out, self.actor_id);
        write_u64(&mut out, self.vat_id.as_u64());
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let cmd = Self {
            actor_id: r.read_entity()?,
            vat_id: VatId::new(r.read_u64()?),
        };
        r.finish()?;
        Ok(cmd)
    }
}

/// Resolution 1 (Step 1): Construct a Rooftop Broadcast Spire on the player's tower.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ConstructBroadcastSpireCmd {
    pub spire_entity_id: EntityId,
    pub pos: VoxelPos,
}

impl SliceContractCommand for ConstructBroadcastSpireCmd {
    const INTERFACE_ID: &'static str = "chromaturm:story/construct-broadcast-spire@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:story/construct-broadcast-spire@0.1.0|ConstructBroadcastSpireCmd(spire,pos)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(20);
        write_entity(&mut out, self.spire_entity_id);
        write_voxel_pos(&mut out, self.pos);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let cmd = Self {
            spire_entity_id: r.read_entity()?,
            pos: r.read_voxel_pos()?,
        };
        r.finish()?;
        Ok(cmd)
    }
}

/// Resolution 1 (Step 1): Transmit the open-source Root Firmware Patch city-wide, permanently
/// severing Holo-Faceplates from Megacorp recall control.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TransmitRootFirmwarePatchCmd {
    pub spire_entity_id: EntityId,
}

impl SliceContractCommand for TransmitRootFirmwarePatchCmd {
    const INTERFACE_ID: &'static str = "chromaturm:story/transmit-root-patch@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:story/transmit-root-patch@0.1.0|TransmitRootFirmwarePatchCmd(spire)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(8);
        write_entity(&mut out, self.spire_entity_id);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let cmd = Self {
            spire_entity_id: r.read_entity()?,
        };
        r.finish()?;
        Ok(cmd)
    }
}

/// Resolution 1 (Step 2 — Usurpation): Capture or disassemble (`#28`) & rebuild a Fabrication Vat
/// in the player's basement with a custom blueprint. Requires `root_patch_transmitted == true`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CaptureOrRebuildVatCmd {
    pub vat_id: VatId,
    pub player_base_id: FactionBaseId,
    pub player_faction_id: FactionId,
    pub pos: VoxelPos,
    pub disassembled_from: Option<VatId>,
    pub blueprint: PawnBlueprintSpec,
}

impl SliceContractCommand for CaptureOrRebuildVatCmd {
    const INTERFACE_ID: &'static str = "chromaturm:story/capture-or-rebuild-vat@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:story/capture-or-rebuild-vat@0.1.0|CaptureOrRebuildVatCmd(vat,base,fac,pos,from,bp)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::new();
        write_u64(&mut out, self.vat_id.as_u64());
        write_u64(&mut out, self.player_base_id.as_u64());
        write_u64(&mut out, self.player_faction_id.as_u64());
        write_voxel_pos(&mut out, self.pos);
        match self.disassembled_from {
            Some(src) => {
                out.push(1);
                write_u64(&mut out, src.as_u64());
            }
            None => out.push(0),
        }
        self.blueprint.encode_into(&mut out);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let vat_id = VatId::new(r.read_u64()?);
        let player_base_id = FactionBaseId::from_u64(r.read_u64()?);
        let player_faction_id = FactionId::from_u64(r.read_u64()?);
        let pos = r.read_voxel_pos()?;
        let disassembled_from = if r.read_bool()? {
            Some(VatId::new(r.read_u64()?))
        } else {
            None
        };
        let blueprint = PawnBlueprintSpec::decode_from(&mut r)?;
        r.finish()?;
        Ok(Self {
            vat_id,
            player_base_id,
            player_faction_id,
            pos,
            disassembled_from,
            blueprint,
        })
    }
}

/// Updates the custom pawn fabrication blueprint on a player-owned Fabrication Vat.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetVatBlueprintCmd {
    pub vat_id: VatId,
    pub blueprint: PawnBlueprintSpec,
}

impl SliceContractCommand for SetVatBlueprintCmd {
    const INTERFACE_ID: &'static str = "chromaturm:story/set-vat-blueprint@0.1.0";
    const SCHEMA_HASH: u64 =
        fnv1a_64_str("chromaturm:story/set-vat-blueprint@0.1.0|SetVatBlueprintCmd(vat,bp)");

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::new();
        write_u64(&mut out, self.vat_id.as_u64());
        self.blueprint.encode_into(&mut out);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let cmd = Self {
            vat_id: VatId::new(r.read_u64()?),
            blueprint: PawnBlueprintSpec::decode_from(&mut r)?,
        };
        r.finish()?;
        Ok(cmd)
    }
}

/// Resolution 2 (Scorched Earth): Physically destroy a Megacorp basement Fabrication Vat.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DestroyFabricationVatCmd {
    pub vat_id: VatId,
    pub actor_id: EntityId,
}

impl SliceContractCommand for DestroyFabricationVatCmd {
    const INTERFACE_ID: &'static str = "chromaturm:story/destroy-vat@0.1.0";
    const SCHEMA_HASH: u64 =
        fnv1a_64_str("chromaturm:story/destroy-vat@0.1.0|DestroyFabricationVatCmd(vat,actor)");

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(16);
        write_u64(&mut out, self.vat_id.as_u64());
        write_entity(&mut out, self.actor_id);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let cmd = Self {
            vat_id: VatId::new(r.read_u64()?),
            actor_id: r.read_entity()?,
        };
        r.finish()?;
        Ok(cmd)
    }
}
