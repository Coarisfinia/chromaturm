//! Authoritative deterministic state owned by `slice-factions`.

mod codec;

use std::collections::BTreeMap;

use chromaturm_slice_sdk::{EntityId, SliceError, Snapshot, VoxelPos};
use lib_factions_contract::{
    BaseHydrationState, BasePerimeterBounds, BreakoutState, DEFAULT_ELBOW_BLADE_MAX_DURABILITY,
    FactionBaseId, FactionBaseSnapshot, FactionId, FactionKind, FactionRecordSnapshot,
    FactionsSummarySnapshot, NpcSimTier, RaidDoctrine,
};

/// Authoritative record of one faction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FactionRecord {
    pub id: FactionId,
    pub name: String,
    pub kind: FactionKind,
    pub opinion: i32,
    pub doctrine: RaidDoctrine,
    pub active_raid_count: u32,
    pub base_id: Option<FactionBaseId>,
}

/// Authoritative record of one persistent world-generated faction base.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FactionBaseRecord {
    pub id: FactionBaseId,
    pub faction_id: FactionId,
    pub bounds: BasePerimeterBounds,
    pub hydration_state: BaseHydrationState,
    pub garrison_ids: Vec<EntityId>,
    pub supplies: u32,
    pub morale: u32,
    pub raid_readiness: u32,
}

/// Authoritative simulation fidelity record for an NPC entity (zero despawn/clone).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NpcTierRecord {
    pub entity_id: EntityId,
    pub tier: NpcSimTier,
    pub faction_id: Option<FactionId>,
    pub home_base_id: Option<FactionBaseId>,
    pub last_known_pos: VoxelPos,
}

/// Complete deterministic state owned by [`crate::FactionsSlice`].
#[derive(Debug, Clone)]
pub struct FactionsState {
    pub breakout_state: BreakoutState,
    pub captive_pawns: Vec<EntityId>,
    pub elbow_blade_holder: Option<EntityId>,
    pub elbow_blade_durability: u8,
    pub elbow_blade_max_durability: u8,
    pub elbow_blade_mounted: bool,
    pub factions: BTreeMap<FactionId, FactionRecord>,
    pub bases: BTreeMap<FactionBaseId, FactionBaseRecord>,
    pub npc_tiers: BTreeMap<EntityId, NpcTierRecord>,
    pub next_raid_id: u64,
    pub next_async_request_id: u64,
    pub total_raids_dispatched: u32,
    pub fallback_ecology_raids: u32,
    pub abstract_async_ticks: u64,
    pub last_published_summary: Option<FactionsSummarySnapshot>,
}

impl Default for FactionsState {
    fn default() -> Self {
        Self::new()
    }
}

impl FactionsState {
    pub fn new() -> Self {
        Self {
            breakout_state: BreakoutState::Captive,
            captive_pawns: Vec::new(),
            elbow_blade_holder: None,
            elbow_blade_durability: DEFAULT_ELBOW_BLADE_MAX_DURABILITY,
            elbow_blade_max_durability: DEFAULT_ELBOW_BLADE_MAX_DURABILITY,
            elbow_blade_mounted: false,
            factions: BTreeMap::new(),
            bases: BTreeMap::new(),
            npc_tiers: BTreeMap::new(),
            next_raid_id: 1,
            next_async_request_id: 1,
            total_raids_dispatched: 0,
            fallback_ecology_raids: 0,
            abstract_async_ticks: 0,
            last_published_summary: None,
        }
    }

    pub fn allocate_raid_id(&mut self) -> u64 {
        let id = self.next_raid_id;
        self.next_raid_id = self.next_raid_id.saturating_add(1).max(1);
        id
    }

    pub fn allocate_async_request_id(&mut self) -> u64 {
        let id = self.next_async_request_id;
        self.next_async_request_id = self.next_async_request_id.saturating_add(1).max(1);
        id
    }

    pub fn summary_snapshot(&self) -> FactionsSummarySnapshot {
        let mut full_count = 0u32;
        let mut abstract_count = 0u32;
        for rec in self.npc_tiers.values() {
            match rec.tier {
                NpcSimTier::FullFidelity => full_count = full_count.saturating_add(1),
                NpcSimTier::AbstractAsync => abstract_count = abstract_count.saturating_add(1),
            }
        }

        let factions = self
            .factions
            .values()
            .map(|f| FactionRecordSnapshot {
                id: f.id,
                name: f.name.clone(),
                kind: f.kind,
                opinion: f.opinion,
                doctrine: f.doctrine,
                active_raid_count: f.active_raid_count,
                base_id: f.base_id,
            })
            .collect();

        let bases = self
            .bases
            .values()
            .map(|b| FactionBaseSnapshot {
                id: b.id,
                faction_id: b.faction_id,
                bounds: b.bounds,
                hydration_state: b.hydration_state,
                garrison_ids: b.garrison_ids.clone(),
                supplies: b.supplies,
                morale: b.morale,
                raid_readiness: b.raid_readiness,
            })
            .collect();

        FactionsSummarySnapshot {
            breakout_state: self.breakout_state,
            elbow_blade_holder: self.elbow_blade_holder,
            elbow_blade_durability: self.elbow_blade_durability,
            elbow_blade_max_durability: self.elbow_blade_max_durability,
            total_raids_dispatched: self.total_raids_dispatched,
            fallback_ecology_raids: self.fallback_ecology_raids,
            abstract_async_ticks: self.abstract_async_ticks,
            full_fidelity_npc_count: full_count,
            abstract_npc_count: abstract_count,
            factions,
            bases,
        }
    }

    pub fn save_state(&self) -> Result<Snapshot, SliceError> {
        codec::encode_state(self)
    }

    pub fn load_state(&mut self, snapshot: Snapshot) -> Result<(), SliceError> {
        let restored = codec::decode_state(snapshot)?;
        *self = restored;
        Ok(())
    }
}
