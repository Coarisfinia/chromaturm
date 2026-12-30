//! Tier 2 authoritative state and lossless versioned binary persistence for `slice-common-sense`.

use std::collections::{BTreeMap, BTreeSet};

use chromaturm_slice_sdk::{CodecError, EntityId, SliceError, Snapshot, VoxelPos};
use lib_common_sense_contract::codec::{
    ByteReader, write_entity, write_f32, write_opt_entity, write_opt_voxel, write_str, write_voxel,
};
use lib_common_sense_contract::{
    CommonSenseConfig, CommonSenseSummarySnapshot, HazardKind, OpportunityRuleSpec,
};
use lib_jobs_contract::JobId;

use crate::content::SUB_JOB_ID_BASE;

pub(crate) const SNAPSHOT_VERSION: u32 = 1;
const MAX_SNAPSHOT_ENTRIES: usize = 65_536;

/// Active opportunistic pocket-fill sub-job awaiting completion before stashing into a container.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PendingPocketFill {
    pub sub_job_id: JobId,
    pub parent_job_id: JobId,
    pub pawn: EntityId,
    pub item: EntityId,
    pub container: EntityId,
    pub weight_kg: f32,
    pub volume_l: f32,
}

/// Active Shrink Ray tool-prep sub-job awaiting completion before applying `ApplyShrinkCmd`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PendingShrinkPrep {
    pub sub_job_id: JobId,
    pub parent_job_id: JobId,
    pub pawn: EntityId,
    pub target_entity: EntityId,
    pub tool_entity: EntityId,
    pub target_shrink_scale: f32,
}

/// Active slice-registered custom opportunity rule sub-job.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingCustomRule {
    pub sub_job_id: JobId,
    pub parent_job_id: JobId,
    pub pawn: EntityId,
    pub rule_id: String,
    pub target_entity: Option<EntityId>,
    pub target_voxel: Option<VoxelPos>,
}

/// Uniform vertical slice implementing RimWorld-Common-Sense / Pick-Up-And-Haul pawn AI.
#[derive(Debug)]
pub struct CommonSenseSlice {
    pub(crate) config: CommonSenseConfig,
    pub(crate) next_sub_job_seq: u64,
    pub(crate) hook_registered: bool,
    pub(crate) hazard_tiles: BTreeMap<VoxelPos, HazardKind>,
    pub(crate) hazard_entities: BTreeMap<EntityId, VoxelPos>,
    pub(crate) prep_tools: BTreeMap<EntityId, f32>,
    pub(crate) shrunk_entities: BTreeSet<EntityId>,
    pub(crate) rules: BTreeMap<String, OpportunityRuleSpec>,
    pub(crate) pending_pocket_fills: BTreeMap<JobId, PendingPocketFill>,
    pub(crate) pending_shrinks: BTreeMap<JobId, PendingShrinkPrep>,
    pub(crate) pending_custom_rules: BTreeMap<JobId, PendingCustomRule>,
    pub(crate) pocket_fills_queued: u32,
    pub(crate) pocket_fills_completed: u32,
    pub(crate) shrink_preps_queued: u32,
    pub(crate) shrink_preps_completed: u32,
    pub(crate) custom_rules_triggered: u32,
    pub(crate) fog_blocked_candidates: u32,
    pub(crate) hazard_blocked_candidates: u32,
    pub(crate) capacity_blocked_candidates: u32,
    pub(crate) last_published_summary: Option<CommonSenseSummarySnapshot>,
    pub(crate) last_emitted_ui_hash: Option<u64>,
}

impl Default for CommonSenseSlice {
    fn default() -> Self {
        Self::new()
    }
}

impl CommonSenseSlice {
    pub fn new() -> Self {
        Self {
            config: CommonSenseConfig::default(),
            next_sub_job_seq: 1,
            hook_registered: false,
            hazard_tiles: BTreeMap::new(),
            hazard_entities: BTreeMap::new(),
            prep_tools: BTreeMap::new(),
            shrunk_entities: BTreeSet::new(),
            rules: BTreeMap::new(),
            pending_pocket_fills: BTreeMap::new(),
            pending_shrinks: BTreeMap::new(),
            pending_custom_rules: BTreeMap::new(),
            pocket_fills_queued: 0,
            pocket_fills_completed: 0,
            shrink_preps_queued: 0,
            shrink_preps_completed: 0,
            custom_rules_triggered: 0,
            fog_blocked_candidates: 0,
            hazard_blocked_candidates: 0,
            capacity_blocked_candidates: 0,
            last_published_summary: None,
            last_emitted_ui_hash: None,
        }
    }

    pub const fn config(&self) -> CommonSenseConfig {
        self.config
    }

    pub(crate) fn allocate_sub_job_id(&mut self) -> JobId {
        let seq = self.next_sub_job_seq;
        self.next_sub_job_seq = self.next_sub_job_seq.saturating_add(1);
        JobId::new(SUB_JOB_ID_BASE | seq)
    }

    pub(crate) fn active_hazard_tile_count(&self) -> u32 {
        let mut unique: BTreeSet<VoxelPos> = self.hazard_tiles.keys().copied().collect();
        unique.extend(self.hazard_entities.values().copied());
        u32::try_from(unique.len()).unwrap_or(u32::MAX)
    }

    pub fn summary_snapshot(&self) -> CommonSenseSummarySnapshot {
        CommonSenseSummarySnapshot {
            pocket_fills_queued: self.pocket_fills_queued,
            pocket_fills_completed: self.pocket_fills_completed,
            shrink_preps_queued: self.shrink_preps_queued,
            shrink_preps_completed: self.shrink_preps_completed,
            custom_rules_registered: u32::try_from(self.rules.len()).unwrap_or(u32::MAX),
            custom_rules_triggered: self.custom_rules_triggered,
            active_hazard_tiles: self.active_hazard_tile_count(),
            fog_blocked_candidates: self.fog_blocked_candidates,
            hazard_blocked_candidates: self.hazard_blocked_candidates,
            capacity_blocked_candidates: self.capacity_blocked_candidates,
            search_radius: self.config.search_radius,
            require_revealed_fog: self.config.require_revealed_fog,
            require_safe_tiles: self.config.require_safe_tiles,
        }
    }

    pub(crate) fn save_state(&self) -> Result<Snapshot, SliceError> {
        let mut out = Vec::with_capacity(512);
        self.config.encode_into(&mut out);
        out.extend_from_slice(&self.next_sub_job_seq.to_le_bytes());
        out.push(u8::from(self.hook_registered));

        write_len(&mut out, self.hazard_tiles.len())?;
        for (&pos, &kind) in &self.hazard_tiles {
            write_voxel(&mut out, pos);
            out.push(kind.as_u8());
        }

        write_len(&mut out, self.hazard_entities.len())?;
        for (&ent, &pos) in &self.hazard_entities {
            write_entity(&mut out, ent);
            write_voxel(&mut out, pos);
        }

        write_len(&mut out, self.prep_tools.len())?;
        for (&ent, &scale) in &self.prep_tools {
            write_entity(&mut out, ent);
            write_f32(&mut out, scale);
        }

        write_len(&mut out, self.shrunk_entities.len())?;
        for &ent in &self.shrunk_entities {
            write_entity(&mut out, ent);
        }

        write_len(&mut out, self.rules.len())?;
        for rule in self.rules.values() {
            rule.encode_into(&mut out);
        }

        write_len(&mut out, self.pending_pocket_fills.len())?;
        for p in self.pending_pocket_fills.values() {
            out.extend_from_slice(&p.sub_job_id.to_u64().to_le_bytes());
            out.extend_from_slice(&p.parent_job_id.to_u64().to_le_bytes());
            write_entity(&mut out, p.pawn);
            write_entity(&mut out, p.item);
            write_entity(&mut out, p.container);
            write_f32(&mut out, p.weight_kg);
            write_f32(&mut out, p.volume_l);
        }

        write_len(&mut out, self.pending_shrinks.len())?;
        for p in self.pending_shrinks.values() {
            out.extend_from_slice(&p.sub_job_id.to_u64().to_le_bytes());
            out.extend_from_slice(&p.parent_job_id.to_u64().to_le_bytes());
            write_entity(&mut out, p.pawn);
            write_entity(&mut out, p.target_entity);
            write_entity(&mut out, p.tool_entity);
            write_f32(&mut out, p.target_shrink_scale);
        }

        write_len(&mut out, self.pending_custom_rules.len())?;
        for p in self.pending_custom_rules.values() {
            out.extend_from_slice(&p.sub_job_id.to_u64().to_le_bytes());
            out.extend_from_slice(&p.parent_job_id.to_u64().to_le_bytes());
            write_entity(&mut out, p.pawn);
            write_str(&mut out, &p.rule_id);
            write_opt_entity(&mut out, p.target_entity);
            write_opt_voxel(&mut out, p.target_voxel);
        }

        for counter in [
            self.pocket_fills_queued,
            self.pocket_fills_completed,
            self.shrink_preps_queued,
            self.shrink_preps_completed,
            self.custom_rules_triggered,
            self.fog_blocked_candidates,
            self.hazard_blocked_candidates,
            self.capacity_blocked_candidates,
        ] {
            out.extend_from_slice(&counter.to_le_bytes());
        }

        Ok(Snapshot::new(SNAPSHOT_VERSION, out))
    }

    pub(crate) fn load_state(&mut self, snapshot: Snapshot) -> Result<(), SliceError> {
        if snapshot.schema_version != SNAPSHOT_VERSION {
            return Err(SliceError::new(format!(
                "unsupported slice-common-sense snapshot version {}",
                snapshot.schema_version
            )));
        }
        let map_err =
            |e: CodecError| SliceError::new(format!("corrupt common-sense snapshot: {e}"));
        let mut r = ByteReader::new(&snapshot.payload);

        let config = CommonSenseConfig::decode_from(&mut r).map_err(map_err)?;
        let next_sub_job_seq = r.read_u64().map_err(map_err)?;
        let hook_registered = r.read_bool().map_err(map_err)?;

        let haz_len = read_bounded_len(&mut r)?;
        let mut hazard_tiles = BTreeMap::new();
        for _ in 0..haz_len {
            let pos = r.read_voxel().map_err(map_err)?;
            let kind = HazardKind::from_u8(r.read_u8().map_err(map_err)?).map_err(map_err)?;
            hazard_tiles.insert(pos, kind);
        }

        let haz_ent_len = read_bounded_len(&mut r)?;
        let mut hazard_entities = BTreeMap::new();
        for _ in 0..haz_ent_len {
            let ent = r.read_entity().map_err(map_err)?;
            let pos = r.read_voxel().map_err(map_err)?;
            hazard_entities.insert(ent, pos);
        }

        let tools_len = read_bounded_len(&mut r)?;
        let mut prep_tools = BTreeMap::new();
        for _ in 0..tools_len {
            let ent = r.read_entity().map_err(map_err)?;
            let scale = r.read_finite_f32().map_err(map_err)?.clamp(0.05, 0.95);
            prep_tools.insert(ent, scale);
        }

        let shrunk_len = read_bounded_len(&mut r)?;
        let mut shrunk_entities = BTreeSet::new();
        for _ in 0..shrunk_len {
            shrunk_entities.insert(r.read_entity().map_err(map_err)?);
        }

        let rules_len = read_bounded_len(&mut r)?;
        let mut rules = BTreeMap::new();
        for _ in 0..rules_len {
            let spec = OpportunityRuleSpec::decode_from(&mut r).map_err(map_err)?;
            rules.insert(spec.rule_id.clone(), spec);
        }

        let pf_len = read_bounded_len(&mut r)?;
        let mut pending_pocket_fills = BTreeMap::new();
        for _ in 0..pf_len {
            let p = PendingPocketFill {
                sub_job_id: JobId::new(r.read_u64().map_err(map_err)?),
                parent_job_id: JobId::new(r.read_u64().map_err(map_err)?),
                pawn: r.read_entity().map_err(map_err)?,
                item: r.read_entity().map_err(map_err)?,
                container: r.read_entity().map_err(map_err)?,
                weight_kg: r.read_finite_f32().map_err(map_err)?,
                volume_l: r.read_finite_f32().map_err(map_err)?,
            };
            pending_pocket_fills.insert(p.sub_job_id, p);
        }

        let sh_len = read_bounded_len(&mut r)?;
        let mut pending_shrinks = BTreeMap::new();
        for _ in 0..sh_len {
            let p = PendingShrinkPrep {
                sub_job_id: JobId::new(r.read_u64().map_err(map_err)?),
                parent_job_id: JobId::new(r.read_u64().map_err(map_err)?),
                pawn: r.read_entity().map_err(map_err)?,
                target_entity: r.read_entity().map_err(map_err)?,
                tool_entity: r.read_entity().map_err(map_err)?,
                target_shrink_scale: r.read_finite_f32().map_err(map_err)?.clamp(0.05, 0.95),
            };
            pending_shrinks.insert(p.sub_job_id, p);
        }

        let cr_len = read_bounded_len(&mut r)?;
        let mut pending_custom_rules = BTreeMap::new();
        for _ in 0..cr_len {
            let p = PendingCustomRule {
                sub_job_id: JobId::new(r.read_u64().map_err(map_err)?),
                parent_job_id: JobId::new(r.read_u64().map_err(map_err)?),
                pawn: r.read_entity().map_err(map_err)?,
                rule_id: r.read_str().map_err(map_err)?,
                target_entity: r.read_opt_entity().map_err(map_err)?,
                target_voxel: r.read_opt_voxel().map_err(map_err)?,
            };
            pending_custom_rules.insert(p.sub_job_id, p);
        }

        let pocket_fills_queued = r.read_u32().map_err(map_err)?;
        let pocket_fills_completed = r.read_u32().map_err(map_err)?;
        let shrink_preps_queued = r.read_u32().map_err(map_err)?;
        let shrink_preps_completed = r.read_u32().map_err(map_err)?;
        let custom_rules_triggered = r.read_u32().map_err(map_err)?;
        let fog_blocked_candidates = r.read_u32().map_err(map_err)?;
        let hazard_blocked_candidates = r.read_u32().map_err(map_err)?;
        let capacity_blocked_candidates = r.read_u32().map_err(map_err)?;
        r.finish().map_err(map_err)?;

        self.config = config;
        self.next_sub_job_seq = next_sub_job_seq;
        self.hook_registered = hook_registered;
        self.hazard_tiles = hazard_tiles;
        self.hazard_entities = hazard_entities;
        self.prep_tools = prep_tools;
        self.shrunk_entities = shrunk_entities;
        self.rules = rules;
        self.pending_pocket_fills = pending_pocket_fills;
        self.pending_shrinks = pending_shrinks;
        self.pending_custom_rules = pending_custom_rules;
        self.pocket_fills_queued = pocket_fills_queued;
        self.pocket_fills_completed = pocket_fills_completed;
        self.shrink_preps_queued = shrink_preps_queued;
        self.shrink_preps_completed = shrink_preps_completed;
        self.custom_rules_triggered = custom_rules_triggered;
        self.fog_blocked_candidates = fog_blocked_candidates;
        self.hazard_blocked_candidates = hazard_blocked_candidates;
        self.capacity_blocked_candidates = capacity_blocked_candidates;
        self.last_published_summary = None;
        self.last_emitted_ui_hash = None;
        Ok(())
    }
}

fn write_len(out: &mut Vec<u8>, len: usize) -> Result<(), SliceError> {
    let raw = u32::try_from(len)
        .map_err(|_| SliceError::new("slice-common-sense snapshot length overflow"))?;
    out.extend_from_slice(&raw.to_le_bytes());
    Ok(())
}

fn read_bounded_len(r: &mut ByteReader<'_>) -> Result<usize, SliceError> {
    let len = r
        .read_u32()
        .map_err(|e| SliceError::new(format!("corrupt common-sense snapshot len: {e}")))?
        as usize;
    if len > MAX_SNAPSHOT_ENTRIES {
        return Err(SliceError::new(
            "slice-common-sense snapshot entry count exceeds limit",
        ));
    }
    Ok(len)
}
