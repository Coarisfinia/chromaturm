use chromaturm_slice_sdk::{CodecError, EntityId, SchemaTyped, TypedKey, VoxelPos};

/// Canonical Tier 3 `TypedStore` namespace owned by `slice-jobs`.
pub const JOBS_NAMESPACE: &str = "slice_jobs";

/// Maximum job entries carried in a single [`JobsSummarySnapshot`].
pub const MAX_JOBS_IN_SNAPSHOT: usize = 128;

/// Maximum UTF-8 byte length for a job title or hook tag string.
pub(crate) const MAX_TEXT_LEN: usize = 128;

/// Tier 3 `TypedKey` storing the live [`JobsSummarySnapshot`] published by `slice-jobs`.
pub const JOBS_SUMMARY_KEY: TypedKey<JobsSummarySnapshot> = TypedKey::new(JOBS_NAMESPACE, 1);

/// Strictly typed colony job identifier.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct JobId(pub u64);

impl JobId {
    pub const fn new(raw: u64) -> Self {
        Self(raw)
    }

    pub const fn to_u64(self) -> u64 {
        self.0
    }
}

/// Extensible job category covering standard colony labor plus custom slice-defined kinds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum JobKind {
    Haul,
    Build,
    Disassemble,
    Hack,
    Repair,
    Medical,
    Custom(u32),
}

impl JobKind {
    pub const fn short_label(self) -> &'static str {
        match self {
            Self::Haul => "HAUL",
            Self::Build => "BUILD",
            Self::Disassemble => "DISASM",
            Self::Hack => "HACK",
            Self::Repair => "REPAIR",
            Self::Medical => "MED",
            Self::Custom(_) => "CUSTOM",
        }
    }

    pub fn encode_into(self, out: &mut Vec<u8>) {
        match self {
            Self::Haul => out.push(0),
            Self::Build => out.push(1),
            Self::Disassemble => out.push(2),
            Self::Hack => out.push(3),
            Self::Repair => out.push(4),
            Self::Medical => out.push(5),
            Self::Custom(code) => {
                out.push(6);
                out.extend_from_slice(&code.to_le_bytes());
            }
        }
    }

    pub fn decode_from(bytes: &[u8], cursor: &mut usize) -> Result<Self, CodecError> {
        let tag = read_u8(bytes, cursor)?;
        match tag {
            0 => Ok(Self::Haul),
            1 => Ok(Self::Build),
            2 => Ok(Self::Disassemble),
            3 => Ok(Self::Hack),
            4 => Ok(Self::Repair),
            5 => Ok(Self::Medical),
            6 => Ok(Self::Custom(read_u32(bytes, cursor)?)),
            _ => Err(CodecError::InvalidValue("unknown JobKind discriminant")),
        }
    }
}

/// Strictly bounded job/work priority in `1..=5` (`1` = urgent/highest, `5` = lowest).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct JobPriority(u8);

impl JobPriority {
    pub const URGENT: Self = Self(1);
    pub const HIGH: Self = Self(2);
    pub const NORMAL: Self = Self(3);
    pub const LOW: Self = Self(4);
    pub const IDLE: Self = Self(5);

    pub const fn new(level: u8) -> Self {
        if level < 1 {
            Self(1)
        } else if level > 5 {
            Self(5)
        } else {
            Self(level)
        }
    }

    pub const fn as_u8(self) -> u8 {
        self.0
    }

    pub const fn from_u8(raw: u8) -> Result<Self, CodecError> {
        if raw >= 1 && raw <= 5 {
            Ok(Self(raw))
        } else {
            Err(CodecError::InvalidValue("JobPriority must be in 1..=5"))
        }
    }
}

impl Default for JobPriority {
    fn default() -> Self {
        Self::NORMAL
    }
}

/// Lifecycle state of a tracked colony job.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
#[repr(u8)]
pub enum JobStatus {
    #[default]
    Queued = 0,
    Reserved = 1,
    InProgress = 2,
    Completed = 3,
    Cancelled = 4,
    Blocked = 5,
}

impl JobStatus {
    pub const fn as_u8(self) -> u8 {
        self as u8
    }

    pub const fn from_u8(raw: u8) -> Result<Self, CodecError> {
        match raw {
            0 => Ok(Self::Queued),
            1 => Ok(Self::Reserved),
            2 => Ok(Self::InProgress),
            3 => Ok(Self::Completed),
            4 => Ok(Self::Cancelled),
            5 => Ok(Self::Blocked),
            _ => Err(CodecError::InvalidValue("unknown JobStatus discriminant")),
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Queued => "QUEUED",
            Self::Reserved => "RESERVED",
            Self::InProgress => "ACTIVE",
            Self::Completed => "DONE",
            Self::Cancelled => "CANCELLED",
            Self::Blocked => "BLOCKED",
        }
    }
}

/// Typed specification for enqueuing a job or prepending a pre-task sub-job.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JobSpec {
    pub job_id: JobId,
    pub kind: JobKind,
    pub title: String,
    pub target_entity: Option<EntityId>,
    pub target_voxel: Option<VoxelPos>,
    pub required_work_ticks: u32,
    pub priority: JobPriority,
    pub pre_task_hook_tag: Option<String>,
}

impl JobSpec {
    pub fn encode_into(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&self.job_id.to_u64().to_le_bytes());
        self.kind.encode_into(out);
        write_str(out, &self.title);
        write_opt_entity(out, self.target_entity);
        write_opt_voxel(out, self.target_voxel);
        out.extend_from_slice(&self.required_work_ticks.to_le_bytes());
        out.push(self.priority.as_u8());
        write_opt_str(out, self.pre_task_hook_tag.as_deref());
    }

    pub fn decode_from(bytes: &[u8], cursor: &mut usize) -> Result<Self, CodecError> {
        let job_id = JobId::new(read_u64(bytes, cursor)?);
        let kind = JobKind::decode_from(bytes, cursor)?;
        let title = read_str(bytes, cursor)?;
        let target_entity = read_opt_entity(bytes, cursor)?;
        let target_voxel = read_opt_voxel(bytes, cursor)?;
        let required_work_ticks = read_u32(bytes, cursor)?.max(1);
        let priority = JobPriority::from_u8(read_u8(bytes, cursor)?)?;
        let pre_task_hook_tag = read_opt_str(bytes, cursor)?;
        Ok(Self {
            job_id,
            kind,
            title,
            target_entity,
            target_voxel,
            required_work_ticks,
            priority,
            pre_task_hook_tag,
        })
    }
}

/// Compact per-job summary entry published inside [`JobsSummarySnapshot`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JobSummaryEntry {
    pub job_id: JobId,
    pub kind: JobKind,
    pub title: String,
    pub status: JobStatus,
    pub priority: JobPriority,
    pub assigned_pawn: Option<EntityId>,
    pub work_done_ticks: u32,
    pub required_work_ticks: u32,
    pub target_voxel: Option<VoxelPos>,
    pub parent_job_id: Option<JobId>,
}

/// Compact Tier 3 read-only snapshot of colony jobs published by `slice-jobs`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct JobsSummarySnapshot {
    pub total_queued: u32,
    pub total_active: u32,
    pub total_completed: u32,
    pub total_cancelled: u32,
    pub registered_hooks: u32,
    pub jobs: Vec<JobSummaryEntry>,
}

impl SchemaTyped for JobsSummarySnapshot {
    const SCHEMA_NAME: &'static str = "chromaturm:lib_jobs_contract/jobs_summary:v1";

    fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(24 + self.jobs.len() * 48);
        out.extend_from_slice(&self.total_queued.to_le_bytes());
        out.extend_from_slice(&self.total_active.to_le_bytes());
        out.extend_from_slice(&self.total_completed.to_le_bytes());
        out.extend_from_slice(&self.total_cancelled.to_le_bytes());
        out.extend_from_slice(&self.registered_hooks.to_le_bytes());
        let count = u32::try_from(self.jobs.len().min(MAX_JOBS_IN_SNAPSHOT)).unwrap_or(0);
        out.extend_from_slice(&count.to_le_bytes());
        for job in self.jobs.iter().take(MAX_JOBS_IN_SNAPSHOT) {
            out.extend_from_slice(&job.job_id.to_u64().to_le_bytes());
            job.kind.encode_into(&mut out);
            write_str(&mut out, &job.title);
            out.push(job.status.as_u8());
            out.push(job.priority.as_u8());
            write_opt_entity(&mut out, job.assigned_pawn);
            out.extend_from_slice(&job.work_done_ticks.to_le_bytes());
            out.extend_from_slice(&job.required_work_ticks.to_le_bytes());
            write_opt_voxel(&mut out, job.target_voxel);
            match job.parent_job_id {
                Some(pid) => {
                    out.push(1);
                    out.extend_from_slice(&pid.to_u64().to_le_bytes());
                }
                None => out.push(0),
            }
        }
        out
    }

    fn decode(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut cursor = 0usize;
        let total_queued = read_u32(bytes, &mut cursor)?;
        let total_active = read_u32(bytes, &mut cursor)?;
        let total_completed = read_u32(bytes, &mut cursor)?;
        let total_cancelled = read_u32(bytes, &mut cursor)?;
        let registered_hooks = read_u32(bytes, &mut cursor)?;
        let count = read_u32(bytes, &mut cursor)? as usize;
        if count > MAX_JOBS_IN_SNAPSHOT {
            return Err(CodecError::InvalidValue(
                "JobsSummarySnapshot job count exceeds limit",
            ));
        }
        let mut jobs = Vec::with_capacity(count);
        for _ in 0..count {
            let job_id = JobId::new(read_u64(bytes, &mut cursor)?);
            let kind = JobKind::decode_from(bytes, &mut cursor)?;
            let title = read_str(bytes, &mut cursor)?;
            let status = JobStatus::from_u8(read_u8(bytes, &mut cursor)?)?;
            let priority = JobPriority::from_u8(read_u8(bytes, &mut cursor)?)?;
            let assigned_pawn = read_opt_entity(bytes, &mut cursor)?;
            let work_done_ticks = read_u32(bytes, &mut cursor)?;
            let required_work_ticks = read_u32(bytes, &mut cursor)?;
            let target_voxel = read_opt_voxel(bytes, &mut cursor)?;
            let parent_job_id = match read_u8(bytes, &mut cursor)? {
                0 => None,
                1 => Some(JobId::new(read_u64(bytes, &mut cursor)?)),
                _ => return Err(CodecError::InvalidValue("invalid parent_job_id flag")),
            };
            jobs.push(JobSummaryEntry {
                job_id,
                kind,
                title,
                status,
                priority,
                assigned_pawn,
                work_done_ticks,
                required_work_ticks,
                target_voxel,
                parent_job_id,
            });
        }
        ensure_eof(bytes, cursor)?;
        Ok(Self {
            total_queued,
            total_active,
            total_completed,
            total_cancelled,
            registered_hooks,
            jobs,
        })
    }
}

pub(crate) fn write_str(out: &mut Vec<u8>, s: &str) {
    let bytes = s.as_bytes();
    let len = u32::try_from(bytes.len().min(MAX_TEXT_LEN)).unwrap_or(0);
    out.extend_from_slice(&len.to_le_bytes());
    out.extend_from_slice(&bytes[..len as usize]);
}

pub(crate) fn write_opt_str(out: &mut Vec<u8>, s: Option<&str>) {
    match s {
        Some(text) => {
            out.push(1);
            write_str(out, text);
        }
        None => out.push(0),
    }
}

pub(crate) fn write_opt_entity(out: &mut Vec<u8>, entity: Option<EntityId>) {
    match entity {
        Some(id) => {
            out.push(1);
            out.extend_from_slice(&id.to_u64().to_le_bytes());
        }
        None => out.push(0),
    }
}

pub(crate) fn write_opt_voxel(out: &mut Vec<u8>, pos: Option<VoxelPos>) {
    match pos {
        Some(p) => {
            out.push(1);
            out.extend_from_slice(&p.x.to_le_bytes());
            out.extend_from_slice(&p.y.to_le_bytes());
            out.extend_from_slice(&p.z.to_le_bytes());
        }
        None => out.push(0),
    }
}

pub(crate) fn read_slice<'a>(
    bytes: &'a [u8],
    cursor: &mut usize,
    len: usize,
) -> Result<&'a [u8], CodecError> {
    let end = cursor.checked_add(len).ok_or(CodecError::UnexpectedEof)?;
    if end > bytes.len() {
        return Err(CodecError::UnexpectedEof);
    }
    let slice = &bytes[*cursor..end];
    *cursor = end;
    Ok(slice)
}

pub(crate) fn read_u8(bytes: &[u8], cursor: &mut usize) -> Result<u8, CodecError> {
    Ok(read_slice(bytes, cursor, 1)?[0])
}

pub(crate) fn read_bool(bytes: &[u8], cursor: &mut usize) -> Result<bool, CodecError> {
    match read_u8(bytes, cursor)? {
        0 => Ok(false),
        1 => Ok(true),
        _ => Err(CodecError::InvalidValue("bool must be 0 or 1")),
    }
}

pub(crate) fn read_u32(bytes: &[u8], cursor: &mut usize) -> Result<u32, CodecError> {
    Ok(u32::from_le_bytes(
        read_slice(bytes, cursor, 4)?.try_into().expect("4"),
    ))
}

pub(crate) fn read_i32(bytes: &[u8], cursor: &mut usize) -> Result<i32, CodecError> {
    Ok(i32::from_le_bytes(
        read_slice(bytes, cursor, 4)?.try_into().expect("4"),
    ))
}

pub(crate) fn read_u64(bytes: &[u8], cursor: &mut usize) -> Result<u64, CodecError> {
    Ok(u64::from_le_bytes(
        read_slice(bytes, cursor, 8)?.try_into().expect("8"),
    ))
}

pub(crate) fn read_str(bytes: &[u8], cursor: &mut usize) -> Result<String, CodecError> {
    let len = read_u32(bytes, cursor)? as usize;
    if len > MAX_TEXT_LEN {
        return Err(CodecError::InvalidValue("string length exceeds limit"));
    }
    let raw = read_slice(bytes, cursor, len)?;
    String::from_utf8(raw.to_vec()).map_err(|_| CodecError::InvalidUtf8)
}

pub(crate) fn read_opt_str(bytes: &[u8], cursor: &mut usize) -> Result<Option<String>, CodecError> {
    if read_bool(bytes, cursor)? {
        Ok(Some(read_str(bytes, cursor)?))
    } else {
        Ok(None)
    }
}

pub(crate) fn read_opt_entity(
    bytes: &[u8],
    cursor: &mut usize,
) -> Result<Option<EntityId>, CodecError> {
    if read_bool(bytes, cursor)? {
        Ok(Some(EntityId::from_u64(read_u64(bytes, cursor)?)))
    } else {
        Ok(None)
    }
}

pub(crate) fn read_opt_voxel(
    bytes: &[u8],
    cursor: &mut usize,
) -> Result<Option<VoxelPos>, CodecError> {
    if read_bool(bytes, cursor)? {
        Ok(Some(VoxelPos::new(
            read_i32(bytes, cursor)?,
            read_i32(bytes, cursor)?,
            read_i32(bytes, cursor)?,
        )))
    } else {
        Ok(None)
    }
}

pub(crate) fn ensure_eof(bytes: &[u8], cursor: usize) -> Result<(), CodecError> {
    if cursor == bytes.len() {
        Ok(())
    } else {
        Err(CodecError::TrailingBytes)
    }
}
