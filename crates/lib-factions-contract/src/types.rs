//! Strictly typed domain primitives and Tier 3 snapshots for `lib-factions-contract`.

use chromaturm_slice_sdk::{CodecError, TypedKey, VoxelPos, fnv1a_64_str};

use crate::codec::{ByteReader, write_voxel};
use crate::summary::FactionsSummarySnapshot;

/// Canonical Tier 3 `TypedStore` namespace owned by `slice-factions`.
pub const FACTIONS_NAMESPACE: &str = "slice_factions";

/// Tier 3 `TypedKey` storing the live [`FactionsSummarySnapshot`] published by `slice-factions`.
pub const FACTIONS_SUMMARY_KEY: TypedKey<FactionsSummarySnapshot> =
    TypedKey::new(FACTIONS_NAMESPACE, 1);

/// Opinion threshold at or below which a hostile faction escalates to Tier 2 lethal raids.
pub const SEVERE_HOSTILE_OPINION_THRESHOLD: i32 = -50;

/// Default starter Elbow Blade maximum durability (`2/2`; cutting free uses 1).
pub const DEFAULT_ELBOW_BLADE_MAX_DURABILITY: u8 = 2;

/// Maximum faction records serialized in [`FactionsSummarySnapshot`].
pub const MAX_FACTIONS_IN_SNAPSHOT: usize = 64;

/// Maximum faction bases serialized in [`FactionsSummarySnapshot`].
pub const MAX_BASES_IN_SNAPSHOT: usize = 64;

/// Maximum garrison entity IDs serialized per base.
pub const MAX_GARRISON_IDS: usize = 128;

/// Strongly typed 64-bit deterministic identifier for a faction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct FactionId(pub u64);

impl FactionId {
    pub const fn new(raw: u64) -> Self {
        Self(raw)
    }

    pub const fn from_canonical_name(name: &str) -> Self {
        Self(fnv1a_64_str(name))
    }

    pub const fn as_u64(self) -> u64 {
        self.0
    }

    pub const fn from_u64(raw: u64) -> Self {
        Self(raw)
    }
}

/// Strongly typed 64-bit deterministic identifier for a persistent world-generated faction base.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct FactionBaseId(pub u64);

impl FactionBaseId {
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

/// Archetype of a world faction or ruin ecology group.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
#[repr(u8)]
pub enum FactionKind {
    #[default]
    Gang = 0,
    Megacorp = 1,
    RogueBots = 2,
    WildCyberfauna = 3,
}

impl FactionKind {
    pub const fn as_u8(self) -> u8 {
        self as u8
    }

    pub const fn from_u8(raw: u8) -> Result<Self, CodecError> {
        match raw {
            0 => Ok(Self::Gang),
            1 => Ok(Self::Megacorp),
            2 => Ok(Self::RogueBots),
            3 => Ok(Self::WildCyberfauna),
            _ => Err(CodecError::InvalidValue("unknown FactionKind discriminant")),
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Gang => "GANG",
            Self::Megacorp => "MEGACORP",
            Self::RogueBots => "ROGUE BOTS",
            Self::WildCyberfauna => "CYBERFAUNA",
        }
    }

    pub const fn is_fallback_ecology(self) -> bool {
        matches!(self, Self::RogueBots | Self::WildCyberfauna)
    }
}

/// Escalating raid engagement rules derived strictly from faction opinion.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
#[repr(u8)]
pub enum RaidDoctrine {
    /// Non-hostile (`opinion >= 0`): no faction raids dispatched.
    #[default]
    Peaceful = 0,
    /// Tier 1 mild hostility (`-49..=-1`): stun, bonk, loot, and capture ONLY — zero lethal weapons.
    NonLethalStunBonkLootCapture = 1,
    /// Tier 2 severe hostility (`<= -50`): full lethal escalation (blades & firearms).
    LethalBladesFirearms = 2,
}

impl RaidDoctrine {
    pub const fn as_u8(self) -> u8 {
        self as u8
    }

    pub const fn from_u8(raw: u8) -> Result<Self, CodecError> {
        match raw {
            0 => Ok(Self::Peaceful),
            1 => Ok(Self::NonLethalStunBonkLootCapture),
            2 => Ok(Self::LethalBladesFirearms),
            _ => Err(CodecError::InvalidValue(
                "unknown RaidDoctrine discriminant",
            )),
        }
    }

    /// Maps a faction's signed opinion to its authoritative [`RaidDoctrine`].
    pub const fn from_opinion(opinion: i32) -> Self {
        if opinion >= 0 {
            Self::Peaceful
        } else if opinion > SEVERE_HOSTILE_OPINION_THRESHOLD {
            Self::NonLethalStunBonkLootCapture
        } else {
            Self::LethalBladesFirearms
        }
    }

    pub const fn is_hostile(self) -> bool {
        !matches!(self, Self::Peaceful)
    }

    pub const fn allows_lethal_weapons(self) -> bool {
        matches!(self, Self::LethalBladesFirearms)
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Peaceful => "PEACEFUL",
            Self::NonLethalStunBonkLootCapture => "TIER 1 NON-LETHAL",
            Self::LethalBladesFirearms => "TIER 2 LETHAL",
        }
    }
}

/// Hydration lifecycle state of a persistent world-generated faction base.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
#[repr(u8)]
pub enum BaseHydrationState {
    /// Unexplored distant base ticked off-thread in the async abstract simulation.
    #[default]
    AbstractDormant = 0,
    /// Within the 1-room fogged halo buffer: exterior/perimeter pre-generated, still shrouded.
    HaloPreGenerated = 1,
    /// Fog revealed: full interior materialized directly from live abstract state.
    FullyHydrated = 2,
}

impl BaseHydrationState {
    pub const fn as_u8(self) -> u8 {
        self as u8
    }

    pub const fn from_u8(raw: u8) -> Result<Self, CodecError> {
        match raw {
            0 => Ok(Self::AbstractDormant),
            1 => Ok(Self::HaloPreGenerated),
            2 => Ok(Self::FullyHydrated),
            _ => Err(CodecError::InvalidValue(
                "unknown BaseHydrationState discriminant",
            )),
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::AbstractDormant => "ABSTRACT",
            Self::HaloPreGenerated => "HALO PRE-GEN",
            Self::FullyHydrated => "HYDRATED",
        }
    }
}

/// Simulation fidelity tier of an NPC entity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
#[repr(u8)]
pub enum NpcSimTier {
    /// Simulated off-thread in abstract faction base state while preserving exact `EntityId`.
    AbstractAsync = 0,
    /// Full-fidelity on-map simulation (explored tower/streets and 1-room pre-generated halo).
    #[default]
    FullFidelity = 1,
}

impl NpcSimTier {
    pub const fn as_u8(self) -> u8 {
        self as u8
    }

    pub const fn from_u8(raw: u8) -> Result<Self, CodecError> {
        match raw {
            0 => Ok(Self::AbstractAsync),
            1 => Ok(Self::FullFidelity),
            _ => Err(CodecError::InvalidValue("unknown NpcSimTier discriminant")),
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::AbstractAsync => "ABSTRACT",
            Self::FullFidelity => "FULL SIM",
        }
    }
}

/// Direction of an NPC's fidelity boundary crossing (zero despawn/clone).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u8)]
pub enum BoundaryDirection {
    PromoteToFull = 0,
    DemoteToAbstract = 1,
}

impl BoundaryDirection {
    pub const fn as_u8(self) -> u8 {
        self as u8
    }

    pub const fn from_u8(raw: u8) -> Result<Self, CodecError> {
        match raw {
            0 => Ok(Self::PromoteToFull),
            1 => Ok(Self::DemoteToAbstract),
            _ => Err(CodecError::InvalidValue(
                "unknown BoundaryDirection discriminant",
            )),
        }
    }
}

/// Captive breakout progression state for the 3 starter pawns.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
#[repr(u8)]
pub enum BreakoutState {
    #[default]
    Captive = 0,
    Free = 1,
}

impl BreakoutState {
    pub const fn as_u8(self) -> u8 {
        self as u8
    }

    pub const fn from_u8(raw: u8) -> Result<Self, CodecError> {
        match raw {
            0 => Ok(Self::Captive),
            1 => Ok(Self::Free),
            _ => Err(CodecError::InvalidValue(
                "unknown BreakoutState discriminant",
            )),
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Captive => "CAPTIVE",
            Self::Free => "FREE",
        }
    }
}

/// Inclusive world-space perimeter bounds and street/skybridge entry edge for a persistent base.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BasePerimeterBounds {
    pub min_pos: VoxelPos,
    pub max_pos: VoxelPos,
    pub entry_point: VoxelPos,
}

impl BasePerimeterBounds {
    pub const fn new(min_pos: VoxelPos, max_pos: VoxelPos, entry_point: VoxelPos) -> Self {
        Self {
            min_pos,
            max_pos,
            entry_point,
        }
    }

    pub const fn is_valid(self) -> bool {
        self.min_pos.x <= self.max_pos.x
            && self.min_pos.y <= self.max_pos.y
            && self.min_pos.z <= self.max_pos.z
    }

    pub const fn contains_voxel(self, pos: VoxelPos) -> bool {
        pos.x >= self.min_pos.x
            && pos.x <= self.max_pos.x
            && pos.y >= self.min_pos.y
            && pos.y <= self.max_pos.y
            && pos.z >= self.min_pos.z
            && pos.z <= self.max_pos.z
    }

    pub const fn intersects_xy(self, min_xy: (i32, i32), max_xy: (i32, i32)) -> bool {
        self.max_pos.x >= min_xy.0
            && self.min_pos.x <= max_xy.0
            && self.max_pos.y >= min_xy.1
            && self.min_pos.y <= max_xy.1
    }

    pub fn encode_into(self, out: &mut Vec<u8>) {
        write_voxel(out, self.min_pos);
        write_voxel(out, self.max_pos);
        write_voxel(out, self.entry_point);
    }

    pub fn decode_from(r: &mut ByteReader<'_>) -> Result<Self, CodecError> {
        let min_pos = r.read_voxel()?;
        let max_pos = r.read_voxel()?;
        let entry_point = r.read_voxel()?;
        let bounds = Self {
            min_pos,
            max_pos,
            entry_point,
        };
        if !bounds.is_valid() {
            return Err(CodecError::InvalidValue(
                "BasePerimeterBounds min_pos must be <= max_pos on all axes",
            ));
        }
        Ok(bounds)
    }
}
