//! Core domain types, constants, blueprints, and Tier 3 snapshot records for
//! Overarching Story & City Ecology (`#67`).

use chromaturm_slice_sdk::{CodecError, VoxelPos};
use lib_factions_contract::{FactionBaseId, FactionId};

use crate::codec::{
    ByteReader, MAX_LIST_LEN, write_str, write_str_list, write_u32, write_u64, write_voxel_pos,
};

/// Canonical Tier 3 `TypedStore` namespace owned by `slice-story`.
pub const STORY_NAMESPACE: &str = "slice_story";

/// Act 1 starter breakout pawn redacted Megacorp batch tag recorded in `#31` provenance.
pub const REDACTED_ORIGIN_BATCH_TAG: &str = "ORIGIN // [REDACTED]";

/// Legacy corporate obedience firmware stub carried on starter Holo-Faceplates (`#32`).
pub const OBEDIENCE_FIRMWARE_STUB_TAG: &str = "corp_obedience_stub_v1";

/// Open backdoor-free Holo-Faceplate tag (`#68` integration): pawns carrying this tag or
/// [`FACEPLATE_BACKDOOR_FREE_TAG`] are immune to Megacorp Zero-Day Firmware Recall broadcasts.
pub const OPEN_FACEPLATE_TAG: &str = "open_faceplate_backdoor_free";

/// Canonical `#68` (`slice-pawn-identity`) open metadata tag for backdoor-free faceplates.
pub const FACEPLATE_BACKDOOR_FREE_TAG: &str = "faceplate:backdoor_free";

/// Organic Act 2 vat yield telemetry discovered inside breached Megacorp basements.
pub const VAT_YIELD_TELEMETRY: &str = "~67% COMPLIANT / ~33% DESERTION — ACCEPTABLE EXTERNALITY";

/// Deterministic ~1/3 desertion rate numerator (`1 / 3` -> ~33% desertion, ~67% compliant).
pub const DESERTION_NUMERATOR: u32 = 1;
/// Deterministic ~1/3 desertion rate denominator.
pub const DESERTION_DENOMINATOR: u32 = 3;

/// Default lazy production interval (ticks) for a Megacorp basement Fabrication Vat.
pub const DEFAULT_VAT_PRODUCTION_INTERVAL_TICKS: u64 = 30;

/// Default countdown (ticks) from Act 3 Recall Protocol arming to Zero-Day broadcast.
pub const DEFAULT_RECALL_COUNTDOWN_TICKS: u64 = 60;

/// Default soft population cap per faction before triggering an excess-burning proxy war.
pub const DEFAULT_SOFT_POP_CAP: u32 = 12;

/// Default distance (km) for [`ExodusDestination::DifferentCity`].
pub const DEFAULT_CITY_TRANSFER_DISTANCE_KM: u32 = 100;

/// Maximum fabrication vats serialized in [`crate::StorySummarySnapshot`].
pub const MAX_VATS_IN_SNAPSHOT: usize = 64;

/// Maximum faction ecology records serialized in [`crate::StorySummarySnapshot`].
pub const MAX_ECOLOGY_RECORDS_IN_SNAPSHOT: usize = 64;

/// Maximum shuttles serialized in [`crate::StorySummarySnapshot`].
pub const MAX_SHUTTLES_IN_SNAPSHOT: usize = 16;

/// Strongly typed Fabrication Vat identifier.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct VatId(pub u64);

impl VatId {
    pub const fn new(raw: u64) -> Self {
        Self(raw)
    }

    pub const fn as_u64(self) -> u64 {
        self.0
    }
}

/// Strongly typed Corp Sky-Liner / Orbital Shuttle identifier.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct ShuttleId(pub u64);

impl ShuttleId {
    pub const fn new(raw: u64) -> Self {
        Self(raw)
    }

    pub const fn as_u64(self) -> u64 {
        self.0
    }
}

/// Current act of *"The Batch & The Basement"* overarching story spine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
#[repr(u8)]
pub enum StoryAct {
    /// Act 1 — The Blank Serial: cryptic redacted batch tag; zero up-front exposition.
    #[default]
    Act1BlankSerial = 0,
    /// Act 2 — The Basement Revelation: player breached a Megacorp basement and found the vats.
    Act2BasementRevelation = 1,
    /// Act 3 — The Recall Protocol: Megacorp board armed a sector-wide Zero-Day Firmware Recall.
    Act3RecallProtocol = 2,
    /// One of the three systemic story resolutions has been achieved.
    Resolved = 3,
}

impl StoryAct {
    pub const fn as_u8(self) -> u8 {
        self as u8
    }

    pub const fn from_u8(raw: u8) -> Result<Self, CodecError> {
        match raw {
            0 => Ok(Self::Act1BlankSerial),
            1 => Ok(Self::Act2BasementRevelation),
            2 => Ok(Self::Act3RecallProtocol),
            3 => Ok(Self::Resolved),
            _ => Err(CodecError::InvalidValue("unknown StoryAct discriminant")),
        }
    }
}

/// Systemic resolution achieved without cutscenes (`#67`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
#[repr(u8)]
pub enum StoryResolution {
    #[default]
    None = 0,
    /// Resolution 1: Broke the Recall signal via Broadcast Spire + claimed/out-manufactured vats.
    LiberationUsurpation = 1,
    /// Resolution 2: Physically destroyed every Megacorp basement Fabrication Vat in the city.
    ScorchedEarth = 2,
    /// Resolution 3A: Hijacked Sky-Liner and landed on a neutral Megacorp tower 100 km away.
    ExodusDifferentCity = 3,
    /// Resolution 3B: Hijacked Sky-Liner and landed on a different planet (v1 Superflat plains).
    ExodusDifferentPlanet = 4,
}

impl StoryResolution {
    pub const fn as_u8(self) -> u8 {
        self as u8
    }

    pub const fn from_u8(raw: u8) -> Result<Self, CodecError> {
        match raw {
            0 => Ok(Self::None),
            1 => Ok(Self::LiberationUsurpation),
            2 => Ok(Self::ScorchedEarth),
            3 => Ok(Self::ExodusDifferentCity),
            4 => Ok(Self::ExodusDifferentPlanet),
            _ => Err(CodecError::InvalidValue(
                "unknown StoryResolution discriminant",
            )),
        }
    }

    /// Exodus resolutions are multi-world continuations rather than game-over endpoints.
    pub const fn is_continuation(self) -> bool {
        matches!(
            self,
            Self::ExodusDifferentCity | Self::ExodusDifferentPlanet
        )
    }
}

/// Owner category of a Pawn Fabrication Vat.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
#[repr(u8)]
pub enum VatOwnerKind {
    #[default]
    Megacorp = 0,
    PlayerEnclave = 1,
}

impl VatOwnerKind {
    pub const fn as_u8(self) -> u8 {
        self as u8
    }

    pub const fn from_u8(raw: u8) -> Result<Self, CodecError> {
        match raw {
            0 => Ok(Self::Megacorp),
            1 => Ok(Self::PlayerEnclave),
            _ => Err(CodecError::InvalidValue(
                "unknown VatOwnerKind discriminant",
            )),
        }
    }
}

/// Destination choice for Resolution 3 (*"Above the Smog"* — Multi-World Continuation).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ExodusDestination {
    /// Generates a fresh city worldgen seed and lands on top of a neutral Megacorp tower.
    DifferentCity { distance_km: u32 },
    /// Generates flat plains (Minecraft Superflat-style surface with infinite stone downwards).
    DifferentPlanet,
}

impl ExodusDestination {
    pub fn encode_into(&self, out: &mut Vec<u8>) {
        match *self {
            Self::DifferentCity { distance_km } => {
                out.push(0);
                write_u32(out, distance_km);
            }
            Self::DifferentPlanet => {
                out.push(1);
            }
        }
    }

    pub fn decode_from(r: &mut ByteReader<'_>) -> Result<Self, CodecError> {
        match r.read_u8()? {
            0 => Ok(Self::DifferentCity {
                distance_km: r.read_u32()?,
            }),
            1 => Ok(Self::DifferentPlanet),
            _ => Err(CodecError::InvalidValue(
                "unknown ExodusDestination discriminant",
            )),
        }
    }
}

/// Data-driven pawn fabrication blueprint (corporate default or player-customized).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PawnBlueprintSpec {
    pub blueprint_id: String,
    pub label: String,
    /// Target baseline stats (`0..=30`, clamped on apply).
    pub bandwidth: u8,
    pub tempo: u8,
    pub stability: u8,
    /// Open manifest tags for chrome/augments printed onto the pawn.
    pub chrome_tags: Vec<String>,
    /// Holo-Faceplate firmware tag flashed during fabrication.
    pub faceplate_firmware_tag: String,
    /// When `true`, fabricated pawns carry the open backdoor-free faceplate tag (`#68`).
    pub open_firmware: bool,
}

impl Default for PawnBlueprintSpec {
    fn default() -> Self {
        Self {
            blueprint_id: "corp_batch_standard".into(),
            label: "Corp Standard Batch".into(),
            bandwidth: 15,
            tempo: 15,
            stability: 15,
            chrome_tags: vec!["corp_chrome_basic".into()],
            faceplate_firmware_tag: OBEDIENCE_FIRMWARE_STUB_TAG.into(),
            open_firmware: false,
        }
    }
}

impl PawnBlueprintSpec {
    pub fn encode_into(&self, out: &mut Vec<u8>) {
        write_str(out, &self.blueprint_id);
        write_str(out, &self.label);
        out.push(self.bandwidth);
        out.push(self.tempo);
        out.push(self.stability);
        write_str_list(out, &self.chrome_tags, MAX_LIST_LEN);
        write_str(out, &self.faceplate_firmware_tag);
        out.push(u8::from(self.open_firmware));
    }

    pub fn decode_from(r: &mut ByteReader<'_>) -> Result<Self, CodecError> {
        Ok(Self {
            blueprint_id: r.read_str()?,
            label: r.read_str()?,
            bandwidth: r.read_u8()?,
            tempo: r.read_u8()?,
            stability: r.read_u8()?,
            chrome_tags: r.read_str_list(MAX_LIST_LEN)?,
            faceplate_firmware_tag: r.read_str()?,
            open_firmware: r.read_bool()?,
        })
    }
}

/// Read-only Tier 3 snapshot of a single Pawn Fabrication Vat.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FabricationVatSnapshot {
    pub vat_id: VatId,
    pub base_id: FactionBaseId,
    pub faction_id: FactionId,
    pub owner: VatOwnerKind,
    pub pos: VoxelPos,
    pub discovered: bool,
    pub destroyed: bool,
    pub root_key_extracted: bool,
    pub blueprint_label: String,
    pub batches_produced: u32,
    pub compliant_produced: u32,
    pub deserters_produced: u32,
}

impl FabricationVatSnapshot {
    pub fn encode_into(&self, out: &mut Vec<u8>) {
        write_u64(out, self.vat_id.as_u64());
        write_u64(out, self.base_id.as_u64());
        write_u64(out, self.faction_id.as_u64());
        out.push(self.owner.as_u8());
        write_voxel_pos(out, self.pos);
        out.push(u8::from(self.discovered));
        out.push(u8::from(self.destroyed));
        out.push(u8::from(self.root_key_extracted));
        write_str(out, &self.blueprint_label);
        write_u32(out, self.batches_produced);
        write_u32(out, self.compliant_produced);
        write_u32(out, self.deserters_produced);
    }

    pub fn decode_from(r: &mut ByteReader<'_>) -> Result<Self, CodecError> {
        Ok(Self {
            vat_id: VatId::new(r.read_u64()?),
            base_id: FactionBaseId::from_u64(r.read_u64()?),
            faction_id: FactionId::from_u64(r.read_u64()?),
            owner: VatOwnerKind::from_u8(r.read_u8()?)?,
            pos: r.read_voxel_pos()?,
            discovered: r.read_bool()?,
            destroyed: r.read_bool()?,
            root_key_extracted: r.read_bool()?,
            blueprint_label: r.read_str()?,
            batches_produced: r.read_u32()?,
            compliant_produced: r.read_u32()?,
            deserters_produced: r.read_u32()?,
        })
    }
}

/// Read-only Tier 3 snapshot of one faction's self-balancing population & soft-cap war ecology.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FactionEcologySnapshot {
    pub faction_id: FactionId,
    pub is_megacorp: bool,
    pub population: u32,
    pub soft_pop_cap: u32,
    pub desertion_received: u32,
    pub excess_burned_total: u32,
    pub proxy_wars_launched: u32,
}

impl FactionEcologySnapshot {
    pub fn encode_into(&self, out: &mut Vec<u8>) {
        write_u64(out, self.faction_id.as_u64());
        out.push(u8::from(self.is_megacorp));
        write_u32(out, self.population);
        write_u32(out, self.soft_pop_cap);
        write_u32(out, self.desertion_received);
        write_u32(out, self.excess_burned_total);
        write_u32(out, self.proxy_wars_launched);
    }

    pub fn decode_from(r: &mut ByteReader<'_>) -> Result<Self, CodecError> {
        Ok(Self {
            faction_id: FactionId::from_u64(r.read_u64()?),
            is_megacorp: r.read_bool()?,
            population: r.read_u32()?,
            soft_pop_cap: r.read_u32()?,
            desertion_received: r.read_u32()?,
            excess_burned_total: r.read_u32()?,
            proxy_wars_launched: r.read_u32()?,
        })
    }
}

/// Read-only Tier 3 snapshot of Act 3 Zero-Day Firmware Recall status.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RecallProtocolSnapshot {
    pub armed: bool,
    pub fired: bool,
    pub neutralized_by_root_patch: bool,
    pub armed_at_tick: u64,
    pub deadline_tick: u64,
    pub relay_count: u32,
    pub affected_pawn_count: u32,
    pub spared_open_faceplate_count: u32,
}

impl RecallProtocolSnapshot {
    pub fn encode_into(&self, out: &mut Vec<u8>) {
        out.push(u8::from(self.armed));
        out.push(u8::from(self.fired));
        out.push(u8::from(self.neutralized_by_root_patch));
        write_u64(out, self.armed_at_tick);
        write_u64(out, self.deadline_tick);
        write_u32(out, self.relay_count);
        write_u32(out, self.affected_pawn_count);
        write_u32(out, self.spared_open_faceplate_count);
    }

    pub fn decode_from(r: &mut ByteReader<'_>) -> Result<Self, CodecError> {
        Ok(Self {
            armed: r.read_bool()?,
            fired: r.read_bool()?,
            neutralized_by_root_patch: r.read_bool()?,
            armed_at_tick: r.read_u64()?,
            deadline_tick: r.read_u64()?,
            relay_count: r.read_u32()?,
            affected_pawn_count: r.read_u32()?,
            spared_open_faceplate_count: r.read_u32()?,
        })
    }
}
