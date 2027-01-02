//! Tier 4 Public Bounty Network commands handled by `slice-factions`.

use chromaturm_slice_sdk::{CodecError, EntityId, SliceContractCommand, VoxelPos, fnv1a_64_str};

use crate::bounty::{BountyCondition, BountyId, RescueQuestId};
use crate::codec::{
    ByteReader, write_entity, write_opt_entity, write_opt_str, write_opt_u64, write_str, write_u32,
    write_u64, write_voxel,
};
use crate::types::FactionId;

/// Tier 4 command posting a new bounty to the Public Bounty Board.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PostBountyCmd {
    pub issuer_faction: FactionId,
    pub target_pawn: EntityId,
    /// Optional explicit faceplate ID (`#31`/`#68`); falls back to provenance/entity ID if omitted.
    pub target_faceplate_id: Option<String>,
    pub amount_credits: u32,
    pub condition: BountyCondition,
    pub reason: String,
}

impl SliceContractCommand for PostBountyCmd {
    const INTERFACE_ID: &'static str = "chromaturm:factions/post-bounty@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:factions/post-bounty@0.1.0|PostBountyCmd(issuer,target,faceplate,amt,cond,reason)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(64);
        write_u64(&mut out, self.issuer_faction.as_u64());
        write_entity(&mut out, self.target_pawn);
        write_opt_str(&mut out, self.target_faceplate_id.as_deref());
        write_u32(&mut out, self.amount_credits);
        out.push(self.condition.as_u8());
        write_str(&mut out, &self.reason);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let issuer_faction = FactionId::from_u64(r.read_u64()?);
        let target_pawn = r.read_entity()?;
        let target_faceplate_id = r.read_opt_str()?;
        let amount_credits = r.read_u32()?;
        let condition = BountyCondition::from_u8(r.read_u8()?)?;
        let reason = r.read_str()?;
        r.finish()?;
        Ok(Self {
            issuer_faction,
            target_pawn,
            target_faceplate_id,
            amount_credits,
            condition,
            reason,
        })
    }
}

/// Tier 4 command cancelling an active bounty on the Public Bounty Board.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CancelBountyCmd {
    pub bounty_id: BountyId,
}

impl SliceContractCommand for CancelBountyCmd {
    const INTERFACE_ID: &'static str = "chromaturm:factions/cancel-bounty@0.1.0";
    const SCHEMA_HASH: u64 =
        fnv1a_64_str("chromaturm:factions/cancel-bounty@0.1.0|CancelBountyCmd(id:u64)");

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(8);
        write_u64(&mut out, self.bounty_id.as_u64());
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let bounty_id = BountyId::from_u64(r.read_u64()?);
        r.finish()?;
        Ok(Self { bounty_id })
    }
}

/// Tier 4 command registering a Bounty Vending Machine drop-chute kiosk (`#35` + `#25`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegisterBountyKioskCmd {
    pub kiosk_id: EntityId,
    pub label: String,
    pub pos: VoxelPos,
    pub linked_tube_network: Option<u64>,
    pub linked_megacorp: Option<FactionId>,
}

impl SliceContractCommand for RegisterBountyKioskCmd {
    const INTERFACE_ID: &'static str = "chromaturm:factions/register-bounty-kiosk@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:factions/register-bounty-kiosk@0.1.0|RegisterBountyKioskCmd(kiosk,label,pos,tube,corp)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(48);
        write_entity(&mut out, self.kiosk_id);
        write_str(&mut out, &self.label);
        write_voxel(&mut out, self.pos);
        write_opt_u64(&mut out, self.linked_tube_network);
        write_opt_u64(&mut out, self.linked_megacorp.map(FactionId::as_u64));
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let kiosk_id = r.read_entity()?;
        let label = r.read_str()?;
        let pos = r.read_voxel()?;
        let linked_tube_network = r.read_opt_u64()?;
        let linked_megacorp = r.read_opt_u64()?.map(FactionId::from_u64);
        r.finish()?;
        Ok(Self {
            kiosk_id,
            label,
            pos,
            linked_tube_network,
            linked_megacorp,
        })
    }
}

/// Tier 4 command marking a bounty target as subdued/captured and hauled mid-transit (`#59`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CaptureBountyTargetCmd {
    pub bounty_id: BountyId,
    pub hunter_id: EntityId,
    pub target_pawn: EntityId,
    pub destination_kiosk: Option<EntityId>,
}

impl SliceContractCommand for CaptureBountyTargetCmd {
    const INTERFACE_ID: &'static str = "chromaturm:factions/capture-bounty-target@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:factions/capture-bounty-target@0.1.0|CaptureBountyTargetCmd(bid,hunter,target,kiosk)",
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

/// Tier 4 command ambushing a hunter mid-transit to free a captured pawn before kiosk drop-off.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AmbushRescueInTransitCmd {
    pub bounty_id: BountyId,
    pub rescuer_id: EntityId,
    pub target_pawn: EntityId,
}

impl SliceContractCommand for AmbushRescueInTransitCmd {
    const INTERFACE_ID: &'static str = "chromaturm:factions/ambush-rescue-transit@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:factions/ambush-rescue-transit@0.1.0|AmbushRescueInTransitCmd(bid,rescuer,target)",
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

/// Tier 4 command turning in a bounty at a Bounty Vending Machine drop-chute kiosk.
///
/// Scans faceplate (for `Alive`/`DeadOrAlive`) or proof of kill (for `Dead`/`DeadOrAlive`),
/// dispenses credits on the spot, and when `delivered_alive == true` transfers the pawn to
/// the winning Megacorp's holding cell and auto-generates a `"Rescue <Pawn>"` quest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubmitBountyAtKioskCmd {
    pub bounty_id: BountyId,
    pub kiosk_id: EntityId,
    pub claimant_id: EntityId,
    pub target_pawn: EntityId,
    pub delivered_alive: bool,
    pub scanned_faceplate_id: Option<String>,
    pub proof_of_kill_entity: Option<EntityId>,
}

impl SliceContractCommand for SubmitBountyAtKioskCmd {
    const INTERFACE_ID: &'static str = "chromaturm:factions/submit-bounty-kiosk@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:factions/submit-bounty-kiosk@0.1.0|SubmitBountyAtKioskCmd(bid,kiosk,claimant,target,alive,fp,proof)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(64);
        write_u64(&mut out, self.bounty_id.as_u64());
        write_entity(&mut out, self.kiosk_id);
        write_entity(&mut out, self.claimant_id);
        write_entity(&mut out, self.target_pawn);
        out.push(u8::from(self.delivered_alive));
        write_opt_str(&mut out, self.scanned_faceplate_id.as_deref());
        write_opt_entity(&mut out, self.proof_of_kill_entity);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let bounty_id = BountyId::from_u64(r.read_u64()?);
        let kiosk_id = r.read_entity()?;
        let claimant_id = r.read_entity()?;
        let target_pawn = r.read_entity()?;
        let delivered_alive = r.read_bool()?;
        let scanned_faceplate_id = r.read_opt_str()?;
        let proof_of_kill_entity = r.read_opt_entity()?;
        r.finish()?;
        Ok(Self {
            bounty_id,
            kiosk_id,
            claimant_id,
            target_pawn,
            delivered_alive,
            scanned_faceplate_id,
            proof_of_kill_entity,
        })
    }
}

/// Tier 4 command completing a `"Rescue <Pawn>"` quest by freeing the detainee from the holding cell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CompleteRescueQuestCmd {
    pub quest_id: RescueQuestId,
    pub rescuer_id: EntityId,
}

impl SliceContractCommand for CompleteRescueQuestCmd {
    const INTERFACE_ID: &'static str = "chromaturm:factions/complete-rescue-quest@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:factions/complete-rescue-quest@0.1.0|CompleteRescueQuestCmd(qid,rescuer)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(16);
        write_u64(&mut out, self.quest_id.as_u64());
        write_entity(&mut out, self.rescuer_id);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let quest_id = RescueQuestId::from_u64(r.read_u64()?);
        let rescuer_id = r.read_entity()?;
        r.finish()?;
        Ok(Self {
            quest_id,
            rescuer_id,
        })
    }
}

/// Tier 4 starter breakout hook (`#57` + `#66`): sleeping starter thugs complete a call-in,
/// posting a small local `Alive` bounty instead of a numeric reputation penalty.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReportStarterThugCallInCmd {
    pub faction_id: FactionId,
    pub target_pawn: EntityId,
    pub caller_thug_id: EntityId,
    pub reason: String,
}

impl SliceContractCommand for ReportStarterThugCallInCmd {
    const INTERFACE_ID: &'static str = "chromaturm:factions/starter-thug-callin@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:factions/starter-thug-callin@0.1.0|ReportStarterThugCallInCmd(fac,target,caller,reason)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(48);
        write_u64(&mut out, self.faction_id.as_u64());
        write_entity(&mut out, self.target_pawn);
        write_entity(&mut out, self.caller_thug_id);
        write_str(&mut out, &self.reason);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let faction_id = FactionId::from_u64(r.read_u64()?);
        let target_pawn = r.read_entity()?;
        let caller_thug_id = r.read_entity()?;
        let reason = r.read_str()?;
        r.finish()?;
        Ok(Self {
            faction_id,
            target_pawn,
            caller_thug_id,
            reason,
        })
    }
}

/// Tier 4 faceplate counterplay hook (`#68` + `#66`): evaluates automated Megacorp camera ID
/// delay against open entity tags (`"clean_faceplate"` / `"forged_faceplate"`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EvaluateCameraIdCmd {
    pub camera_faction: FactionId,
    pub target_pawn: EntityId,
}

impl SliceContractCommand for EvaluateCameraIdCmd {
    const INTERFACE_ID: &'static str = "chromaturm:factions/evaluate-camera-id@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:factions/evaluate-camera-id@0.1.0|EvaluateCameraIdCmd(fac,target)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(16);
        write_u64(&mut out, self.camera_faction.as_u64());
        write_entity(&mut out, self.target_pawn);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let camera_faction = FactionId::from_u64(r.read_u64()?);
        let target_pawn = r.read_entity()?;
        r.finish()?;
        Ok(Self {
            camera_faction,
            target_pawn,
        })
    }
}
