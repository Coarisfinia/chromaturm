use chromaturm_slice_sdk::{
    CodecError, EntityId, SliceContractCommand, SliceContractEvent, VoxelPos, fnv1a_64_str,
};

use crate::types::{
    JobId, JobKind, JobPriority, JobSpec, ensure_eof, read_bool, read_opt_entity, read_opt_str,
    read_opt_voxel, read_str, read_u8, read_u32, read_u64, write_opt_entity, write_opt_str,
    write_opt_voxel, write_str,
};

/// Tier 4 command enqueuing a new colony job in `slice-jobs`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnqueueJobCmd {
    pub spec: JobSpec,
}

impl SliceContractCommand for EnqueueJobCmd {
    const INTERFACE_ID: &'static str = "chromaturm:jobs/enqueue@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str("chromaturm:jobs/enqueue@0.1.0|EnqueueJobCmd(spec)");

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(64);
        self.spec.encode_into(&mut out);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut cursor = 0usize;
        let spec = JobSpec::decode_from(bytes, &mut cursor)?;
        ensure_eof(bytes, cursor)?;
        Ok(Self { spec })
    }
}

/// Tier 4 command directly assigning a new job to a specific player-selected pawn in `slice-jobs`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssignPawnJobCmd {
    pub pawn: EntityId,
    pub spec: JobSpec,
}

impl SliceContractCommand for AssignPawnJobCmd {
    const INTERFACE_ID: &'static str = "chromaturm:jobs/assign-pawn@0.1.0";
    const SCHEMA_HASH: u64 =
        fnv1a_64_str("chromaturm:jobs/assign-pawn@0.1.0|AssignPawnJobCmd(pawn:u64,spec)");

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(72);
        out.extend_from_slice(&self.pawn.to_u64().to_le_bytes());
        self.spec.encode_into(&mut out);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut cursor = 0usize;
        let pawn = EntityId::from_u64(read_u64(bytes, &mut cursor)?);
        let spec = JobSpec::decode_from(bytes, &mut cursor)?;
        ensure_eof(bytes, cursor)?;
        Ok(Self { pawn, spec })
    }
}

/// Tier 4 command cancelling an active or queued job and releasing any held reservation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CancelJobCmd {
    pub job_id: JobId,
}

impl SliceContractCommand for CancelJobCmd {
    const INTERFACE_ID: &'static str = "chromaturm:jobs/cancel@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str("chromaturm:jobs/cancel@0.1.0|CancelJobCmd(job_id:u64)");

    fn encode_contract(&self) -> Vec<u8> {
        self.job_id.to_u64().to_le_bytes().to_vec()
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut cursor = 0usize;
        let job_id = JobId::new(read_u64(bytes, &mut cursor)?);
        ensure_eof(bytes, cursor)?;
        Ok(Self { job_id })
    }
}

/// Tier 4 command configuring a pawn's work priority and enable flag for a [`JobKind`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SetPawnWorkPriorityCmd {
    pub pawn: EntityId,
    pub kind: JobKind,
    pub priority: JobPriority,
    pub enabled: bool,
}

impl SliceContractCommand for SetPawnWorkPriorityCmd {
    const INTERFACE_ID: &'static str = "chromaturm:jobs/set-work-priority@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:jobs/set-work-priority@0.1.0|SetPawnWorkPriorityCmd(pawn,kind,prio,enabled)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(16);
        out.extend_from_slice(&self.pawn.to_u64().to_le_bytes());
        self.kind.encode_into(&mut out);
        out.push(self.priority.as_u8());
        out.push(u8::from(self.enabled));
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut cursor = 0usize;
        let pawn = EntityId::from_u64(read_u64(bytes, &mut cursor)?);
        let kind = JobKind::decode_from(bytes, &mut cursor)?;
        let priority = JobPriority::from_u8(read_u8(bytes, &mut cursor)?)?;
        let enabled = read_bool(bytes, &mut cursor)?;
        ensure_eof(bytes, cursor)?;
        Ok(Self {
            pawn,
            kind,
            priority,
            enabled,
        })
    }
}

/// Tier 4 command advancing work progress on an assigned job externally (e.g. from a domain slice).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CompleteJobStepCmd {
    pub job_id: JobId,
    pub pawn: EntityId,
    pub work_ticks: u32,
}

impl SliceContractCommand for CompleteJobStepCmd {
    const INTERFACE_ID: &'static str = "chromaturm:jobs/complete-step@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:jobs/complete-step@0.1.0|CompleteJobStepCmd(job_id:u64,pawn:u64,work_ticks:u32)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(20);
        out.extend_from_slice(&self.job_id.to_u64().to_le_bytes());
        out.extend_from_slice(&self.pawn.to_u64().to_le_bytes());
        out.extend_from_slice(&self.work_ticks.to_le_bytes());
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut cursor = 0usize;
        let job_id = JobId::new(read_u64(bytes, &mut cursor)?);
        let pawn = EntityId::from_u64(read_u64(bytes, &mut cursor)?);
        let work_ticks = read_u32(bytes, &mut cursor)?;
        ensure_eof(bytes, cursor)?;
        Ok(Self {
            job_id,
            pawn,
            work_ticks,
        })
    }
}

/// Tier 4 command registering a slice-extensible pre-task opportunity hook with `slice-jobs`
/// (enabling Pawn Common Sense AI #34 and Dynamic Field Disassembly #28 without coupling).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegisterPreTaskHookCmd {
    pub hook_id: String,
    pub owner_slice: String,
    pub match_kind: Option<JobKind>,
    pub match_tag: Option<String>,
}

impl SliceContractCommand for RegisterPreTaskHookCmd {
    const INTERFACE_ID: &'static str = "chromaturm:jobs/register-pre-task-hook@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:jobs/register-pre-task-hook@0.1.0|RegisterPreTaskHookCmd(hook_id,owner,kind,tag)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(48);
        write_str(&mut out, &self.hook_id);
        write_str(&mut out, &self.owner_slice);
        match self.match_kind {
            Some(kind) => {
                out.push(1);
                kind.encode_into(&mut out);
            }
            None => out.push(0),
        }
        write_opt_str(&mut out, self.match_tag.as_deref());
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut cursor = 0usize;
        let hook_id = read_str(bytes, &mut cursor)?;
        let owner_slice = read_str(bytes, &mut cursor)?;
        let match_kind = if read_bool(bytes, &mut cursor)? {
            Some(JobKind::decode_from(bytes, &mut cursor)?)
        } else {
            None
        };
        let match_tag = read_opt_str(bytes, &mut cursor)?;
        ensure_eof(bytes, cursor)?;
        Ok(Self {
            hook_id,
            owner_slice,
            match_kind,
            match_tag,
        })
    }
}

/// Tier 4 event emitted by `slice-jobs` when a pawn is about to begin a job that matches
/// at least one registered pre-task hook, allowing peer slices to inject an opportunistic
/// sub-job via [`PrependSubJobCmd`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreTaskOpportunityEvent {
    pub job_id: JobId,
    pub pawn: EntityId,
    pub kind: JobKind,
    pub target_entity: Option<EntityId>,
    pub target_voxel: Option<VoxelPos>,
    pub hook_tag: Option<String>,
}

impl SliceContractEvent for PreTaskOpportunityEvent {
    const INTERFACE_ID: &'static str = "chromaturm:jobs/pre-task-opportunity@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:jobs/pre-task-opportunity@0.1.0|PreTaskOpportunityEvent(job,pawn,kind,ent,vox,tag)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(48);
        out.extend_from_slice(&self.job_id.to_u64().to_le_bytes());
        out.extend_from_slice(&self.pawn.to_u64().to_le_bytes());
        self.kind.encode_into(&mut out);
        write_opt_entity(&mut out, self.target_entity);
        write_opt_voxel(&mut out, self.target_voxel);
        write_opt_str(&mut out, self.hook_tag.as_deref());
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut cursor = 0usize;
        let job_id = JobId::new(read_u64(bytes, &mut cursor)?);
        let pawn = EntityId::from_u64(read_u64(bytes, &mut cursor)?);
        let kind = JobKind::decode_from(bytes, &mut cursor)?;
        let target_entity = read_opt_entity(bytes, &mut cursor)?;
        let target_voxel = read_opt_voxel(bytes, &mut cursor)?;
        let hook_tag = read_opt_str(bytes, &mut cursor)?;
        ensure_eof(bytes, cursor)?;
        Ok(Self {
            job_id,
            pawn,
            kind,
            target_entity,
            target_voxel,
            hook_tag,
        })
    }
}

/// Tier 4 command prepending an opportunistic sub-job ahead of `parent_job_id`,
/// pausing the parent until the sub-job completes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrependSubJobCmd {
    pub parent_job_id: JobId,
    pub sub_job: JobSpec,
}

impl SliceContractCommand for PrependSubJobCmd {
    const INTERFACE_ID: &'static str = "chromaturm:jobs/prepend-sub-job@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:jobs/prepend-sub-job@0.1.0|PrependSubJobCmd(parent_job_id:u64,sub_job)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(72);
        out.extend_from_slice(&self.parent_job_id.to_u64().to_le_bytes());
        self.sub_job.encode_into(&mut out);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut cursor = 0usize;
        let parent_job_id = JobId::new(read_u64(bytes, &mut cursor)?);
        let sub_job = JobSpec::decode_from(bytes, &mut cursor)?;
        ensure_eof(bytes, cursor)?;
        Ok(Self {
            parent_job_id,
            sub_job,
        })
    }
}

/// Tier 4 event emitted when a pawn claims and begins a job.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct JobAssignedEvent {
    pub job_id: JobId,
    pub pawn: EntityId,
    pub kind: JobKind,
}

impl SliceContractEvent for JobAssignedEvent {
    const INTERFACE_ID: &'static str = "chromaturm:jobs/assigned@0.1.0";
    const SCHEMA_HASH: u64 =
        fnv1a_64_str("chromaturm:jobs/assigned@0.1.0|JobAssignedEvent(job_id,pawn,kind)");

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(21);
        out.extend_from_slice(&self.job_id.to_u64().to_le_bytes());
        out.extend_from_slice(&self.pawn.to_u64().to_le_bytes());
        self.kind.encode_into(&mut out);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut cursor = 0usize;
        let job_id = JobId::new(read_u64(bytes, &mut cursor)?);
        let pawn = EntityId::from_u64(read_u64(bytes, &mut cursor)?);
        let kind = JobKind::decode_from(bytes, &mut cursor)?;
        ensure_eof(bytes, cursor)?;
        Ok(Self { job_id, pawn, kind })
    }
}

/// Tier 4 event emitted when a job finishes all required work ticks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct JobCompletedEvent {
    pub job_id: JobId,
    pub pawn: EntityId,
    pub kind: JobKind,
}

impl SliceContractEvent for JobCompletedEvent {
    const INTERFACE_ID: &'static str = "chromaturm:jobs/completed@0.1.0";
    const SCHEMA_HASH: u64 =
        fnv1a_64_str("chromaturm:jobs/completed@0.1.0|JobCompletedEvent(job_id,pawn,kind)");

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(21);
        out.extend_from_slice(&self.job_id.to_u64().to_le_bytes());
        out.extend_from_slice(&self.pawn.to_u64().to_le_bytes());
        self.kind.encode_into(&mut out);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut cursor = 0usize;
        let job_id = JobId::new(read_u64(bytes, &mut cursor)?);
        let pawn = EntityId::from_u64(read_u64(bytes, &mut cursor)?);
        let kind = JobKind::decode_from(bytes, &mut cursor)?;
        ensure_eof(bytes, cursor)?;
        Ok(Self { job_id, pawn, kind })
    }
}

/// Tier 4 event emitted when a job is cancelled.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct JobCancelledEvent {
    pub job_id: JobId,
    pub previous_pawn: Option<EntityId>,
}

impl SliceContractEvent for JobCancelledEvent {
    const INTERFACE_ID: &'static str = "chromaturm:jobs/cancelled@0.1.0";
    const SCHEMA_HASH: u64 =
        fnv1a_64_str("chromaturm:jobs/cancelled@0.1.0|JobCancelledEvent(job_id,previous_pawn)");

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(17);
        out.extend_from_slice(&self.job_id.to_u64().to_le_bytes());
        write_opt_entity(&mut out, self.previous_pawn);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut cursor = 0usize;
        let job_id = JobId::new(read_u64(bytes, &mut cursor)?);
        let previous_pawn = read_opt_entity(bytes, &mut cursor)?;
        ensure_eof(bytes, cursor)?;
        Ok(Self {
            job_id,
            previous_pawn,
        })
    }
}
