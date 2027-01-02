//! Tier 4 Megacorp world generation, open Boss Archetype registration, and
//! Two-Path Basement Vault Breach commands handled by `slice-factions`.

use chromaturm_slice_sdk::{CodecError, EntityId, SliceContractCommand, VoxelPos, fnv1a_64_str};

use crate::codec::{
    ByteReader, MAX_ENTITY_LIST_LEN, write_entity, write_entity_list, write_u32, write_u64,
    write_voxel,
};
use crate::megacorp::BossArchetypeDef;
use crate::types::FactionBaseId;

/// Tier 4 command registering an open, data-driven Boss Archetype (mod-extensible; `#70`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegisterBossArchetypeCmd {
    pub archetype: BossArchetypeDef,
}

impl SliceContractCommand for RegisterBossArchetypeCmd {
    const INTERFACE_ID: &'static str = "chromaturm:factions/register-boss-archetype@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:factions/register-boss-archetype@0.1.0|RegisterBossArchetypeCmd(def)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(96);
        self.archetype.encode_into(&mut out);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let archetype = BossArchetypeDef::decode_from(&mut r)?;
        r.finish()?;
        Ok(Self { archetype })
    }
}

/// Tier 4 command generating Starter Ring (3 nearby unique-boss Megacorps, never next door)
/// and Outer Ring (stronger escalating-tier Megacorps further out) deterministically from `seed`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GenerateMegacorpWorldCmd {
    pub seed: u64,
    pub starter_base_pos: VoxelPos,
    pub outer_ring_count: u8,
}

impl SliceContractCommand for GenerateMegacorpWorldCmd {
    const INTERFACE_ID: &'static str = "chromaturm:factions/generate-megacorp-world@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:factions/generate-megacorp-world@0.1.0|GenerateMegacorpWorldCmd(seed,pos,outer)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(21);
        write_u64(&mut out, self.seed);
        write_voxel(&mut out, self.starter_base_pos);
        out.push(self.outer_ring_count);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let seed = r.read_u64()?;
        let starter_base_pos = r.read_voxel()?;
        let outer_ring_count = r.read_u8()?;
        r.finish()?;
        Ok(Self {
            seed,
            starter_base_pos,
            outer_ring_count,
        })
    }
}

/// Path A — Brute Hack (Extremely Difficult) on a sealed Megacorp basement vault.
///
/// Quiet & fast on success; on failure, immediately fires a **Faction Bounty Pulse**
/// targeting the most influential pawn in the encounter (typically the netrunner).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AttemptVaultBruteHackCmd {
    pub base_id: FactionBaseId,
    pub netrunner_id: EntityId,
    pub encounter_pawns: Vec<EntityId>,
    pub hack_skill: u32,
    pub roll_seed: u64,
}

impl SliceContractCommand for AttemptVaultBruteHackCmd {
    const INTERFACE_ID: &'static str = "chromaturm:factions/attempt-vault-brute-hack@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:factions/attempt-vault-brute-hack@0.1.0|AttemptVaultBruteHackCmd(base,nr,pawns,skill,seed)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(40 + self.encounter_pawns.len() * 8);
        write_u64(&mut out, self.base_id.as_u64());
        write_entity(&mut out, self.netrunner_id);
        write_entity_list(&mut out, &self.encounter_pawns, MAX_ENTITY_LIST_LEN);
        write_u32(&mut out, self.hack_skill);
        write_u64(&mut out, self.roll_seed);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let base_id = FactionBaseId::from_u64(r.read_u64()?);
        let netrunner_id = r.read_entity()?;
        let encounter_pawns = r.read_entity_list(MAX_ENTITY_LIST_LEN)?;
        let hack_skill = r.read_u32()?;
        let roll_seed = r.read_u64()?;
        r.finish()?;
        Ok(Self {
            base_id,
            netrunner_id,
            encounter_pawns,
            hack_skill,
            roll_seed,
        })
    }
}

/// Path B — Loot/acquire the physical penthouse Boss Keystick.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LootBossKeystickCmd {
    pub base_id: FactionBaseId,
    pub actor_id: EntityId,
    pub keystick_id: EntityId,
}

impl SliceContractCommand for LootBossKeystickCmd {
    const INTERFACE_ID: &'static str = "chromaturm:factions/loot-boss-keystick@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:factions/loot-boss-keystick@0.1.0|LootBossKeystickCmd(base,actor,keystick)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(24);
        write_u64(&mut out, self.base_id.as_u64());
        write_entity(&mut out, self.actor_id);
        write_entity(&mut out, self.keystick_id);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let base_id = FactionBaseId::from_u64(r.read_u64()?);
        let actor_id = r.read_entity()?;
        let keystick_id = r.read_entity()?;
        r.finish()?;
        Ok(Self {
            base_id,
            actor_id,
            keystick_id,
        })
    }
}

/// Path B — Unlock the sealed Megacorp basement vault using the physical penthouse Keystick.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnlockVaultWithKeystickCmd {
    pub base_id: FactionBaseId,
    pub actor_id: EntityId,
    pub keystick_id: EntityId,
}

impl SliceContractCommand for UnlockVaultWithKeystickCmd {
    const INTERFACE_ID: &'static str = "chromaturm:factions/unlock-vault-keystick@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:factions/unlock-vault-keystick@0.1.0|UnlockVaultWithKeystickCmd(base,actor,keystick)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(24);
        write_u64(&mut out, self.base_id.as_u64());
        write_entity(&mut out, self.actor_id);
        write_entity(&mut out, self.keystick_id);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let base_id = FactionBaseId::from_u64(r.read_u64()?);
        let actor_id = r.read_entity()?;
        let keystick_id = r.read_entity()?;
        r.finish()?;
        Ok(Self {
            base_id,
            actor_id,
            keystick_id,
        })
    }
}
