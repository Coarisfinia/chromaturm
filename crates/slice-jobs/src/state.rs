use std::collections::BTreeMap;

use chromaturm_slice_sdk::{EntityId, SliceError, Snapshot, VoxelPos};
use lib_jobs_contract::{
    JobId, JobKind, JobPriority, JobSpec, JobStatus, JobSummaryEntry, JobsSummarySnapshot,
    MAX_JOBS_IN_SNAPSHOT,
};

pub(crate) const SNAPSHOT_VERSION: u32 = 1;

/// Authoritative Tier 2 record for a single colony job tracked by `slice-jobs`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JobRecord {
    pub spec: JobSpec,
    pub status: JobStatus,
    pub assigned_pawn: Option<EntityId>,
    pub work_done_ticks: u32,
    pub parent_job_id: Option<JobId>,
    pub blocked_by_sub_job: Option<JobId>,
    pub hook_emitted: bool,
    pub move_dispatched: bool,
    /// When `true`, job was explicitly assigned to a specific pawn (cancel on reservation denial
    /// rather than requeuing to another random pawn).
    pub pinned_pawn: bool,
}

impl JobRecord {
    pub(crate) fn new_queued(spec: JobSpec) -> Self {
        Self {
            spec,
            status: JobStatus::Queued,
            assigned_pawn: None,
            work_done_ticks: 0,
            parent_job_id: None,
            blocked_by_sub_job: None,
            hook_emitted: false,
            move_dispatched: false,
            pinned_pawn: false,
        }
    }

    pub(crate) fn to_summary(&self) -> JobSummaryEntry {
        JobSummaryEntry {
            job_id: self.spec.job_id,
            kind: self.spec.kind,
            title: self.spec.title.clone(),
            status: self.status,
            priority: self.spec.priority,
            assigned_pawn: self.assigned_pawn,
            work_done_ticks: self.work_done_ticks,
            required_work_ticks: self.spec.required_work_ticks,
            target_voxel: self.spec.target_voxel,
            parent_job_id: self.parent_job_id,
        }
    }
}

/// Registered slice-extensible pre-task opportunity hook.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreTaskHookRecord {
    pub hook_id: String,
    pub owner_slice: String,
    pub match_kind: Option<JobKind>,
    pub match_tag: Option<String>,
}

impl PreTaskHookRecord {
    pub(crate) fn matches(&self, kind: JobKind, tag: Option<&str>) -> bool {
        let kind_ok = self.match_kind.is_none_or(|k| k == kind);
        let tag_ok = match &self.match_tag {
            None => true,
            Some(expected) => tag == Some(expected.as_str()),
        };
        kind_ok && tag_ok
    }
}

/// Per-pawn work priority preference for a specific [`JobKind`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct WorkPreference {
    pub(crate) priority: JobPriority,
    pub(crate) enabled: bool,
}

impl Default for WorkPreference {
    fn default() -> Self {
        Self {
            priority: JobPriority::NORMAL,
            enabled: true,
        }
    }
}

/// Dynamic colony job management vertical slice (`slice-jobs`).
#[derive(Debug, Default)]
pub struct JobsSlice {
    pub(crate) jobs: BTreeMap<JobId, JobRecord>,
    pub(crate) work_prefs: BTreeMap<(EntityId, JobKind), WorkPreference>,
    pub(crate) hooks: BTreeMap<String, PreTaskHookRecord>,
    pub(crate) total_completed: u32,
    pub(crate) total_cancelled: u32,
    pub(crate) last_published_summary: Option<JobsSummarySnapshot>,
}

impl JobsSlice {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn job(&self, id: JobId) -> Option<&JobRecord> {
        self.jobs.get(&id)
    }

    pub fn hook_count(&self) -> usize {
        self.hooks.len()
    }

    pub(crate) fn pawn_work_pref(&self, pawn: EntityId, kind: JobKind) -> WorkPreference {
        self.work_prefs
            .get(&(pawn, kind))
            .copied()
            .unwrap_or_default()
    }

    pub(crate) fn pawn_has_active_job(&self, pawn: EntityId) -> bool {
        self.jobs.values().any(|job| {
            job.assigned_pawn == Some(pawn)
                && matches!(
                    job.status,
                    JobStatus::Reserved | JobStatus::InProgress | JobStatus::Blocked
                )
        })
    }

    pub(crate) fn any_hook_matches(&self, kind: JobKind, tag: Option<&str>) -> bool {
        self.hooks.values().any(|h| h.matches(kind, tag))
    }

    pub fn summary_snapshot(&self) -> JobsSummarySnapshot {
        let mut total_queued = 0u32;
        let mut total_active = 0u32;
        let mut entries: Vec<JobSummaryEntry> = Vec::new();

        for job in self.jobs.values() {
            match job.status {
                JobStatus::Queued => total_queued = total_queued.saturating_add(1),
                JobStatus::Reserved | JobStatus::InProgress | JobStatus::Blocked => {
                    total_active = total_active.saturating_add(1);
                }
                JobStatus::Completed | JobStatus::Cancelled => {}
            }
            if !matches!(job.status, JobStatus::Cancelled) {
                entries.push(job.to_summary());
            }
        }

        // Order: active/reserved/blocked first, then queued, then completed; tie-break by priority & id.
        entries.sort_by_key(|e| {
            let bucket = match e.status {
                JobStatus::InProgress => 0u8,
                JobStatus::Reserved => 1,
                JobStatus::Blocked => 2,
                JobStatus::Queued => 3,
                JobStatus::Completed => 4,
                JobStatus::Cancelled => 5,
            };
            (bucket, e.priority.as_u8(), e.job_id.to_u64())
        });
        entries.truncate(MAX_JOBS_IN_SNAPSHOT);

        JobsSummarySnapshot {
            total_queued,
            total_active,
            total_completed: self.total_completed,
            total_cancelled: self.total_cancelled,
            registered_hooks: u32::try_from(self.hooks.len()).unwrap_or(u32::MAX),
            jobs: entries,
        }
    }

    pub(crate) fn save_state(&self) -> Result<Snapshot, SliceError> {
        let mut out = Vec::with_capacity(256);
        out.extend_from_slice(&self.total_completed.to_le_bytes());
        out.extend_from_slice(&self.total_cancelled.to_le_bytes());

        let job_count = u32::try_from(self.jobs.len())
            .map_err(|_| SliceError::new("too many jobs for slice-jobs snapshot"))?;
        out.extend_from_slice(&job_count.to_le_bytes());
        for job in self.jobs.values() {
            job.spec.encode_into(&mut out);
            out.push(job.status.as_u8());
            write_opt_entity(&mut out, job.assigned_pawn);
            out.extend_from_slice(&job.work_done_ticks.to_le_bytes());
            write_opt_job_id(&mut out, job.parent_job_id);
            write_opt_job_id(&mut out, job.blocked_by_sub_job);
            out.push(u8::from(job.hook_emitted));
            out.push(u8::from(job.move_dispatched));
        }

        let pref_count = u32::try_from(self.work_prefs.len())
            .map_err(|_| SliceError::new("too many work prefs for slice-jobs snapshot"))?;
        out.extend_from_slice(&pref_count.to_le_bytes());
        for (&(pawn, kind), pref) in &self.work_prefs {
            out.extend_from_slice(&pawn.to_u64().to_le_bytes());
            kind.encode_into(&mut out);
            out.push(pref.priority.as_u8());
            out.push(u8::from(pref.enabled));
        }

        let hook_count = u32::try_from(self.hooks.len())
            .map_err(|_| SliceError::new("too many hooks for slice-jobs snapshot"))?;
        out.extend_from_slice(&hook_count.to_le_bytes());
        for hook in self.hooks.values() {
            write_str(&mut out, &hook.hook_id);
            write_str(&mut out, &hook.owner_slice);
            match hook.match_kind {
                Some(k) => {
                    out.push(1);
                    k.encode_into(&mut out);
                }
                None => out.push(0),
            }
            match &hook.match_tag {
                Some(t) => {
                    out.push(1);
                    write_str(&mut out, t);
                }
                None => out.push(0),
            }
        }

        Ok(Snapshot::new(SNAPSHOT_VERSION, out))
    }

    pub(crate) fn load_state(&mut self, snapshot: Snapshot) -> Result<(), SliceError> {
        if snapshot.schema_version != SNAPSHOT_VERSION {
            return Err(SliceError::new(format!(
                "unsupported slice-jobs snapshot version {}",
                snapshot.schema_version
            )));
        }
        let buf = snapshot.payload.as_slice();
        let mut cursor = 0usize;

        let total_completed = read_u32(buf, &mut cursor)?;
        let total_cancelled = read_u32(buf, &mut cursor)?;

        let job_count = read_u32(buf, &mut cursor)? as usize;
        let mut jobs = BTreeMap::new();
        for _ in 0..job_count {
            let spec = JobSpec::decode_from(buf, &mut cursor)
                .map_err(|e| SliceError::new(format!("corrupt JobSpec: {e}")))?;
            let status = JobStatus::from_u8(read_u8(buf, &mut cursor)?)
                .map_err(|e| SliceError::new(format!("corrupt JobStatus: {e}")))?;
            let assigned_pawn = read_opt_entity(buf, &mut cursor)?;
            let work_done_ticks = read_u32(buf, &mut cursor)?;
            let parent_job_id = read_opt_job_id(buf, &mut cursor)?;
            let blocked_by_sub_job = read_opt_job_id(buf, &mut cursor)?;
            let hook_emitted = read_bool(buf, &mut cursor)?;
            let move_dispatched = read_bool(buf, &mut cursor)?;
            jobs.insert(
                spec.job_id,
                JobRecord {
                    spec,
                    status,
                    assigned_pawn,
                    work_done_ticks,
                    parent_job_id,
                    blocked_by_sub_job,
                    hook_emitted,
                    move_dispatched,
                    pinned_pawn: false,
                },
            );
        }

        let pref_count = read_u32(buf, &mut cursor)? as usize;
        let mut work_prefs = BTreeMap::new();
        for _ in 0..pref_count {
            let pawn = EntityId::from_u64(read_u64(buf, &mut cursor)?);
            let kind = JobKind::decode_from(buf, &mut cursor)
                .map_err(|e| SliceError::new(format!("corrupt JobKind: {e}")))?;
            let priority = JobPriority::from_u8(read_u8(buf, &mut cursor)?)
                .map_err(|e| SliceError::new(format!("corrupt JobPriority: {e}")))?;
            let enabled = read_bool(buf, &mut cursor)?;
            work_prefs.insert((pawn, kind), WorkPreference { priority, enabled });
        }

        let hook_count = read_u32(buf, &mut cursor)? as usize;
        let mut hooks = BTreeMap::new();
        for _ in 0..hook_count {
            let hook_id = read_str(buf, &mut cursor)?;
            let owner_slice = read_str(buf, &mut cursor)?;
            let match_kind = if read_bool(buf, &mut cursor)? {
                Some(
                    JobKind::decode_from(buf, &mut cursor)
                        .map_err(|e| SliceError::new(format!("corrupt hook JobKind: {e}")))?,
                )
            } else {
                None
            };
            let match_tag = if read_bool(buf, &mut cursor)? {
                Some(read_str(buf, &mut cursor)?)
            } else {
                None
            };
            hooks.insert(
                hook_id.clone(),
                PreTaskHookRecord {
                    hook_id,
                    owner_slice,
                    match_kind,
                    match_tag,
                },
            );
        }

        if cursor != buf.len() {
            return Err(SliceError::new("trailing bytes in slice-jobs snapshot"));
        }

        self.jobs = jobs;
        self.work_prefs = work_prefs;
        self.hooks = hooks;
        self.total_completed = total_completed;
        self.total_cancelled = total_cancelled;
        self.last_published_summary = None;
        Ok(())
    }
}

pub(crate) fn voxel_center(pos: VoxelPos) -> chromaturm_slice_sdk::Vec3 {
    chromaturm_slice_sdk::Vec3::new(pos.x as f32 + 0.5, pos.y as f32, pos.z as f32 + 0.5)
}

fn write_str(out: &mut Vec<u8>, s: &str) {
    let len = u32::try_from(s.len()).unwrap_or(u32::MAX);
    out.extend_from_slice(&len.to_le_bytes());
    out.extend_from_slice(s.as_bytes());
}

fn write_opt_entity(out: &mut Vec<u8>, entity: Option<EntityId>) {
    match entity {
        Some(id) => {
            out.push(1);
            out.extend_from_slice(&id.to_u64().to_le_bytes());
        }
        None => out.push(0),
    }
}

fn write_opt_job_id(out: &mut Vec<u8>, id: Option<JobId>) {
    match id {
        Some(j) => {
            out.push(1);
            out.extend_from_slice(&j.to_u64().to_le_bytes());
        }
        None => out.push(0),
    }
}

fn read_slice<'a>(buf: &'a [u8], cursor: &mut usize, len: usize) -> Result<&'a [u8], SliceError> {
    let end = cursor
        .checked_add(len)
        .ok_or_else(|| SliceError::new("slice-jobs snapshot cursor overflow"))?;
    if end > buf.len() {
        return Err(SliceError::new("truncated slice-jobs snapshot"));
    }
    let slice = &buf[*cursor..end];
    *cursor = end;
    Ok(slice)
}

fn read_u8(buf: &[u8], cursor: &mut usize) -> Result<u8, SliceError> {
    Ok(read_slice(buf, cursor, 1)?[0])
}

fn read_bool(buf: &[u8], cursor: &mut usize) -> Result<bool, SliceError> {
    match read_u8(buf, cursor)? {
        0 => Ok(false),
        1 => Ok(true),
        _ => Err(SliceError::new("invalid bool in slice-jobs snapshot")),
    }
}

fn read_u32(buf: &[u8], cursor: &mut usize) -> Result<u32, SliceError> {
    Ok(u32::from_le_bytes(
        read_slice(buf, cursor, 4)?.try_into().expect("4"),
    ))
}

fn read_u64(buf: &[u8], cursor: &mut usize) -> Result<u64, SliceError> {
    Ok(u64::from_le_bytes(
        read_slice(buf, cursor, 8)?.try_into().expect("8"),
    ))
}

fn read_str(buf: &[u8], cursor: &mut usize) -> Result<String, SliceError> {
    let len = read_u32(buf, cursor)? as usize;
    let raw = read_slice(buf, cursor, len)?;
    String::from_utf8(raw.to_vec())
        .map_err(|_| SliceError::new("invalid UTF-8 in slice-jobs snapshot"))
}

fn read_opt_entity(buf: &[u8], cursor: &mut usize) -> Result<Option<EntityId>, SliceError> {
    if read_bool(buf, cursor)? {
        Ok(Some(EntityId::from_u64(read_u64(buf, cursor)?)))
    } else {
        Ok(None)
    }
}

fn read_opt_job_id(buf: &[u8], cursor: &mut usize) -> Result<Option<JobId>, SliceError> {
    if read_bool(buf, cursor)? {
        Ok(Some(JobId::new(read_u64(buf, cursor)?)))
    } else {
        Ok(None)
    }
}
