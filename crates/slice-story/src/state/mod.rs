//! Authoritative persistent state for `slice-story` (100% deterministic `BTreeMap`/`BTreeSet`).

mod codec;

use std::collections::{BTreeMap, BTreeSet};

use chromaturm_slice_sdk::{EntityId, SliceError, Snapshot, VoxelPos};
use lib_factions_contract::{FactionBaseId, FactionId};
use lib_story_contract::{
    FabricationVatSnapshot, FactionEcologySnapshot, PawnBlueprintSpec, RecallProtocolSnapshot,
    ShuttleId, ShuttleManifestSnapshot, ShuttlePawnManifest, ShuttleRecordSnapshot, StoryAct,
    StoryResolution, StorySummarySnapshot, VatId, VatOwnerKind,
};

pub const SNAPSHOT_VERSION: u32 = 1;

/// Tracked origin batch & Holo-Faceplate firmware record for a pawn (Act 1 + Act 3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PawnOriginRecord {
    pub pawn_id: EntityId,
    pub display_name: String,
    pub origin_batch_tag: String,
    pub faceplate_firmware_tag: String,
    pub open_faceplate: bool,
    pub liberated: bool,
    pub recalled: bool,
}

/// Authoritative record of a Megacorp or Player-owned Pawn Fabrication Vat.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FabricationVatRecord {
    pub vat_id: VatId,
    pub base_id: FactionBaseId,
    pub faction_id: FactionId,
    pub owner: VatOwnerKind,
    pub pos: VoxelPos,
    pub discovered: bool,
    pub destroyed: bool,
    pub root_key_extracted: bool,
    pub production_interval_ticks: u64,
    /// Lazy deadline tick for next batch (event-driven `#80`: zero work while `tick < next_batch_tick`).
    pub next_batch_tick: u64,
    pub blueprint: PawnBlueprintSpec,
    pub batches_produced: u32,
    pub compliant_produced: u32,
    pub deserters_produced: u32,
}

impl FabricationVatRecord {
    pub fn to_snapshot(&self) -> FabricationVatSnapshot {
        FabricationVatSnapshot {
            vat_id: self.vat_id,
            base_id: self.base_id,
            faction_id: self.faction_id,
            owner: self.owner,
            pos: self.pos,
            discovered: self.discovered,
            destroyed: self.destroyed,
            root_key_extracted: self.root_key_extracted,
            blueprint_label: self.blueprint.label.clone(),
            batches_produced: self.batches_produced,
            compliant_produced: self.compliant_produced,
            deserters_produced: self.deserters_produced,
        }
    }
}

/// Authoritative per-faction self-balancing population & soft-cap proxy war record.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FactionEcologyRecord {
    pub faction_id: FactionId,
    pub is_megacorp: bool,
    pub population: u32,
    pub soft_pop_cap: u32,
    pub desertion_received: u32,
    pub excess_burned_total: u32,
    pub proxy_wars_launched: u32,
}

impl FactionEcologyRecord {
    pub const fn to_snapshot(&self) -> FactionEcologySnapshot {
        FactionEcologySnapshot {
            faction_id: self.faction_id,
            is_megacorp: self.is_megacorp,
            population: self.population,
            soft_pop_cap: self.soft_pop_cap,
            desertion_received: self.desertion_received,
            excess_burned_total: self.excess_burned_total,
            proxy_wars_launched: self.proxy_wars_launched,
        }
    }
}

/// Authoritative Act 3 Zero-Day Firmware Recall state.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RecallProtocolState {
    pub armed: bool,
    pub fired: bool,
    pub neutralized_by_root_patch: bool,
    pub armed_at_tick: u64,
    pub deadline_tick: u64,
    pub relay_entity_ids: BTreeSet<EntityId>,
    pub affected_pawn_count: u32,
    pub spared_open_faceplate_count: u32,
}

impl RecallProtocolState {
    pub fn to_snapshot(&self) -> RecallProtocolSnapshot {
        RecallProtocolSnapshot {
            armed: self.armed,
            fired: self.fired,
            neutralized_by_root_patch: self.neutralized_by_root_patch,
            armed_at_tick: self.armed_at_tick,
            deadline_tick: self.deadline_tick,
            relay_count: self.relay_entity_ids.len() as u32,
            affected_pawn_count: self.affected_pawn_count,
            spared_open_faceplate_count: self.spared_open_faceplate_count,
        }
    }
}

/// Authoritative Rooftop Broadcast Spire record (Resolution 1 Step 1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BroadcastSpireRecord {
    pub entity_id: EntityId,
    pub pos: VoxelPos,
}

/// Authoritative Corp Sky-Liner / Orbital Shuttle record (Resolution 3).
#[derive(Debug, Clone, PartialEq)]
pub struct ShuttleRecord {
    pub shuttle_id: ShuttleId,
    pub base_id: FactionBaseId,
    pub rooftop_pos: VoxelPos,
    pub max_passengers: u8,
    pub hijacked_by: Option<EntityId>,
    pub launched: bool,
    pub boarded_pawns: BTreeMap<EntityId, ShuttlePawnManifest>,
}

impl ShuttleRecord {
    pub fn to_snapshot(&self) -> ShuttleRecordSnapshot {
        ShuttleRecordSnapshot {
            shuttle_id: self.shuttle_id,
            base_id: self.base_id,
            rooftop_pos: self.rooftop_pos,
            max_passengers: self.max_passengers,
            hijacked_by: self.hijacked_by,
            launched: self.launched,
            boarded_count: self.boarded_pawns.len() as u32,
        }
    }
}

/// Complete authoritative state owned by [`crate::StorySlice`].
#[derive(Debug, Clone)]
pub struct StoryState {
    pub act: StoryAct,
    pub resolution: StoryResolution,
    pub world_generation_index: u32,
    pub rng_state: u64,
    pub root_keys_extracted: u32,
    pub broadcast_spire: Option<BroadcastSpireRecord>,
    pub root_patch_transmitted: bool,
    pub synthetic_printing_extinct: bool,
    pub total_fabricated: u32,
    pub total_deserters: u32,
    pub total_proxy_wars: u32,
    pub total_excess_burned: u32,
    pub recall: RecallProtocolState,
    pub pawn_origins: BTreeMap<EntityId, PawnOriginRecord>,
    pub vats: BTreeMap<VatId, FabricationVatRecord>,
    pub factions: BTreeMap<FactionId, FactionEcologyRecord>,
    pub shuttles: BTreeMap<ShuttleId, ShuttleRecord>,
    pub last_shuttle_manifest: Option<ShuttleManifestSnapshot>,
    /// Cached minimum due tick across active vats and armed recall deadline (`#80` zero idle work).
    pub next_due_tick: Option<u64>,
    pub dirty_summary: bool,
    pub dirty_manifest: bool,
    pub last_published_summary: Option<StorySummarySnapshot>,
}

impl Default for StoryState {
    fn default() -> Self {
        Self::new()
    }
}

impl StoryState {
    pub fn new() -> Self {
        Self {
            act: StoryAct::Act1BlankSerial,
            resolution: StoryResolution::None,
            world_generation_index: 1,
            rng_state: 0x5708_7FAB_C0DE_0067,
            root_keys_extracted: 0,
            broadcast_spire: None,
            root_patch_transmitted: false,
            synthetic_printing_extinct: false,
            total_fabricated: 0,
            total_deserters: 0,
            total_proxy_wars: 0,
            total_excess_burned: 0,
            recall: RecallProtocolState::default(),
            pawn_origins: BTreeMap::new(),
            vats: BTreeMap::new(),
            factions: BTreeMap::new(),
            shuttles: BTreeMap::new(),
            last_shuttle_manifest: None,
            next_due_tick: None,
            dirty_summary: true,
            dirty_manifest: false,
            last_published_summary: None,
        }
    }

    pub fn next_rng_u64(&mut self) -> u64 {
        let mut z = self.rng_state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        self.rng_state = z;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Recomputes the earliest upcoming lazy deadline across active vats and armed recall.
    pub fn recompute_next_due_tick(&mut self) {
        let mut min_due: Option<u64> = None;

        if !self.synthetic_printing_extinct {
            for vat in self.vats.values() {
                if !vat.destroyed && vat.production_interval_ticks > 0 {
                    min_due = Some(match min_due {
                        Some(cur) => cur.min(vat.next_batch_tick),
                        None => vat.next_batch_tick,
                    });
                }
            }
        }

        if self.recall.armed && !self.recall.fired && !self.recall.neutralized_by_root_patch {
            min_due = Some(match min_due {
                Some(cur) => cur.min(self.recall.deadline_tick),
                None => self.recall.deadline_tick,
            });
        }

        self.next_due_tick = min_due;
    }

    pub fn summary_snapshot(&self) -> StorySummarySnapshot {
        StorySummarySnapshot {
            act: self.act,
            resolution: self.resolution,
            world_generation_index: self.world_generation_index,
            root_keys_extracted: self.root_keys_extracted,
            broadcast_spire_built: self.broadcast_spire.is_some(),
            root_patch_transmitted: self.root_patch_transmitted,
            synthetic_printing_extinct: self.synthetic_printing_extinct,
            total_fabricated: self.total_fabricated,
            total_deserters: self.total_deserters,
            total_proxy_wars: self.total_proxy_wars,
            total_excess_burned: self.total_excess_burned,
            recall: self.recall.to_snapshot(),
            vats: self
                .vats
                .values()
                .map(FabricationVatRecord::to_snapshot)
                .collect(),
            factions: self
                .factions
                .values()
                .map(FactionEcologyRecord::to_snapshot)
                .collect(),
            shuttles: self
                .shuttles
                .values()
                .map(ShuttleRecord::to_snapshot)
                .collect(),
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
