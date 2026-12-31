//! Tier 4 typed contract events published by `slice-factions`.

use chromaturm_slice_sdk::{CodecError, EntityId, SliceContractEvent, VoxelPos, fnv1a_64_str};

use crate::codec::{
    ByteReader, MAX_ENTITY_LIST_LEN, write_entity, write_entity_list, write_i32, write_opt_entity,
    write_opt_u64, write_u32, write_u64, write_voxel,
};
use crate::types::{
    BaseHydrationState, BoundaryDirection, FactionBaseId, FactionId, FactionKind, NpcSimTier,
    RaidDoctrine,
};

/// Tier 4 event emitted whenever a faction's opinion changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FactionOpinionChangedEvent {
    pub faction_id: FactionId,
    pub previous_opinion: i32,
    pub new_opinion: i32,
    pub previous_doctrine: RaidDoctrine,
    pub new_doctrine: RaidDoctrine,
    pub actor_id: Option<EntityId>,
}

impl SliceContractEvent for FactionOpinionChangedEvent {
    const INTERFACE_ID: &'static str = "chromaturm:factions/opinion-changed@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:factions/opinion-changed@0.1.0|FactionOpinionChangedEvent(fac,prev,new,pdoc,ndoc,actor)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(27);
        write_u64(&mut out, self.faction_id.as_u64());
        write_i32(&mut out, self.previous_opinion);
        write_i32(&mut out, self.new_opinion);
        out.push(self.previous_doctrine.as_u8());
        out.push(self.new_doctrine.as_u8());
        write_opt_entity(&mut out, self.actor_id);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let faction_id = FactionId::from_u64(r.read_u64()?);
        let previous_opinion = r.read_i32()?;
        let new_opinion = r.read_i32()?;
        let previous_doctrine = RaidDoctrine::from_u8(r.read_u8()?)?;
        let new_doctrine = RaidDoctrine::from_u8(r.read_u8()?)?;
        let actor_id = r.read_opt_entity()?;
        r.finish()?;
        Ok(Self {
            faction_id,
            previous_opinion,
            new_opinion,
            previous_doctrine,
            new_doctrine,
            actor_id,
        })
    }
}

/// Tier 4 event emitted whenever a raid departs from a persistent base (or fallback ecology).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RaidDispatchedEvent {
    pub raid_id: u64,
    pub faction_id: FactionId,
    pub faction_kind: FactionKind,
    pub doctrine: RaidDoctrine,
    pub origin_base_id: Option<FactionBaseId>,
    pub target_pos: VoxelPos,
    pub raider_entity_ids: Vec<EntityId>,
    pub is_fallback_ecology: bool,
}

impl SliceContractEvent for RaidDispatchedEvent {
    const INTERFACE_ID: &'static str = "chromaturm:factions/raid-dispatched@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:factions/raid-dispatched@0.1.0|RaidDispatchedEvent(id,fac,kind,doc,base,pos,raiders,eco)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(48 + self.raider_entity_ids.len() * 8);
        write_u64(&mut out, self.raid_id);
        write_u64(&mut out, self.faction_id.as_u64());
        out.push(self.faction_kind.as_u8());
        out.push(self.doctrine.as_u8());
        write_opt_u64(&mut out, self.origin_base_id.map(FactionBaseId::as_u64));
        write_voxel(&mut out, self.target_pos);
        write_entity_list(&mut out, &self.raider_entity_ids, MAX_ENTITY_LIST_LEN);
        out.push(u8::from(self.is_fallback_ecology));
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let raid_id = r.read_u64()?;
        let faction_id = FactionId::from_u64(r.read_u64()?);
        let faction_kind = FactionKind::from_u8(r.read_u8()?)?;
        let doctrine = RaidDoctrine::from_u8(r.read_u8()?)?;
        let origin_base_id = r.read_opt_u64()?.map(FactionBaseId::from_u64);
        let target_pos = r.read_voxel()?;
        let raider_entity_ids = r.read_entity_list(MAX_ENTITY_LIST_LEN)?;
        let is_fallback_ecology = r.read_bool()?;
        r.finish()?;
        Ok(Self {
            raid_id,
            faction_id,
            faction_kind,
            doctrine,
            origin_base_id,
            target_pos,
            raider_entity_ids,
            is_fallback_ecology,
        })
    }
}

/// Tier 4 event emitted when the starter pawns cut themselves free from captivity.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BreakoutCompletedEvent {
    pub actor_id: EntityId,
    pub freed_pawn_ids: Vec<EntityId>,
    pub remaining_blade_durability: u8,
}

impl SliceContractEvent for BreakoutCompletedEvent {
    const INTERFACE_ID: &'static str = "chromaturm:factions/breakout-completed@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:factions/breakout-completed@0.1.0|BreakoutCompletedEvent(actor,freed,dur)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(16 + self.freed_pawn_ids.len() * 8);
        write_entity(&mut out, self.actor_id);
        write_entity_list(&mut out, &self.freed_pawn_ids, MAX_ENTITY_LIST_LEN);
        out.push(self.remaining_blade_durability);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let actor_id = r.read_entity()?;
        let freed_pawn_ids = r.read_entity_list(MAX_ENTITY_LIST_LEN)?;
        let remaining_blade_durability = r.read_u8()?;
        r.finish()?;
        Ok(Self {
            actor_id,
            freed_pawn_ids,
            remaining_blade_durability,
        })
    }
}

/// Tier 4 event emitted when a persistent faction base changes hydration state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BaseHydratedEvent {
    pub base_id: FactionBaseId,
    pub faction_id: FactionId,
    pub previous_state: BaseHydrationState,
    pub new_state: BaseHydrationState,
    pub materialized_garrison_count: u32,
    pub supplies: u32,
    pub morale: u32,
}

impl SliceContractEvent for BaseHydratedEvent {
    const INTERFACE_ID: &'static str = "chromaturm:factions/base-hydrated@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:factions/base-hydrated@0.1.0|BaseHydratedEvent(base,fac,prev,new,gar,sup,mor)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(30);
        write_u64(&mut out, self.base_id.as_u64());
        write_u64(&mut out, self.faction_id.as_u64());
        out.push(self.previous_state.as_u8());
        out.push(self.new_state.as_u8());
        write_u32(&mut out, self.materialized_garrison_count);
        write_u32(&mut out, self.supplies);
        write_u32(&mut out, self.morale);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let base_id = FactionBaseId::from_u64(r.read_u64()?);
        let faction_id = FactionId::from_u64(r.read_u64()?);
        let previous_state = BaseHydrationState::from_u8(r.read_u8()?)?;
        let new_state = BaseHydrationState::from_u8(r.read_u8()?)?;
        let materialized_garrison_count = r.read_u32()?;
        let supplies = r.read_u32()?;
        let morale = r.read_u32()?;
        r.finish()?;
        Ok(Self {
            base_id,
            faction_id,
            previous_state,
            new_state,
            materialized_garrison_count,
            supplies,
            morale,
        })
    }
}

/// Tier 4 event emitted when an NPC crosses between `AbstractAsync` and `FullFidelity` tiers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NpcBoundaryCrossedEvent {
    pub entity_id: EntityId,
    pub direction: BoundaryDirection,
    pub previous_tier: NpcSimTier,
    pub new_tier: NpcSimTier,
    pub base_id: Option<FactionBaseId>,
}

impl SliceContractEvent for NpcBoundaryCrossedEvent {
    const INTERFACE_ID: &'static str = "chromaturm:factions/npc-boundary-crossed@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:factions/npc-boundary-crossed@0.1.0|NpcBoundaryCrossedEvent(ent,dir,prev,new,base)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(20);
        write_entity(&mut out, self.entity_id);
        out.push(self.direction.as_u8());
        out.push(self.previous_tier.as_u8());
        out.push(self.new_tier.as_u8());
        write_opt_u64(&mut out, self.base_id.map(FactionBaseId::as_u64));
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let entity_id = r.read_entity()?;
        let direction = BoundaryDirection::from_u8(r.read_u8()?)?;
        let previous_tier = NpcSimTier::from_u8(r.read_u8()?)?;
        let new_tier = NpcSimTier::from_u8(r.read_u8()?)?;
        let base_id = r.read_opt_u64()?.map(FactionBaseId::from_u64);
        r.finish()?;
        Ok(Self {
            entity_id,
            direction,
            previous_tier,
            new_tier,
            base_id,
        })
    }
}
