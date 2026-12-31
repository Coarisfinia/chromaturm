//! Tier 3 `TypedStore` summary snapshot types for `lib-factions-contract`.

use chromaturm_slice_sdk::{CodecError, EntityId, SchemaTyped};

use crate::codec::{
    ByteReader, write_entity_list, write_i32, write_opt_entity, write_opt_u64, write_str,
    write_u32, write_u64,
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
    pub opinion: i32,
    pub doctrine: RaidDoctrine,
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
}

impl FactionsSummarySnapshot {
    pub fn faction(&self, id: FactionId) -> Option<&FactionRecordSnapshot> {
        self.factions.iter().find(|f| f.id == id)
    }

    pub fn base(&self, id: FactionBaseId) -> Option<&FactionBaseSnapshot> {
        self.bases.iter().find(|b| b.id == id)
    }

    pub fn hostile_faction_count(&self) -> usize {
        self.factions
            .iter()
            .filter(|f| f.doctrine.is_hostile())
            .count()
    }
}

impl SchemaTyped for FactionsSummarySnapshot {
    const SCHEMA_NAME: &'static str = "chromaturm:lib_factions_contract/factions_summary:v1";

    fn encode(&self) -> Vec<u8> {
        let f_count = self.factions.len().min(MAX_FACTIONS_IN_SNAPSHOT);
        let b_count = self.bases.len().min(MAX_BASES_IN_SNAPSHOT);
        let mut out = Vec::with_capacity(64 + f_count * 48 + b_count * 80);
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
            write_i32(&mut out, f.opinion);
            out.push(f.doctrine.as_u8());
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
            let opinion = r.read_i32()?;
            let doctrine = RaidDoctrine::from_u8(r.read_u8()?)?;
            let active_raid_count = r.read_u32()?;
            let base_id = r.read_opt_u64()?.map(FactionBaseId::from_u64);
            factions.push(FactionRecordSnapshot {
                id,
                name,
                kind,
                opinion,
                doctrine,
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
        })
    }
}
