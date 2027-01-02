//! Tier 3 `TypedStore` summary snapshot types for `lib-factions-contract`.

use std::cmp::Reverse;

use chromaturm_slice_sdk::{CodecError, EntityId, SchemaTyped};

use crate::bounty::{
    BountyId, BountyKioskSnapshot, BountyRecord, HoldingCellSnapshot, MAX_BOUNTIES_IN_SNAPSHOT,
    MAX_HOLDING_CELLS_IN_SNAPSHOT, MAX_KIOSKS_IN_SNAPSHOT, MAX_RESCUE_QUESTS_IN_SNAPSHOT,
    RescueQuestId, RescueQuestSnapshot, RescueQuestStatus,
};
use crate::codec::{
    ByteReader, write_entity_list, write_opt_entity, write_opt_u64, write_str, write_u32, write_u64,
};
use crate::megacorp::{
    BossArchetypeDef, MAX_BOSS_ARCHETYPES_IN_SNAPSHOT, MAX_VAULTS_IN_SNAPSHOT,
    MegacorpVaultSnapshot,
};
use crate::types::{
    BaseHydrationState, BasePerimeterBounds, BreakoutState, FactionBaseId, FactionId, FactionKind,
    MAX_BASES_IN_SNAPSHOT, MAX_FACTIONS_IN_SNAPSHOT, MAX_GARRISON_IDS, RaidDoctrine,
};

/// Read-only snapshot of one faction published in [`FactionsSummarySnapshot`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FactionRecordSnapshot {
    pub id: FactionId,
    pub name: String,
    pub kind: FactionKind,
    pub doctrine: RaidDoctrine,
    pub active_bounty_count: u32,
    pub highest_active_bounty_credits: u32,
    pub active_raid_count: u32,
    pub base_id: Option<FactionBaseId>,
}

/// Read-only snapshot of one persistent faction base published in [`FactionsSummarySnapshot`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FactionBaseSnapshot {
    pub id: FactionBaseId,
    pub faction_id: FactionId,
    pub bounds: BasePerimeterBounds,
    pub hydration_state: BaseHydrationState,
    pub garrison_ids: Vec<EntityId>,
    pub supplies: u32,
    pub morale: u32,
    pub raid_readiness: u32,
}

/// Tier 3 `TypedStore` summary snapshot published by `slice-factions`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FactionsSummarySnapshot {
    pub breakout_state: BreakoutState,
    pub elbow_blade_holder: Option<EntityId>,
    pub elbow_blade_durability: u8,
    pub elbow_blade_max_durability: u8,
    pub total_raids_dispatched: u32,
    pub fallback_ecology_raids: u32,
    pub abstract_async_ticks: u64,
    pub full_fidelity_npc_count: u32,
    pub abstract_npc_count: u32,
    pub factions: Vec<FactionRecordSnapshot>,
    pub bases: Vec<FactionBaseSnapshot>,
    pub bounties: Vec<BountyRecord>,
    pub kiosks: Vec<BountyKioskSnapshot>,
    pub rescue_quests: Vec<RescueQuestSnapshot>,
    pub holding_cells: Vec<HoldingCellSnapshot>,
    pub boss_archetypes: Vec<BossArchetypeDef>,
    pub vaults: Vec<MegacorpVaultSnapshot>,
}

impl FactionsSummarySnapshot {
    pub fn faction(&self, id: FactionId) -> Option<&FactionRecordSnapshot> {
        self.factions.iter().find(|f| f.id == id)
    }

    pub fn base(&self, id: FactionBaseId) -> Option<&FactionBaseSnapshot> {
        self.bases.iter().find(|b| b.id == id)
    }

    pub fn bounty(&self, id: BountyId) -> Option<&BountyRecord> {
        self.bounties.iter().find(|b| b.id == id)
    }

    pub fn vault(&self, base_id: FactionBaseId) -> Option<&MegacorpVaultSnapshot> {
        self.vaults.iter().find(|v| v.base_id == base_id)
    }

    pub fn rescue_quest(&self, id: RescueQuestId) -> Option<&RescueQuestSnapshot> {
        self.rescue_quests.iter().find(|q| q.quest_id == id)
    }

    pub fn hostile_faction_count(&self) -> usize {
        self.factions
            .iter()
            .filter(|f| f.doctrine.is_hostile())
            .count()
    }

    /// Returns all currently open (`Active` or `InTransit`) bounties on the Public Bounty Board.
    pub fn open_bounties(&self) -> Vec<&BountyRecord> {
        self.bounties
            .iter()
            .filter(|b| b.status.is_open())
            .collect()
    }

    /// Highest-bounty doctrine wins: returns the highest-paying open bounty for `target_pawn`
    /// across all issuers (tie-broken deterministically by lowest `BountyId`).
    pub fn highest_bounty_for_pawn(&self, target_pawn: EntityId) -> Option<&BountyRecord> {
        self.bounties
            .iter()
            .filter(|b| b.target_pawn == target_pawn && b.status.is_open())
            .max_by_key(|b| (b.amount_credits, Reverse(b.id)))
    }

    /// Effective combat doctrine any hunter/thug should adopt for `target_pawn`, governed strictly
    /// by the highest-paying open bounty on the Public Bounty Board.
    pub fn effective_doctrine_for_pawn(&self, target_pawn: EntityId) -> RaidDoctrine {
        let cond = self
            .highest_bounty_for_pawn(target_pawn)
            .map(|b| b.condition);
        RaidDoctrine::from_bounty_condition(cond)
    }

    /// Active `"Rescue <Pawn>"` quests currently awaiting extraction.
    pub fn active_rescue_quests(&self) -> Vec<&RescueQuestSnapshot> {
        self.rescue_quests
            .iter()
            .filter(|q| q.status == RescueQuestStatus::Active)
            .collect()
    }
}

impl SchemaTyped for FactionsSummarySnapshot {
    const SCHEMA_NAME: &'static str = "chromaturm:lib_factions_contract/factions_summary:v2";

    fn encode(&self) -> Vec<u8> {
        let f_count = self.factions.len().min(MAX_FACTIONS_IN_SNAPSHOT);
        let b_count = self.bases.len().min(MAX_BASES_IN_SNAPSHOT);
        let bo_count = self.bounties.len().min(MAX_BOUNTIES_IN_SNAPSHOT);
        let k_count = self.kiosks.len().min(MAX_KIOSKS_IN_SNAPSHOT);
        let q_count = self.rescue_quests.len().min(MAX_RESCUE_QUESTS_IN_SNAPSHOT);
        let h_count = self.holding_cells.len().min(MAX_HOLDING_CELLS_IN_SNAPSHOT);
        let a_count = self
            .boss_archetypes
            .len()
            .min(MAX_BOSS_ARCHETYPES_IN_SNAPSHOT);
        let v_count = self.vaults.len().min(MAX_VAULTS_IN_SNAPSHOT);

        let mut out = Vec::with_capacity(256 + f_count * 48 + b_count * 80 + bo_count * 64);
        out.push(self.breakout_state.as_u8());
        write_opt_entity(&mut out, self.elbow_blade_holder);
        out.push(self.elbow_blade_durability);
        out.push(self.elbow_blade_max_durability);
        write_u32(&mut out, self.total_raids_dispatched);
        write_u32(&mut out, self.fallback_ecology_raids);
        write_u64(&mut out, self.abstract_async_ticks);
        write_u32(&mut out, self.full_fidelity_npc_count);
        write_u32(&mut out, self.abstract_npc_count);

        write_u32(&mut out, u32::try_from(f_count).unwrap_or(0));
        for f in self.factions.iter().take(f_count) {
            write_u64(&mut out, f.id.as_u64());
            write_str(&mut out, &f.name);
            out.push(f.kind.as_u8());
            out.push(f.doctrine.as_u8());
            write_u32(&mut out, f.active_bounty_count);
            write_u32(&mut out, f.highest_active_bounty_credits);
            write_u32(&mut out, f.active_raid_count);
            write_opt_u64(&mut out, f.base_id.map(FactionBaseId::as_u64));
        }

        write_u32(&mut out, u32::try_from(b_count).unwrap_or(0));
        for b in self.bases.iter().take(b_count) {
            write_u64(&mut out, b.id.as_u64());
            write_u64(&mut out, b.faction_id.as_u64());
            b.bounds.encode_into(&mut out);
            out.push(b.hydration_state.as_u8());
            write_entity_list(&mut out, &b.garrison_ids, MAX_GARRISON_IDS);
            write_u32(&mut out, b.supplies);
            write_u32(&mut out, b.morale);
            write_u32(&mut out, b.raid_readiness);
        }

        write_u32(&mut out, u32::try_from(bo_count).unwrap_or(0));
        for bo in self.bounties.iter().take(bo_count) {
            bo.encode_into(&mut out);
        }

        write_u32(&mut out, u32::try_from(k_count).unwrap_or(0));
        for k in self.kiosks.iter().take(k_count) {
            k.encode_into(&mut out);
        }

        write_u32(&mut out, u32::try_from(q_count).unwrap_or(0));
        for q in self.rescue_quests.iter().take(q_count) {
            q.encode_into(&mut out);
        }

        write_u32(&mut out, u32::try_from(h_count).unwrap_or(0));
        for h in self.holding_cells.iter().take(h_count) {
            h.encode_into(&mut out);
        }

        write_u32(&mut out, u32::try_from(a_count).unwrap_or(0));
        for a in self.boss_archetypes.iter().take(a_count) {
            a.encode_into(&mut out);
        }

        write_u32(&mut out, u32::try_from(v_count).unwrap_or(0));
        for v in self.vaults.iter().take(v_count) {
            v.encode_into(&mut out);
        }

        out
    }

    fn decode(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let breakout_state = BreakoutState::from_u8(r.read_u8()?)?;
        let elbow_blade_holder = r.read_opt_entity()?;
        let elbow_blade_durability = r.read_u8()?;
        let elbow_blade_max_durability = r.read_u8()?;
        let total_raids_dispatched = r.read_u32()?;
        let fallback_ecology_raids = r.read_u32()?;
        let abstract_async_ticks = r.read_u64()?;
        let full_fidelity_npc_count = r.read_u32()?;
        let abstract_npc_count = r.read_u32()?;

        let f_count = r.read_u32()? as usize;
        if f_count > MAX_FACTIONS_IN_SNAPSHOT {
            return Err(CodecError::InvalidValue(
                "FactionsSummarySnapshot faction count exceeds limit",
            ));
        }
        let mut factions = Vec::with_capacity(f_count);
        for _ in 0..f_count {
            let id = FactionId::from_u64(r.read_u64()?);
            let name = r.read_str()?;
            let kind = FactionKind::from_u8(r.read_u8()?)?;
            let doctrine = RaidDoctrine::from_u8(r.read_u8()?)?;
            let active_bounty_count = r.read_u32()?;
            let highest_active_bounty_credits = r.read_u32()?;
            let active_raid_count = r.read_u32()?;
            let base_id = r.read_opt_u64()?.map(FactionBaseId::from_u64);
            factions.push(FactionRecordSnapshot {
                id,
                name,
                kind,
                doctrine,
                active_bounty_count,
                highest_active_bounty_credits,
                active_raid_count,
                base_id,
            });
        }

        let b_count = r.read_u32()? as usize;
        if b_count > MAX_BASES_IN_SNAPSHOT {
            return Err(CodecError::InvalidValue(
                "FactionsSummarySnapshot base count exceeds limit",
            ));
        }
        let mut bases = Vec::with_capacity(b_count);
        for _ in 0..b_count {
            let id = FactionBaseId::from_u64(r.read_u64()?);
            let faction_id = FactionId::from_u64(r.read_u64()?);
            let bounds = BasePerimeterBounds::decode_from(&mut r)?;
            let hydration_state = BaseHydrationState::from_u8(r.read_u8()?)?;
            let garrison_ids = r.read_entity_list(MAX_GARRISON_IDS)?;
            let supplies = r.read_u32()?;
            let morale = r.read_u32()?;
            let raid_readiness = r.read_u32()?;
            bases.push(FactionBaseSnapshot {
                id,
                faction_id,
                bounds,
                hydration_state,
                garrison_ids,
                supplies,
                morale,
                raid_readiness,
            });
        }

        let bo_count = r.read_u32()? as usize;
        if bo_count > MAX_BOUNTIES_IN_SNAPSHOT {
            return Err(CodecError::InvalidValue(
                "FactionsSummarySnapshot bounty count exceeds limit",
            ));
        }
        let mut bounties = Vec::with_capacity(bo_count);
        for _ in 0..bo_count {
            bounties.push(BountyRecord::decode_from(&mut r)?);
        }

        let k_count = r.read_u32()? as usize;
        if k_count > MAX_KIOSKS_IN_SNAPSHOT {
            return Err(CodecError::InvalidValue(
                "FactionsSummarySnapshot kiosk count exceeds limit",
            ));
        }
        let mut kiosks = Vec::with_capacity(k_count);
        for _ in 0..k_count {
            kiosks.push(BountyKioskSnapshot::decode_from(&mut r)?);
        }

        let q_count = r.read_u32()? as usize;
        if q_count > MAX_RESCUE_QUESTS_IN_SNAPSHOT {
            return Err(CodecError::InvalidValue(
                "FactionsSummarySnapshot rescue quest count exceeds limit",
            ));
        }
        let mut rescue_quests = Vec::with_capacity(q_count);
        for _ in 0..q_count {
            rescue_quests.push(RescueQuestSnapshot::decode_from(&mut r)?);
        }

        let h_count = r.read_u32()? as usize;
        if h_count > MAX_HOLDING_CELLS_IN_SNAPSHOT {
            return Err(CodecError::InvalidValue(
                "FactionsSummarySnapshot holding cell count exceeds limit",
            ));
        }
        let mut holding_cells = Vec::with_capacity(h_count);
        for _ in 0..h_count {
            holding_cells.push(HoldingCellSnapshot::decode_from(&mut r)?);
        }

        let a_count = r.read_u32()? as usize;
        if a_count > MAX_BOSS_ARCHETYPES_IN_SNAPSHOT {
            return Err(CodecError::InvalidValue(
                "FactionsSummarySnapshot boss archetype count exceeds limit",
            ));
        }
        let mut boss_archetypes = Vec::with_capacity(a_count);
        for _ in 0..a_count {
            boss_archetypes.push(BossArchetypeDef::decode_from(&mut r)?);
        }

        let v_count = r.read_u32()? as usize;
        if v_count > MAX_VAULTS_IN_SNAPSHOT {
            return Err(CodecError::InvalidValue(
                "FactionsSummarySnapshot vault count exceeds limit",
            ));
        }
        let mut vaults = Vec::with_capacity(v_count);
        for _ in 0..v_count {
            vaults.push(MegacorpVaultSnapshot::decode_from(&mut r)?);
        }

        r.finish()?;
        Ok(Self {
            breakout_state,
            elbow_blade_holder,
            elbow_blade_durability,
            elbow_blade_max_durability,
            total_raids_dispatched,
            fallback_ecology_raids,
            abstract_async_ticks,
            full_fidelity_npc_count,
            abstract_npc_count,
            factions,
            bases,
            bounties,
            kiosks,
            rescue_quests,
            holding_cells,
            boss_archetypes,
            vaults,
        })
    }
}
