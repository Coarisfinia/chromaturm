use chromaturm_slice_sdk::{
    EntityId, SchemaTyped, SliceContractCommand, SliceContractEvent, VoxelPos,
};

use crate::{
    CancelJobCmd, CompleteJobStepCmd, EnqueueJobCmd, JobAssignedEvent, JobCancelledEvent,
    JobCompletedEvent, JobId, JobKind, JobPriority, JobSpec, JobStatus, JobSummaryEntry,
    JobsSummarySnapshot, PreTaskOpportunityEvent, PrependSubJobCmd, RegisterPreTaskHookCmd,
    SetPawnWorkPriorityCmd,
};

fn sample_spec(id: u64) -> JobSpec {
    JobSpec {
        job_id: JobId::new(id),
        kind: JobKind::Repair,
        title: "Repair Relay Node".into(),
        target_entity: Some(EntityId::new(9, 1)),
        target_voxel: Some(VoxelPos::new(12, 5, 2)),
        required_work_ticks: 4,
        priority: JobPriority::HIGH,
        pre_task_hook_tag: Some("field_disasm_prep".into()),
    }
}

#[test]
fn all_job_commands_and_events_round_trip() {
    let pawn = EntityId::new(3, 1);
    let enq = EnqueueJobCmd {
        spec: sample_spec(101),
    };
    assert_eq!(
        EnqueueJobCmd::decode_contract(&enq.encode_contract()).unwrap(),
        enq
    );

    let cancel = CancelJobCmd {
        job_id: JobId::new(101),
    };
    assert_eq!(
        CancelJobCmd::decode_contract(&cancel.encode_contract()).unwrap(),
        cancel
    );

    let prio = SetPawnWorkPriorityCmd {
        pawn,
        kind: JobKind::Custom(42),
        priority: JobPriority::URGENT,
        enabled: true,
    };
    assert_eq!(
        SetPawnWorkPriorityCmd::decode_contract(&prio.encode_contract()).unwrap(),
        prio
    );

    let step = CompleteJobStepCmd {
        job_id: JobId::new(101),
        pawn,
        work_ticks: 2,
    };
    assert_eq!(
        CompleteJobStepCmd::decode_contract(&step.encode_contract()).unwrap(),
        step
    );

    let hook = RegisterPreTaskHookCmd {
        hook_id: "common_sense:pocket_fill".into(),
        owner_slice: "slice-common-sense".into(),
        match_kind: Some(JobKind::Haul),
        match_tag: Some("pocket_fill".into()),
    };
    assert_eq!(
        RegisterPreTaskHookCmd::decode_contract(&hook.encode_contract()).unwrap(),
        hook
    );

    let opp = PreTaskOpportunityEvent {
        job_id: JobId::new(101),
        pawn,
        kind: JobKind::Haul,
        target_entity: Some(EntityId::new(8, 2)),
        target_voxel: Some(VoxelPos::new(4, 1, 2)),
        hook_tag: Some("pocket_fill".into()),
    };
    assert_eq!(
        PreTaskOpportunityEvent::decode_contract(&opp.encode_contract()).unwrap(),
        opp
    );

    let prepend = PrependSubJobCmd {
        parent_job_id: JobId::new(101),
        sub_job: sample_spec(202),
    };
    assert_eq!(
        PrependSubJobCmd::decode_contract(&prepend.encode_contract()).unwrap(),
        prepend
    );

    let assigned = JobAssignedEvent {
        job_id: JobId::new(101),
        pawn,
        kind: JobKind::Repair,
    };
    assert_eq!(
        JobAssignedEvent::decode_contract(&assigned.encode_contract()).unwrap(),
        assigned
    );

    let completed = JobCompletedEvent {
        job_id: JobId::new(101),
        pawn,
        kind: JobKind::Repair,
    };
    assert_eq!(
        JobCompletedEvent::decode_contract(&completed.encode_contract()).unwrap(),
        completed
    );

    let cancelled = JobCancelledEvent {
        job_id: JobId::new(101),
        previous_pawn: Some(pawn),
    };
    assert_eq!(
        JobCancelledEvent::decode_contract(&cancelled.encode_contract()).unwrap(),
        cancelled
    );
}

#[test]
fn jobs_summary_snapshot_round_trips() {
    let snap = JobsSummarySnapshot {
        total_queued: 2,
        total_active: 1,
        total_completed: 3,
        total_cancelled: 1,
        registered_hooks: 2,
        jobs: vec![JobSummaryEntry {
            job_id: JobId::new(7),
            kind: JobKind::Build,
            title: "Patch Catwalk".into(),
            status: JobStatus::InProgress,
            priority: JobPriority::URGENT,
            assigned_pawn: Some(EntityId::new(2, 0)),
            work_done_ticks: 2,
            required_work_ticks: 5,
            target_voxel: Some(VoxelPos::new(8, 5, 2)),
            parent_job_id: Some(JobId::new(3)),
        }],
    };
    let encoded = snap.encode();
    let decoded = JobsSummarySnapshot::decode(&encoded).unwrap();
    assert_eq!(decoded, snap);
}
