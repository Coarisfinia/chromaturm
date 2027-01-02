//! Public Bounty Network domain types: bounties, Bounty Vending Machine kiosks,
//! mid-transit captures, holding cells, `"Rescue <Pawn>"` quests, and faceplate camera ID.

use chromaturm_slice_sdk::{CodecError, EntityId, VoxelPos};

use crate::codec::{
    ByteReader, write_entity, write_opt_entity, write_opt_u64, write_str, write_u32, write_u64,
    write_voxel,
};
use crate::types::{BasePerimeterBounds, FactionBaseId, FactionId, FactionKind};

/// Default small local `Alive` bounty posted when starter thugs complete a call-in.
pub const DEFAULT_STARTER_CALLIN_BOUNTY_CREDITS: u32 = 150;

/// Default Megacorp `Alive` bounty posted on a failed basement vault brute-hack pulse.
pub const DEFAULT_VAULT_PULSE_BOUNTY_CREDITS: u32 = 800;

/// Ticks required for automated Megacorp cameras to identify a stock/registered faceplate.
pub const CAMERA_ID_TICKS_REGISTERED_FACEPLATE: u64 = 1;

/// Ticks required for visual recognition when a pawn wears a player-made clean faceplate (`#68`).
pub const CAMERA_ID_TICKS_CLEAN_FACEPLATE: u64 = 12;

/// Maximum bounties serialized in [`crate::FactionsSummarySnapshot`].
pub const MAX_BOUNTIES_IN_SNAPSHOT: usize = 256;

/// Maximum bounty kiosks serialized in [`crate::FactionsSummarySnapshot`].
pub const MAX_KIOSKS_IN_SNAPSHOT: usize = 64;

/// Maximum rescue quests serialized in [`crate::FactionsSummarySnapshot`].
pub const MAX_RESCUE_QUESTS_IN_SNAPSHOT: usize = 64;

/// Maximum holding cell detainees serialized in [`crate::FactionsSummarySnapshot`].
pub const MAX_HOLDING_CELLS_IN_SNAPSHOT: usize = 64;

/// Strongly typed 64-bit deterministic identifier for a public bounty.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct BountyId(pub u64);

impl BountyId {
    pub const fn new(raw: u64) -> Self {
        Self(raw)
    }

    pub const fn as_u64(self) -> u64 {
        self.0
    }

    pub const fn from_u64(raw: u64) -> Self {
        Self(raw)
    }
}

/// Strongly typed 64-bit deterministic identifier for a generated `"Rescue <Pawn>"` quest.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct RescueQuestId(pub u64);

impl RescueQuestId {
    pub const fn new(raw: u64) -> Self {
        Self(raw)
    }

    pub const fn as_u64(self) -> u64 {
        self.0
    }

    pub const fn from_u64(raw: u64) -> Self {
        Self(raw)
    }
}

/// Delivery condition for a Public Bounty Board contract.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
#[repr(u8)]
pub enum BountyCondition {
    /// Target must be delivered alive (Megacorp default for vat-asset interrogation/dissection).
    #[default]
    Alive = 0,
    /// Proof of kill required (e.g. assassinating a rival boss).
    Dead = 1,
    /// Either live capture or proof of kill qualifies (e.g. boss kill / vat destruction).
    DeadOrAlive = 2,
}

impl BountyCondition {
    pub const fn as_u8(self) -> u8 {
        self as u8
    }

    pub const fn from_u8(raw: u8) -> Result<Self, CodecError> {
        match raw {
            0 => Ok(Self::Alive),
            1 => Ok(Self::Dead),
            2 => Ok(Self::DeadOrAlive),
            _ => Err(CodecError::InvalidValue(
                "unknown BountyCondition discriminant",
            )),
        }
    }

    /// Default bounty condition for a given faction kind (Megacorps default to `Alive`).
    pub const fn default_for_faction_kind(kind: FactionKind) -> Self {
        match kind {
            FactionKind::Megacorp | FactionKind::Gang => Self::Alive,
            FactionKind::RogueBots | FactionKind::WildCyberfauna => Self::DeadOrAlive,
        }
    }

    pub const fn accepts_delivery(self, delivered_alive: bool) -> bool {
        match self {
            Self::Alive => delivered_alive,
            Self::Dead => !delivered_alive,
            Self::DeadOrAlive => true,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Alive => "ALIVE",
            Self::Dead => "DEAD",
            Self::DeadOrAlive => "DEAD OR ALIVE",
        }
    }
}

/// Lifecycle state of one Public Bounty Board contract.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub enum BountyStatus {
    /// Open on the Public Bounty Board; visible to all factions, hunters, and the player.
    #[default]
    Active,
    /// Hunter has subdued/captured the target and is hauling them across streets/sky-lanes.
    InTransit {
        hunter_id: EntityId,
        destination_kiosk: Option<EntityId>,
    },
    /// Claimed at a Bounty Vending Machine drop-chute kiosk.
    TurnedIn {
        claimant_id: EntityId,
        kiosk_id: EntityId,
    },
    /// Cancelled or superseded.
    Cancelled,
}

impl BountyStatus {
    pub const fn is_open(self) -> bool {
        matches!(self, Self::Active | Self::InTransit { .. })
    }

    pub fn encode_into(self, out: &mut Vec<u8>) {
        match self {
            Self::Active => out.push(0),
            Self::InTransit {
                hunter_id,
                destination_kiosk,
            } => {
                out.push(1);
                write_entity(out, hunter_id);
                write_opt_entity(out, destination_kiosk);
            }
            Self::TurnedIn {
                claimant_id,
                kiosk_id,
            } => {
                out.push(2);
                write_entity(out, claimant_id);
                write_entity(out, kiosk_id);
            }
            Self::Cancelled => out.push(3),
        }
    }

    pub fn decode_from(r: &mut ByteReader<'_>) -> Result<Self, CodecError> {
        match r.read_u8()? {
            0 => Ok(Self::Active),
            1 => Ok(Self::InTransit {
                hunter_id: r.read_entity()?,
                destination_kiosk: r.read_opt_entity()?,
            }),
            2 => Ok(Self::TurnedIn {
                claimant_id: r.read_entity()?,
                kiosk_id: r.read_entity()?,
            }),
            3 => Ok(Self::Cancelled),
            _ => Err(CodecError::InvalidValue(
                "unknown BountyStatus discriminant",
            )),
        }
    }
}

/// Public Bounty Board entry visible to every faction, hunter, and the player.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BountyRecord {
    pub id: BountyId,
    pub issuer_faction: FactionId,
    pub target_pawn: EntityId,
    /// Faceplate / provenance ID linked to `#31` & `#68`.
    pub target_faceplate_id: String,
    pub amount_credits: u32,
    pub condition: BountyCondition,
    pub reason: String,
    pub status: BountyStatus,
    pub posted_tick: u64,
}

impl BountyRecord {
    pub fn encode_into(&self, out: &mut Vec<u8>) {
        write_u64(out, self.id.as_u64());
        write_u64(out, self.issuer_faction.as_u64());
        write_entity(out, self.target_pawn);
        write_str(out, &self.target_faceplate_id);
        write_u32(out, self.amount_credits);
        out.push(self.condition.as_u8());
        write_str(out, &self.reason);
        self.status.encode_into(out);
        write_u64(out, self.posted_tick);
    }

    pub fn decode_from(r: &mut ByteReader<'_>) -> Result<Self, CodecError> {
        Ok(Self {
            id: BountyId::from_u64(r.read_u64()?),
            issuer_faction: FactionId::from_u64(r.read_u64()?),
            target_pawn: r.read_entity()?,
            target_faceplate_id: r.read_str()?,
            amount_credits: r.read_u32()?,
            condition: BountyCondition::from_u8(r.read_u8()?)?,
            reason: r.read_str()?,
            status: BountyStatus::decode_from(r)?,
            posted_tick: r.read_u64()?,
        })
    }
}

/// Reason a Bounty Vending Machine turn-in was safely rejected.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u8)]
pub enum BountyTurnInRejectReason {
    BountyNotFound = 0,
    BountyNotOpen = 1,
    KioskNotFound = 2,
    TargetMismatch = 3,
    ConditionMismatch = 4,
    MissingProofOrFaceplate = 5,
}

impl BountyTurnInRejectReason {
    pub const fn as_u8(self) -> u8 {
        self as u8
    }

    pub const fn from_u8(raw: u8) -> Result<Self, CodecError> {
        match raw {
            0 => Ok(Self::BountyNotFound),
            1 => Ok(Self::BountyNotOpen),
            2 => Ok(Self::KioskNotFound),
            3 => Ok(Self::TargetMismatch),
            4 => Ok(Self::ConditionMismatch),
            5 => Ok(Self::MissingProofOrFaceplate),
            _ => Err(CodecError::InvalidValue(
                "unknown BountyTurnInRejectReason discriminant",
            )),
        }
    }
}

/// Snapshot of a registered Bounty Vending Machine drop-chute kiosk (`#35` + `#25`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BountyKioskSnapshot {
    pub kiosk_id: EntityId,
    pub label: String,
    pub pos: VoxelPos,
    pub linked_tube_network: Option<u64>,
    pub linked_megacorp: Option<FactionId>,
    pub total_turn_ins: u32,
    pub total_credits_dispensed: u64,
}

impl BountyKioskSnapshot {
    pub fn encode_into(&self, out: &mut Vec<u8>) {
        write_entity(out, self.kiosk_id);
        write_str(out, &self.label);
        write_voxel(out, self.pos);
        write_opt_u64(out, self.linked_tube_network);
        write_opt_u64(out, self.linked_megacorp.map(FactionId::as_u64));
        write_u32(out, self.total_turn_ins);
        write_u64(out, self.total_credits_dispensed);
    }

    pub fn decode_from(r: &mut ByteReader<'_>) -> Result<Self, CodecError> {
        Ok(Self {
            kiosk_id: r.read_entity()?,
            label: r.read_str()?,
            pos: r.read_voxel()?,
            linked_tube_network: r.read_opt_u64()?,
            linked_megacorp: r.read_opt_u64()?.map(FactionId::from_u64),
            total_turn_ins: r.read_u32()?,
            total_credits_dispensed: r.read_u64()?,
        })
    }
}

/// Lifecycle state of an auto-generated `"Rescue <Pawn>"` quest.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
#[repr(u8)]
pub enum RescueQuestStatus {
    #[default]
    Active = 0,
    Completed = 1,
}

impl RescueQuestStatus {
    pub const fn as_u8(self) -> u8 {
        self as u8
    }

    pub const fn from_u8(raw: u8) -> Result<Self, CodecError> {
        match raw {
            0 => Ok(Self::Active),
            1 => Ok(Self::Completed),
            _ => Err(CodecError::InvalidValue(
                "unknown RescueQuestStatus discriminant",
            )),
        }
    }
}

/// Read-only snapshot of a `"Rescue <Pawn>"` quest generated when a pawn is turned in `Alive`.
///
/// Points to the **Megacorp building** (`megacorp_base_id` / `building_bounds`),
/// **NOT the exact room** (`exact_room_revealed == false` initially).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RescueQuestSnapshot {
    pub quest_id: RescueQuestId,
    pub target_pawn: EntityId,
    pub pawn_display_name: String,
    pub megacorp_faction_id: FactionId,
    pub megacorp_name: String,
    pub megacorp_base_id: Option<FactionBaseId>,
    pub building_bounds: Option<BasePerimeterBounds>,
    pub exact_room_revealed: bool,
    pub status: RescueQuestStatus,
}

impl RescueQuestSnapshot {
    pub fn encode_into(&self, out: &mut Vec<u8>) {
        write_u64(out, self.quest_id.as_u64());
        write_entity(out, self.target_pawn);
        write_str(out, &self.pawn_display_name);
        write_u64(out, self.megacorp_faction_id.as_u64());
        write_str(out, &self.megacorp_name);
        write_opt_u64(out, self.megacorp_base_id.map(FactionBaseId::as_u64));
        match self.building_bounds {
            Some(b) => {
                out.push(1);
                b.encode_into(out);
            }
            None => out.push(0),
        }
        out.push(u8::from(self.exact_room_revealed));
        out.push(self.status.as_u8());
    }

    pub fn decode_from(r: &mut ByteReader<'_>) -> Result<Self, CodecError> {
        let quest_id = RescueQuestId::from_u64(r.read_u64()?);
        let target_pawn = r.read_entity()?;
        let pawn_display_name = r.read_str()?;
        let megacorp_faction_id = FactionId::from_u64(r.read_u64()?);
        let megacorp_name = r.read_str()?;
        let megacorp_base_id = r.read_opt_u64()?.map(FactionBaseId::from_u64);
        let building_bounds = if r.read_bool()? {
            Some(BasePerimeterBounds::decode_from(r)?)
        } else {
            None
        };
        let exact_room_revealed = r.read_bool()?;
        let status = RescueQuestStatus::from_u8(r.read_u8()?)?;
        Ok(Self {
            quest_id,
            target_pawn,
            pawn_display_name,
            megacorp_faction_id,
            megacorp_name,
            megacorp_base_id,
            building_bounds,
            exact_room_revealed,
            status,
        })
    }
}

/// Snapshot of a captured pawn held alive in a Megacorp tower holding cell (never deleted).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HoldingCellSnapshot {
    pub pawn_id: EntityId,
    pub holding_faction: FactionId,
    pub holding_base_id: Option<FactionBaseId>,
    pub transferred_tick: u64,
    pub rescue_quest_id: RescueQuestId,
}

impl HoldingCellSnapshot {
    pub fn encode_into(&self, out: &mut Vec<u8>) {
        write_entity(out, self.pawn_id);
        write_u64(out, self.holding_faction.as_u64());
        write_opt_u64(out, self.holding_base_id.map(FactionBaseId::as_u64));
        write_u64(out, self.transferred_tick);
        write_u64(out, self.rescue_quest_id.as_u64());
    }

    pub fn decode_from(r: &mut ByteReader<'_>) -> Result<Self, CodecError> {
        Ok(Self {
            pawn_id: r.read_entity()?,
            holding_faction: FactionId::from_u64(r.read_u64()?),
            holding_base_id: r.read_opt_u64()?.map(FactionBaseId::from_u64),
            transferred_tick: r.read_u64()?,
            rescue_quest_id: RescueQuestId::from_u64(r.read_u64()?),
        })
    }
}

/// Pure deterministic camera identification delay for faceplate counterplay (`#68`).
///
/// Player-made clean faceplates (`"clean_faceplate"` / `"forged_faceplate"`) slow automated
/// Megacorp camera ID from instant ping (`1` tick) to visual recognition (`12` ticks).
pub const fn camera_identification_ticks(has_clean_faceplate: bool) -> u64 {
    if has_clean_faceplate {
        CAMERA_ID_TICKS_CLEAN_FACEPLATE
    } else {
        CAMERA_ID_TICKS_REGISTERED_FACEPLATE
    }
}
