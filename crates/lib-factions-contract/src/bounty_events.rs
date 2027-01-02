//! Tier 4 Public Bounty Network & Megacorp Basement Breach events published by `slice-factions`.

use chromaturm_slice_sdk::{CodecError, EntityId, SliceContractEvent, fnv1a_64_str};

use crate::bounty::{BountyCondition, BountyId, BountyTurnInRejectReason, RescueQuestId};
use crate::codec::{
    ByteReader, write_entity, write_opt_entity, write_opt_u64, write_str, write_u32, write_u64,
};
use crate::megacorp::VaultBreachMethod;
use crate::types::{FactionBaseId, FactionId};

/// Emitted whenever a bounty is posted to the Public Bounty Board.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BountyPostedEvent {
    pub bounty_id: BountyId,
    pub issuer_faction: FactionId,
    pub target_pawn: EntityId,
    pub target_faceplate_id: String,
    pub amount_credits: u32,
    pub condition: BountyCondition,
    pub reason: String,
}

impl SliceContractEvent for BountyPostedEvent {
    const INTERFACE_ID: &'static str = "chromaturm:factions/bounty-posted@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:factions/bounty-posted@0.1.0|BountyPostedEvent(id,issuer,target,fp,amt,cond,reason)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(64);
        write_u64(&mut out, self.bounty_id.as_u64());
        write_u64(&mut out, self.issuer_faction.as_u64());
        write_entity(&mut out, self.target_pawn);
        write_str(&mut out, &self.target_faceplate_id);
        write_u32(&mut out, self.amount_credits);
        out.push(self.condition.as_u8());
        write_str(&mut out, &self.reason);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let bounty_id = BountyId::from_u64(r.read_u64()?);
        let issuer_faction = FactionId::from_u64(r.read_u64()?);
        let target_pawn = r.read_entity()?;
        let target_faceplate_id = r.read_str()?;
        let amount_credits = r.read_u32()?;
        let condition = BountyCondition::from_u8(r.read_u8()?)?;
        let reason = r.read_str()?;
        r.finish()?;
        Ok(Self {
            bounty_id,
            issuer_faction,
            target_pawn,
            target_faceplate_id,
            amount_credits,
            condition,
            reason,
        })
    }
}

/// Emitted when a hunter captures a bounty target and begins hauling them toward a kiosk.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BountyTargetCapturedEvent {
    pub bounty_id: BountyId,
    pub hunter_id: EntityId,
    pub target_pawn: EntityId,
    pub destination_kiosk: Option<EntityId>,
}

impl SliceContractEvent for BountyTargetCapturedEvent {
    const INTERFACE_ID: &'static str = "chromaturm:factions/bounty-target-captured@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:factions/bounty-target-captured@0.1.0|BountyTargetCapturedEvent(bid,hunter,target,kiosk)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(33);
        write_u64(&mut out, self.bounty_id.as_u64());
        write_entity(&mut out, self.hunter_id);
        write_entity(&mut out, self.target_pawn);
        write_opt_entity(&mut out, self.destination_kiosk);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let bounty_id = BountyId::from_u64(r.read_u64()?);
        let hunter_id = r.read_entity()?;
        let target_pawn = r.read_entity()?;
        let destination_kiosk = r.read_opt_entity()?;
        r.finish()?;
        Ok(Self {
            bounty_id,
            hunter_id,
            target_pawn,
            destination_kiosk,
        })
    }
}

/// Emitted when a player ambushes a hunter mid-transit and frees the captured pawn before drop-off.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BountyTransitAmbushRescuedEvent {
    pub bounty_id: BountyId,
    pub rescuer_id: EntityId,
    pub target_pawn: EntityId,
}

impl SliceContractEvent for BountyTransitAmbushRescuedEvent {
    const INTERFACE_ID: &'static str = "chromaturm:factions/bounty-transit-rescued@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:factions/bounty-transit-rescued@0.1.0|BountyTransitAmbushRescuedEvent(bid,rescuer,target)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(24);
        write_u64(&mut out, self.bounty_id.as_u64());
        write_entity(&mut out, self.rescuer_id);
        write_entity(&mut out, self.target_pawn);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let bounty_id = BountyId::from_u64(r.read_u64()?);
        let rescuer_id = r.read_entity()?;
        let target_pawn = r.read_entity()?;
        r.finish()?;
        Ok(Self {
            bounty_id,
            rescuer_id,
            target_pawn,
        })
    }
}

/// Emitted when a bounty is turned in at a Bounty Vending Machine drop-chute kiosk.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BountyTurnedInEvent {
    pub bounty_id: BountyId,
    pub kiosk_id: EntityId,
    pub claimant_id: EntityId,
    pub target_pawn: EntityId,
    pub issuer_faction: FactionId,
    pub payout_credits: u32,
    pub delivered_alive: bool,
    pub holding_cell_base_id: Option<FactionBaseId>,
}

impl SliceContractEvent for BountyTurnedInEvent {
    const INTERFACE_ID: &'static str = "chromaturm:factions/bounty-turned-in@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:factions/bounty-turned-in@0.1.0|BountyTurnedInEvent(bid,kiosk,claimant,target,issuer,pay,alive,base)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(54);
        write_u64(&mut out, self.bounty_id.as_u64());
        write_entity(&mut out, self.kiosk_id);
        write_entity(&mut out, self.claimant_id);
        write_entity(&mut out, self.target_pawn);
        write_u64(&mut out, self.issuer_faction.as_u64());
        write_u32(&mut out, self.payout_credits);
        out.push(u8::from(self.delivered_alive));
        write_opt_u64(
            &mut out,
            self.holding_cell_base_id.map(FactionBaseId::as_u64),
        );
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let bounty_id = BountyId::from_u64(r.read_u64()?);
        let kiosk_id = r.read_entity()?;
        let claimant_id = r.read_entity()?;
        let target_pawn = r.read_entity()?;
        let issuer_faction = FactionId::from_u64(r.read_u64()?);
        let payout_credits = r.read_u32()?;
        let delivered_alive = r.read_bool()?;
        let holding_cell_base_id = r.read_opt_u64()?.map(FactionBaseId::from_u64);
        r.finish()?;
        Ok(Self {
            bounty_id,
            kiosk_id,
            claimant_id,
            target_pawn,
            issuer_faction,
            payout_credits,
            delivered_alive,
            holding_cell_base_id,
        })
    }
}

/// Emitted when a Bounty Vending Machine rejects a turn-in (e.g. `Alive` bounty delivered dead).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BountyTurnInRejectedEvent {
    pub bounty_id: BountyId,
    pub kiosk_id: EntityId,
    pub reason: BountyTurnInRejectReason,
}

impl SliceContractEvent for BountyTurnInRejectedEvent {
    const INTERFACE_ID: &'static str = "chromaturm:factions/bounty-turnin-rejected@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:factions/bounty-turnin-rejected@0.1.0|BountyTurnInRejectedEvent(bid,kiosk,reason)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(17);
        write_u64(&mut out, self.bounty_id.as_u64());
        write_entity(&mut out, self.kiosk_id);
        out.push(self.reason.as_u8());
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let bounty_id = BountyId::from_u64(r.read_u64()?);
        let kiosk_id = r.read_entity()?;
        let reason = BountyTurnInRejectReason::from_u8(r.read_u8()?)?;
        r.finish()?;
        Ok(Self {
            bounty_id,
            kiosk_id,
            reason,
        })
    }
}

/// Emitted when an `Alive` kiosk turn-in transfers a pawn to a Megacorp holding cell and
/// auto-generates a `"Rescue <Pawn>"` quest pointing to the Megacorp building (NOT the exact room).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RescueQuestGeneratedEvent {
    pub quest_id: RescueQuestId,
    pub target_pawn: EntityId,
    pub pawn_display_name: String,
    pub megacorp_faction_id: FactionId,
    pub megacorp_base_id: Option<FactionBaseId>,
    pub exact_room_revealed: bool,
}

impl SliceContractEvent for RescueQuestGeneratedEvent {
    const INTERFACE_ID: &'static str = "chromaturm:factions/rescue-quest-generated@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:factions/rescue-quest-generated@0.1.0|RescueQuestGeneratedEvent(qid,pawn,name,corp,base,exact)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(48);
        write_u64(&mut out, self.quest_id.as_u64());
        write_entity(&mut out, self.target_pawn);
        write_str(&mut out, &self.pawn_display_name);
        write_u64(&mut out, self.megacorp_faction_id.as_u64());
        write_opt_u64(&mut out, self.megacorp_base_id.map(FactionBaseId::as_u64));
        out.push(u8::from(self.exact_room_revealed));
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let quest_id = RescueQuestId::from_u64(r.read_u64()?);
        let target_pawn = r.read_entity()?;
        let pawn_display_name = r.read_str()?;
        let megacorp_faction_id = FactionId::from_u64(r.read_u64()?);
        let megacorp_base_id = r.read_opt_u64()?.map(FactionBaseId::from_u64);
        let exact_room_revealed = r.read_bool()?;
        r.finish()?;
        Ok(Self {
            quest_id,
            target_pawn,
            pawn_display_name,
            megacorp_faction_id,
            megacorp_base_id,
            exact_room_revealed,
        })
    }
}

/// Emitted when a `"Rescue <Pawn>"` quest is completed and the detainee is freed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RescueQuestCompletedEvent {
    pub quest_id: RescueQuestId,
    pub target_pawn: EntityId,
    pub rescuer_id: EntityId,
}

impl SliceContractEvent for RescueQuestCompletedEvent {
    const INTERFACE_ID: &'static str = "chromaturm:factions/rescue-quest-completed@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:factions/rescue-quest-completed@0.1.0|RescueQuestCompletedEvent(qid,pawn,rescuer)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(24);
        write_u64(&mut out, self.quest_id.as_u64());
        write_entity(&mut out, self.target_pawn);
        write_entity(&mut out, self.rescuer_id);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let quest_id = RescueQuestId::from_u64(r.read_u64()?);
        let target_pawn = r.read_entity()?;
        let rescuer_id = r.read_entity()?;
        r.finish()?;
        Ok(Self {
            quest_id,
            target_pawn,
            rescuer_id,
        })
    }
}

/// Emitted when automated Megacorp camera ID is evaluated against a pawn's faceplate tags (`#68`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CameraIdEvaluatedEvent {
    pub camera_faction: FactionId,
    pub target_pawn: EntityId,
    pub has_clean_faceplate: bool,
    pub identification_ticks: u64,
}

impl SliceContractEvent for CameraIdEvaluatedEvent {
    const INTERFACE_ID: &'static str = "chromaturm:factions/camera-id-evaluated@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:factions/camera-id-evaluated@0.1.0|CameraIdEvaluatedEvent(fac,pawn,clean,ticks)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(25);
        write_u64(&mut out, self.camera_faction.as_u64());
        write_entity(&mut out, self.target_pawn);
        out.push(u8::from(self.has_clean_faceplate));
        write_u64(&mut out, self.identification_ticks);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let camera_faction = FactionId::from_u64(r.read_u64()?);
        let target_pawn = r.read_entity()?;
        let has_clean_faceplate = r.read_bool()?;
        let identification_ticks = r.read_u64()?;
        r.finish()?;
        Ok(Self {
            camera_faction,
            target_pawn,
            has_clean_faceplate,
            identification_ticks,
        })
    }
}

/// Emitted when a failed Path A vault brute hack fires a Faction Bounty Pulse onto the Public Board.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FactionBountyPulseEvent {
    pub base_id: FactionBaseId,
    pub faction_id: FactionId,
    pub target_pawn: EntityId,
    pub bounty_id: BountyId,
    pub amount_credits: u32,
}

impl SliceContractEvent for FactionBountyPulseEvent {
    const INTERFACE_ID: &'static str = "chromaturm:factions/faction-bounty-pulse@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:factions/faction-bounty-pulse@0.1.0|FactionBountyPulseEvent(base,fac,pawn,bid,amt)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(36);
        write_u64(&mut out, self.base_id.as_u64());
        write_u64(&mut out, self.faction_id.as_u64());
        write_entity(&mut out, self.target_pawn);
        write_u64(&mut out, self.bounty_id.as_u64());
        write_u32(&mut out, self.amount_credits);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let base_id = FactionBaseId::from_u64(r.read_u64()?);
        let faction_id = FactionId::from_u64(r.read_u64()?);
        let target_pawn = r.read_entity()?;
        let bounty_id = BountyId::from_u64(r.read_u64()?);
        let amount_credits = r.read_u32()?;
        r.finish()?;
        Ok(Self {
            base_id,
            faction_id,
            target_pawn,
            bounty_id,
            amount_credits,
        })
    }
}

/// Emitted when a Megacorp basement vault is unsealed via Path A (Brute Hack) or Path B (Keystick Heist).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VaultUnsealedEvent {
    pub base_id: FactionBaseId,
    pub faction_id: FactionId,
    pub method: VaultBreachMethod,
    pub actor_id: EntityId,
}

impl SliceContractEvent for VaultUnsealedEvent {
    const INTERFACE_ID: &'static str = "chromaturm:factions/vault-unsealed@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:factions/vault-unsealed@0.1.0|VaultUnsealedEvent(base,fac,method,actor)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(25);
        write_u64(&mut out, self.base_id.as_u64());
        write_u64(&mut out, self.faction_id.as_u64());
        out.push(self.method.as_u8());
        write_entity(&mut out, self.actor_id);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let base_id = FactionBaseId::from_u64(r.read_u64()?);
        let faction_id = FactionId::from_u64(r.read_u64()?);
        let method = VaultBreachMethod::from_u8(r.read_u8()?)?;
        let actor_id = r.read_entity()?;
        r.finish()?;
        Ok(Self {
            base_id,
            faction_id,
            method,
            actor_id,
        })
    }
}

/// Emitted when a penthouse Boss Keystick is looted/acquired by an actor (Path B).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeystickAcquiredEvent {
    pub base_id: FactionBaseId,
    pub faction_id: FactionId,
    pub actor_id: EntityId,
    pub keystick_id: EntityId,
}

impl SliceContractEvent for KeystickAcquiredEvent {
    const INTERFACE_ID: &'static str = "chromaturm:factions/keystick-acquired@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:factions/keystick-acquired@0.1.0|KeystickAcquiredEvent(base,fac,actor,key)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(32);
        write_u64(&mut out, self.base_id.as_u64());
        write_u64(&mut out, self.faction_id.as_u64());
        write_entity(&mut out, self.actor_id);
        write_entity(&mut out, self.keystick_id);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let base_id = FactionBaseId::from_u64(r.read_u64()?);
        let faction_id = FactionId::from_u64(r.read_u64()?);
        let actor_id = r.read_entity()?;
        let keystick_id = r.read_entity()?;
        r.finish()?;
        Ok(Self {
            base_id,
            faction_id,
            actor_id,
            keystick_id,
        })
    }
}
