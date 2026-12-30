//! Tier 2 authoritative state and lossless versioned binary persistence for `slice-provenance`.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use chromaturm_slice_sdk::{EntityId, SliceError, Snapshot};
use lib_provenance_contract::codec::{ByteReader, write_entity, write_str};
use lib_provenance_contract::{
    DEFAULT_NAME_SEED, EntityArchetype, JuryRigRecord, MAX_PROVENANCE_ENTRIES_PER_ENTITY,
    ProvenanceEntry,
};
use lib_stat_contract::BodyPartId;

const SNAPSHOT_VERSION: u32 = 1;
const MAX_SNAPSHOT_ENTITIES: usize = 65_536;

/// Bounded, ring-safe per-entity provenance history log.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EntityLineage {
    /// Total entries ever recorded for this entity (monotonic even after ring eviction).
    pub total_recorded: u32,
    /// Most recent `<= MAX_PROVENANCE_ENTRIES_PER_ENTITY` entries in chronological order.
    pub entries: VecDeque<ProvenanceEntry>,
}

impl EntityLineage {
    /// Appends `entry` while enforcing the bounded ring cap (`MAX_PROVENANCE_ENTRIES_PER_ENTITY`).
    pub fn push(&mut self, entry: ProvenanceEntry) {
        if self.entries.len() >= MAX_PROVENANCE_ENTRIES_PER_ENTITY {
            self.entries.pop_front();
        }
        self.entries.push_back(entry);
        self.total_recorded = self.total_recorded.saturating_add(1);
    }
}

/// Authoritative Tier 2 state for `slice-provenance`.
#[derive(Debug)]
pub struct ProvenanceSlice {
    pub(crate) seed: u64,
    pub(crate) names: BTreeMap<EntityId, (EntityArchetype, String)>,
    pub(crate) explicit_names: BTreeSet<EntityId>,
    pub(crate) lineages: BTreeMap<EntityId, EntityLineage>,
    pub(crate) jury_rigs: BTreeMap<(EntityId, BodyPartId), JuryRigRecord>,
    pub(crate) installed_salvage: BTreeMap<EntityId, (EntityId, BodyPartId)>,
    pub(crate) rejected_jury_rigs: u32,
    pub(crate) total_history_entries: u64,
    pub(crate) dirty_lineages: BTreeSet<EntityId>,
    pub(crate) last_focused_pawn: Option<EntityId>,
    pub(crate) last_summary_hash: Option<u64>,
    pub(crate) last_emitted_ui_hash: Option<u64>,
}

impl Default for ProvenanceSlice {
    fn default() -> Self {
        Self::with_seed(DEFAULT_NAME_SEED)
    }
}

impl ProvenanceSlice {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_seed(seed: u64) -> Self {
        Self {
            seed,
            names: BTreeMap::new(),
            explicit_names: BTreeSet::new(),
            lineages: BTreeMap::new(),
            jury_rigs: BTreeMap::new(),
            installed_salvage: BTreeMap::new(),
            rejected_jury_rigs: 0,
            total_history_entries: 0,
            dirty_lineages: BTreeSet::new(),
            last_focused_pawn: None,
            last_summary_hash: None,
            last_emitted_ui_hash: None,
        }
    }

    /// Returns the persistent display name registered for `entity`, if any.
    pub fn display_name(&self, entity: EntityId) -> Option<&str> {
        self.names.get(&entity).map(|(_, name)| name.as_str())
    }

    /// Returns the provenance lineage for `entity`, if any.
    pub fn lineage(&self, entity: EntityId) -> Option<&EntityLineage> {
        self.lineages.get(&entity)
    }

    /// Returns all active jury-rigged sockets for `pawn` in deterministic `BodyPartId` order.
    pub fn jury_rigs_for_pawn(&self, pawn: EntityId) -> Vec<JuryRigRecord> {
        self.jury_rigs
            .iter()
            .filter(|((p, _), _)| *p == pawn)
            .map(|(_, rec)| rec.clone())
            .collect()
    }

    pub(crate) fn save_snapshot(&self) -> Result<Snapshot, SliceError> {
        let mut out = Vec::with_capacity(64 + self.names.len() * 32 + self.lineages.len() * 96);
        out.extend_from_slice(&self.seed.to_le_bytes());
        out.extend_from_slice(&self.rejected_jury_rigs.to_le_bytes());
        out.extend_from_slice(&self.total_history_entries.to_le_bytes());

        let name_count = u32::try_from(self.names.len())
            .map_err(|_| SliceError::new("slice-provenance name count overflow"))?;
        out.extend_from_slice(&name_count.to_le_bytes());
        for (&entity, (arch, name)) in &self.names {
            write_entity(&mut out, entity);
            out.push(arch.as_u8());
            out.push(u8::from(self.explicit_names.contains(&entity)));
            write_str(&mut out, name);
        }

        let lineage_count = u32::try_from(self.lineages.len())
            .map_err(|_| SliceError::new("slice-provenance lineage count overflow"))?;
        out.extend_from_slice(&lineage_count.to_le_bytes());
        for (&entity, lineage) in &self.lineages {
            write_entity(&mut out, entity);
            out.extend_from_slice(&lineage.total_recorded.to_le_bytes());
            let entry_count = u32::try_from(lineage.entries.len())
                .map_err(|_| SliceError::new("slice-provenance entry count overflow"))?;
            out.extend_from_slice(&entry_count.to_le_bytes());
            for entry in &lineage.entries {
                entry.encode_into(&mut out);
            }
        }

        let rig_count = u32::try_from(self.jury_rigs.len())
            .map_err(|_| SliceError::new("slice-provenance jury-rig count overflow"))?;
        out.extend_from_slice(&rig_count.to_le_bytes());
        for rec in self.jury_rigs.values() {
            rec.encode_into(&mut out);
        }

        Ok(Snapshot::new(SNAPSHOT_VERSION, out))
    }

    pub(crate) fn load_snapshot(&mut self, snapshot: Snapshot) -> Result<(), SliceError> {
        if snapshot.schema_version != SNAPSHOT_VERSION {
            return Err(SliceError::new(format!(
                "unsupported slice-provenance snapshot version {}",
                snapshot.schema_version
            )));
        }
        let mut r = ByteReader::new(&snapshot.payload);
        let seed = r
            .read_u64()
            .map_err(|e| SliceError::new(format!("corrupt seed: {e}")))?;
        let rejected_jury_rigs = r
            .read_u32()
            .map_err(|e| SliceError::new(format!("corrupt rejected_jury_rigs: {e}")))?;
        let total_history_entries = r
            .read_u64()
            .map_err(|e| SliceError::new(format!("corrupt total_history_entries: {e}")))?;

        let name_count = r
            .read_len(MAX_SNAPSHOT_ENTITIES)
            .map_err(|e| SliceError::new(format!("corrupt name_count: {e}")))?;
        let mut names = BTreeMap::new();
        let mut explicit_names = BTreeSet::new();
        let mut dirty_lineages = BTreeSet::new();
        for _ in 0..name_count {
            let entity = r
                .read_entity()
                .map_err(|e| SliceError::new(format!("corrupt name entity: {e}")))?;
            let arch = EntityArchetype::from_u8(
                r.read_u8()
                    .map_err(|e| SliceError::new(format!("corrupt archetype: {e}")))?,
            )
            .map_err(|e| SliceError::new(format!("invalid archetype: {e}")))?;
            let is_explicit = r
                .read_bool()
                .map_err(|e| SliceError::new(format!("corrupt explicit flag: {e}")))?;
            let name = r
                .read_str()
                .map_err(|e| SliceError::new(format!("corrupt display_name: {e}")))?;
            names.insert(entity, (arch, name));
            if is_explicit {
                explicit_names.insert(entity);
                dirty_lineages.insert(entity);
            }
        }

        let lineage_count = r
            .read_len(MAX_SNAPSHOT_ENTITIES)
            .map_err(|e| SliceError::new(format!("corrupt lineage_count: {e}")))?;
        let mut lineages = BTreeMap::new();
        for _ in 0..lineage_count {
            let entity = r
                .read_entity()
                .map_err(|e| SliceError::new(format!("corrupt lineage entity: {e}")))?;
            let total_recorded = r
                .read_u32()
                .map_err(|e| SliceError::new(format!("corrupt total_recorded: {e}")))?;
            let entry_count = r
                .read_len(MAX_PROVENANCE_ENTRIES_PER_ENTITY)
                .map_err(|e| SliceError::new(format!("corrupt entry_count: {e}")))?;
            let mut entries = VecDeque::with_capacity(entry_count);
            for _ in 0..entry_count {
                entries.push_back(
                    ProvenanceEntry::decode_from(&mut r)
                        .map_err(|e| SliceError::new(format!("corrupt provenance entry: {e}")))?,
                );
            }
            lineages.insert(
                entity,
                EntityLineage {
                    total_recorded,
                    entries,
                },
            );
            dirty_lineages.insert(entity);
        }

        let rig_count = r
            .read_len(MAX_SNAPSHOT_ENTITIES)
            .map_err(|e| SliceError::new(format!("corrupt rig_count: {e}")))?;
        let mut jury_rigs = BTreeMap::new();
        let mut installed_salvage = BTreeMap::new();
        for _ in 0..rig_count {
            let rec = JuryRigRecord::decode_from(&mut r)
                .map_err(|e| SliceError::new(format!("corrupt jury_rig record: {e}")))?;
            dirty_lineages.insert(rec.pawn);
            installed_salvage.insert(rec.salvage_entity, (rec.pawn, rec.part));
            jury_rigs.insert((rec.pawn, rec.part), rec);
        }
        r.finish()
            .map_err(|e| SliceError::new(format!("trailing bytes in snapshot: {e}")))?;

        self.seed = seed;
        self.names = names;
        self.explicit_names = explicit_names;
        self.lineages = lineages;
        self.jury_rigs = jury_rigs;
        self.installed_salvage = installed_salvage;
        self.rejected_jury_rigs = rejected_jury_rigs;
        self.total_history_entries = total_history_entries;
        self.dirty_lineages = dirty_lineages;
        self.last_focused_pawn = None;
        self.last_summary_hash = None;
        self.last_emitted_ui_hash = None;
        Ok(())
    }
}
