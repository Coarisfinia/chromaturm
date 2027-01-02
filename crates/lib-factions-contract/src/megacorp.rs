//! Megacorp two-path basement vault breach, Megaguards, world ring placement,
//! and open data-driven boss archetype registry (`#70` / `#72`, zero closed cross-slice enums).

use chromaturm_slice_sdk::{CodecError, EntityId};

use crate::codec::{
    ByteReader, MAX_STR_LIST_LEN, write_entity_list, write_opt_entity, write_str, write_str_list,
    write_u32, write_u64,
};
use crate::types::{FactionBaseId, FactionId};

/// Minimum distance (voxels) from starter base for Starter Ring Megacorps ("close, never next door").
pub const STARTER_RING_MIN_DISTANCE: i32 = 36;

/// Maximum distance (voxels) from starter base for Starter Ring Megacorps.
pub const STARTER_RING_MAX_DISTANCE: i32 = 96;

/// Minimum distance (voxels) from starter base for Outer Ring Megacorps.
pub const OUTER_RING_MIN_DISTANCE: i32 = 120;

/// Number of nearby Megacorps spawned in the Starter Ring (drawn without boss repetition).
pub const STARTER_RING_MEGACORP_COUNT: usize = 3;

/// Maximum boss archetypes serialized in [`crate::FactionsSummarySnapshot`].
pub const MAX_BOSS_ARCHETYPES_IN_SNAPSHOT: usize = 64;

/// Maximum Megacorp vaults serialized in [`crate::FactionsSummarySnapshot`].
pub const MAX_VAULTS_IN_SNAPSHOT: usize = 64;

/// Maximum Megaguards tracked per Megacorp tower.
pub const MAX_MEGAGUARDS_PER_TOWER: usize = 16;

/// World placement ring of a Megacorp tower.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
#[repr(u8)]
pub enum MegacorpRing {
    /// Nearby Starter Ring: 3 Megacorps close to starter base (never next door), zero boss repetition.
    #[default]
    Starter = 0,
    /// Outer Ring: stronger escalating-tier Megacorps further out with distinct vibes.
    Outer = 1,
}

impl MegacorpRing {
    pub const fn as_u8(self) -> u8 {
        self as u8
    }

    pub const fn from_u8(raw: u8) -> Result<Self, CodecError> {
        match raw {
            0 => Ok(Self::Starter),
            1 => Ok(Self::Outer),
            _ => Err(CodecError::InvalidValue(
                "unknown MegacorpRing discriminant",
            )),
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Starter => "STARTER RING",
            Self::Outer => "OUTER RING",
        }
    }
}

/// Method used to unseal a Megacorp's basement fabrication vault (`#67`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u8)]
pub enum VaultBreachMethod {
    /// Path A: Extremely difficult brute hack (quiet on success, Faction Bounty Pulse on failure).
    BruteHack = 0,
    /// Path B: Top-floor penthouse Keystick heist past Boss + chromed-out Megaguard(s).
    KeystickHeist = 1,
}

impl VaultBreachMethod {
    pub const fn as_u8(self) -> u8 {
        self as u8
    }

    pub const fn from_u8(raw: u8) -> Result<Self, CodecError> {
        match raw {
            0 => Ok(Self::BruteHack),
            1 => Ok(Self::KeystickHeist),
            _ => Err(CodecError::InvalidValue(
                "unknown VaultBreachMethod discriminant",
            )),
        }
    }
}

/// Open, data-driven Megacorp Boss Archetype definition (extensible by mod slices; zero closed enums).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BossArchetypeDef {
    /// Canonical open archetype ID (e.g. `"slice_factions:brain_in_a_vat"`).
    pub id: String,
    /// Localization key for the archetype's display name (resolved via `slice-i18n`).
    pub display_name_key: String,
    /// Open manifest/behavior tags describing vulnerabilities, guards, and mid-raid tactics.
    pub tags: Vec<String>,
    /// Minimum chromed-out Megaguards guarding this boss's penthouse (always `>= 1`).
    pub min_megaguards: u8,
    /// Minimum ring tier (`0` = eligible for Starter & Outer rings; `1+` = Outer Ring only).
    pub min_ring_tier: u8,
}

impl BossArchetypeDef {
    pub fn encode_into(&self, out: &mut Vec<u8>) {
        write_str(out, &self.id);
        write_str(out, &self.display_name_key);
        write_str_list(out, &self.tags, MAX_STR_LIST_LEN);
        out.push(self.min_megaguards.max(1));
        out.push(self.min_ring_tier);
    }

    pub fn decode_from(r: &mut ByteReader<'_>) -> Result<Self, CodecError> {
        let id = r.read_str()?;
        let display_name_key = r.read_str()?;
        let tags = r.read_str_list(MAX_STR_LIST_LEN)?;
        let min_megaguards = r.read_u8()?.max(1);
        let min_ring_tier = r.read_u8()?;
        Ok(Self {
            id,
            display_name_key,
            tags,
            min_megaguards,
            min_ring_tier,
        })
    }
}

/// Read-only snapshot of a Megacorp tower's basement vault, penthouse boss, keystick, and Megaguards.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MegacorpVaultSnapshot {
    pub base_id: FactionBaseId,
    pub faction_id: FactionId,
    pub ring: MegacorpRing,
    pub security_tier: u8,
    pub boss_archetype_id: String,
    pub vibe_tags: Vec<String>,
    pub vault_sealed: bool,
    pub brute_hack_difficulty: u32,
    pub boss_entity_id: Option<EntityId>,
    pub keystick_item_id: Option<EntityId>,
    pub keystick_holder: Option<EntityId>,
    pub megaguard_ids: Vec<EntityId>,
}

impl MegacorpVaultSnapshot {
    pub fn encode_into(&self, out: &mut Vec<u8>) {
        write_u64(out, self.base_id.as_u64());
        write_u64(out, self.faction_id.as_u64());
        out.push(self.ring.as_u8());
        out.push(self.security_tier);
        write_str(out, &self.boss_archetype_id);
        write_str_list(out, &self.vibe_tags, MAX_STR_LIST_LEN);
        out.push(u8::from(self.vault_sealed));
        write_u32(out, self.brute_hack_difficulty);
        write_opt_entity(out, self.boss_entity_id);
        write_opt_entity(out, self.keystick_item_id);
        write_opt_entity(out, self.keystick_holder);
        write_entity_list(out, &self.megaguard_ids, MAX_MEGAGUARDS_PER_TOWER);
    }

    pub fn decode_from(r: &mut ByteReader<'_>) -> Result<Self, CodecError> {
        Ok(Self {
            base_id: FactionBaseId::from_u64(r.read_u64()?),
            faction_id: FactionId::from_u64(r.read_u64()?),
            ring: MegacorpRing::from_u8(r.read_u8()?)?,
            security_tier: r.read_u8()?,
            boss_archetype_id: r.read_str()?,
            vibe_tags: r.read_str_list(MAX_STR_LIST_LEN)?,
            vault_sealed: r.read_bool()?,
            brute_hack_difficulty: r.read_u32()?,
            boss_entity_id: r.read_opt_entity()?,
            keystick_item_id: r.read_opt_entity()?,
            keystick_holder: r.read_opt_entity()?,
            megaguard_ids: r.read_entity_list(MAX_MEGAGUARDS_PER_TOWER)?,
        })
    }
}
