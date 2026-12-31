//! Tier 4 typed contract commands handled by `slice-factions`.

use chromaturm_slice_sdk::{CodecError, EntityId, SliceContractCommand, VoxelPos, fnv1a_64_str};

use crate::codec::{
    ByteReader, write_entity, write_entity_list, write_i32, write_opt_entity, write_opt_u64,
    write_str, write_u32, write_u64, write_voxel,
};
use crate::types::{
    BaseHydrationState, BasePerimeterBounds, FactionBaseId, FactionId, FactionKind,
    MAX_GARRISON_IDS,
};

/// Tier 4 command registering a faction with `slice-factions`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegisterFactionCmd {
    pub faction_id: FactionId,
    pub name: String,
    pub kind: FactionKind,
    pub initial_opinion: i32,
    pub base_id: Option<FactionBaseId>,
}

impl SliceContractCommand for RegisterFactionCmd {
    const INTERFACE_ID: &'static str = "chromaturm:factions/register-faction@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:factions/register-faction@0.1.0|RegisterFactionCmd(id,name,kind,opinion,base)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(48);
        write_u64(&mut out, self.faction_id.as_u64());
        write_str(&mut out, &self.name);
        out.push(self.kind.as_u8());
        write_i32(&mut out, self.initial_opinion);
        write_opt_u64(&mut out, self.base_id.map(FactionBaseId::as_u64));
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let faction_id = FactionId::from_u64(r.read_u64()?);
        let name = r.read_str()?;
        let kind = FactionKind::from_u8(r.read_u8()?)?;
        let initial_opinion = r.read_i32()?;
        let base_id = r.read_opt_u64()?.map(FactionBaseId::from_u64);
        r.finish()?;
        Ok(Self {
            faction_id,
            name,
            kind,
            initial_opinion,
            base_id,
        })
    }
}

/// Tier 4 command registering a persistent world-generated faction base.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegisterFactionBaseCmd {
    pub base_id: FactionBaseId,
    pub faction_id: FactionId,
    pub bounds: BasePerimeterBounds,
    pub initial_hydration: BaseHydrationState,
    pub garrison_ids: Vec<EntityId>,
    pub supplies: u32,
    pub morale: u32,
    pub raid_readiness: u32,
}

impl SliceContractCommand for RegisterFactionBaseCmd {
    const INTERFACE_ID: &'static str = "chromaturm:factions/register-base@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:factions/register-base@0.1.0|RegisterFactionBaseCmd(base,faction,bounds,hyd,garrison,sup,mor,ready)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(80 + self.garrison_ids.len() * 8);
        write_u64(&mut out, self.base_id.as_u64());
        write_u64(&mut out, self.faction_id.as_u64());
        self.bounds.encode_into(&mut out);
        out.push(self.initial_hydration.as_u8());
        write_entity_list(&mut out, &self.garrison_ids, MAX_GARRISON_IDS);
        write_u32(&mut out, self.supplies);
        write_u32(&mut out, self.morale);
        write_u32(&mut out, self.raid_readiness);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let base_id = FactionBaseId::from_u64(r.read_u64()?);
        let faction_id = FactionId::from_u64(r.read_u64()?);
        let bounds = BasePerimeterBounds::decode_from(&mut r)?;
        let initial_hydration = BaseHydrationState::from_u8(r.read_u8()?)?;
        let garrison_ids = r.read_entity_list(MAX_GARRISON_IDS)?;
        let supplies = r.read_u32()?;
        let morale = r.read_u32()?;
        let raid_readiness = r.read_u32()?;
        r.finish()?;
        Ok(Self {
            base_id,
            faction_id,
            bounds,
            initial_hydration,
            garrison_ids,
            supplies,
            morale,
            raid_readiness,
        })
    }
}

/// Tier 4 command adjusting a faction's signed opinion and recomputing its [`crate::RaidDoctrine`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdjustFactionOpinionCmd {
    pub faction_id: FactionId,
    pub delta: i32,
    pub actor_id: Option<EntityId>,
    pub reason: String,
}

impl SliceContractCommand for AdjustFactionOpinionCmd {
    const INTERFACE_ID: &'static str = "chromaturm:factions/adjust-opinion@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:factions/adjust-opinion@0.1.0|AdjustFactionOpinionCmd(faction,delta,actor,reason)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(40);
        write_u64(&mut out, self.faction_id.as_u64());
        write_i32(&mut out, self.delta);
        write_opt_entity(&mut out, self.actor_id);
        write_str(&mut out, &self.reason);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let faction_id = FactionId::from_u64(r.read_u64()?);
        let delta = r.read_i32()?;
        let actor_id = r.read_opt_entity()?;
        let reason = r.read_str()?;
        r.finish()?;
        Ok(Self {
            faction_id,
            delta,
            actor_id,
            reason,
        })
    }
}

/// Tier 4 command triggering a raid evaluation (hostile faction garrison dispatch or peaceful ecology fallback).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TriggerRaidCheckCmd {
    pub target_pos: VoxelPos,
    pub force_dispatch: bool,
}

impl SliceContractCommand for TriggerRaidCheckCmd {
    const INTERFACE_ID: &'static str = "chromaturm:factions/trigger-raid-check@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:factions/trigger-raid-check@0.1.0|TriggerRaidCheckCmd(target,force)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(13);
        write_voxel(&mut out, self.target_pos);
        out.push(u8::from(self.force_dispatch));
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let target_pos = r.read_voxel()?;
        let force_dispatch = r.read_bool()?;
        r.finish()?;
        Ok(Self {
            target_pos,
            force_dispatch,
        })
    }
}

/// Tier 4 command using 1 durability on the starter Elbow Blade to cut the 3 captive pawns free.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BreakoutCutFreeCmd {
    pub actor_id: EntityId,
}

impl SliceContractCommand for BreakoutCutFreeCmd {
    const INTERFACE_ID: &'static str = "chromaturm:factions/breakout-cut-free@0.1.0";
    const SCHEMA_HASH: u64 =
        fnv1a_64_str("chromaturm:factions/breakout-cut-free@0.1.0|BreakoutCutFreeCmd(actor:u64)");

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(8);
        write_entity(&mut out, self.actor_id);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let actor_id = r.read_entity()?;
        r.finish()?;
        Ok(Self { actor_id })
    }
}

/// Tier 4 command requesting lazy hydration of a persistent faction base (e.g. on fog reveal).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RequestBaseHydrationCmd {
    pub base_id: FactionBaseId,
    pub target_state: BaseHydrationState,
}

impl SliceContractCommand for RequestBaseHydrationCmd {
    const INTERFACE_ID: &'static str = "chromaturm:factions/request-base-hydration@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:factions/request-base-hydration@0.1.0|RequestBaseHydrationCmd(base:u64,state:u8)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(9);
        write_u64(&mut out, self.base_id.as_u64());
        out.push(self.target_state.as_u8());
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let base_id = FactionBaseId::from_u64(r.read_u64()?);
        let target_state = BaseHydrationState::from_u8(r.read_u8()?)?;
        r.finish()?;
        Ok(Self {
            base_id,
            target_state,
        })
    }
}

/// Tier 4 command promoting an NPC from `AbstractAsync` to `FullFidelity` without despawning/cloning.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PromoteNpcToFullSimCmd {
    pub entity_id: EntityId,
    pub faction_id: Option<FactionId>,
    pub world_pos: VoxelPos,
}

impl SliceContractCommand for PromoteNpcToFullSimCmd {
    const INTERFACE_ID: &'static str = "chromaturm:factions/promote-npc-full@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:factions/promote-npc-full@0.1.0|PromoteNpcToFullSimCmd(ent,faction,pos)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(29);
        write_entity(&mut out, self.entity_id);
        write_opt_u64(&mut out, self.faction_id.map(FactionId::as_u64));
        write_voxel(&mut out, self.world_pos);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let entity_id = r.read_entity()?;
        let faction_id = r.read_opt_u64()?.map(FactionId::from_u64);
        let world_pos = r.read_voxel()?;
        r.finish()?;
        Ok(Self {
            entity_id,
            faction_id,
            world_pos,
        })
    }
}

/// Tier 4 command demoting an NPC from `FullFidelity` to `AbstractAsync` into a base without despawning/cloning.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DemoteNpcToAbstractSimCmd {
    pub entity_id: EntityId,
    pub base_id: FactionBaseId,
}

impl SliceContractCommand for DemoteNpcToAbstractSimCmd {
    const INTERFACE_ID: &'static str = "chromaturm:factions/demote-npc-abstract@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:factions/demote-npc-abstract@0.1.0|DemoteNpcToAbstractSimCmd(ent:u64,base:u64)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(16);
        write_entity(&mut out, self.entity_id);
        write_u64(&mut out, self.base_id.as_u64());
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let entity_id = r.read_entity()?;
        let base_id = FactionBaseId::from_u64(r.read_u64()?);
        r.finish()?;
        Ok(Self { entity_id, base_id })
    }
}
