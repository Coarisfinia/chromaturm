use chromaturm_core::{
    ContractTopic, CoreCommand, CoreEvent, CorePrimitive, ElementRegistration, EventTopic,
    FallbackChain, RawTypedStore, Simulation, SimulationConfig, Slice, SpawnEntityCmd,
    TAG_ACTOR_PAWN, TickOutput, Transform, TypedStore, VoxelPos, WorldQuery,
    decode_contract_events,
};
use lib_jobs_contract::{
    CancelJobCmd, CompleteJobStepCmd, EnqueueJobCmd, JOBS_SUMMARY_KEY, JobId, JobKind, JobPriority,
    JobSpec, JobStatus, PreTaskOpportunityEvent, PrependSubJobCmd, RegisterPreTaskHookCmd,
    SetPawnWorkPriorityCmd,
};

use crate::JobsSlice;

#[derive(Debug, Default)]
struct PawnTagSlice;

impl Slice for PawnTagSlice {
    fn id(&self) -> &'static str {
        "test-pawn-tag"
    }

    fn subscriptions(&self) -> &[EventTopic] {
        &[]
    }

    fn registered_elements(&self) -> Vec<ElementRegistration> {
        vec![
            ElementRegistration::new(
                "test:pawn",
                FallbackChain::builder().floor(CorePrimitive::ActorPawn),
            )
            .with_tag(TAG_ACTOR_PAWN),
            ElementRegistration::new(
                "test:machine",
                FallbackChain::builder().floor(CorePrimitive::PropStatic),
            ),
        ]
    }

    fn on_tick(
        &mut self,
        _tick: u64,
        _events: &[CoreEvent],
        _query: &dyn WorldQuery,
        _store: &mut dyn RawTypedStore,
    ) -> TickOutput {
        TickOutput::new()
    }
}

#[derive(Debug, Default)]
struct CommonSenseMockSlice {
    registered: bool,
    injected: bool,
}

impl Slice for CommonSenseMockSlice {
    fn id(&self) -> &'static str {
        "test-common-sense"
    }

    fn subscriptions(&self) -> &[EventTopic] {
        &[EventTopic::TickStarted]
    }

    fn contract_subscriptions(&self) -> &[ContractTopic] {
        const SUBS: &[ContractTopic] = &[ContractTopic::of::<PreTaskOpportunityEvent>()];
        SUBS
    }

    fn on_tick(
        &mut self,
        _tick: u64,
        events: &[CoreEvent],
        _query: &dyn WorldQuery,
        _store: &mut dyn RawTypedStore,
    ) -> TickOutput {
        let mut out = TickOutput::new();
        if !self.registered {
            self.registered = true;
            out.push_contract_command(&RegisterPreTaskHookCmd {
                hook_id: "common_sense:pocket_fill".into(),
                owner_slice: self.id().into(),
                match_kind: Some(JobKind::Haul),
                match_tag: Some("haul_prep".into()),
            });
        }
        for opp in decode_contract_events::<PreTaskOpportunityEvent>(events)
            .into_iter()
            .flatten()
        {
            if !self.injected {
                self.injected = true;
                out.push_contract_command(&PrependSubJobCmd {
                    parent_job_id: opp.job_id,
                    sub_job: JobSpec {
                        job_id: JobId::new(9001),
                        kind: JobKind::Custom(77),
                        title: "Fill Pockets Before Haul".into(),
                        target_entity: None,
                        target_voxel: None,
                        required_work_ticks: 1,
                        priority: JobPriority::URGENT,
                        pre_task_hook_tag: None,
                    },
                });
            }
        }
        out
    }
}

#[test]
fn priority_ordering_atomic_reservation_and_completion() {
    let mut sim = Simulation::new(SimulationConfig::default());
    sim.mount_slice(Box::new(PawnTagSlice)).unwrap();
    sim.mount_slice(Box::new(JobsSlice::new())).unwrap();

    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "test:pawn".into(),
        transform: Transform::from_xyz(2.0, 1.0, 2.0),
        mesh: None,
    }));
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "test:pawn".into(),
        transform: Transform::from_xyz(2.5, 1.0, 2.0),
        mesh: None,
    }));
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "test:machine".into(),
        transform: Transform::from_xyz(2.2, 1.0, 2.0),
        mesh: None,
    }));
    sim.sim_tick();

    let ids = sim.entity_ids();
    let pawn_a = ids[0];
    let pawn_b = ids[1];
    let machine = ids[2];

    // Prefer Repair over Build for Pawn A.
    sim.dispatch_contract_command(&SetPawnWorkPriorityCmd {
        pawn: pawn_a,
        kind: JobKind::Repair,
        priority: JobPriority::URGENT,
        enabled: true,
    });
    sim.dispatch_contract_command(&SetPawnWorkPriorityCmd {
        pawn: pawn_a,
        kind: JobKind::Build,
        priority: JobPriority::LOW,
        enabled: true,
    });

    // Enqueue two jobs targeting the SAME machine entity -> only ONE pawn may claim it!
    sim.dispatch_contract_command(&EnqueueJobCmd {
        spec: JobSpec {
            job_id: JobId::new(1),
            kind: JobKind::Repair,
            title: "Repair Vending Core".into(),
            target_entity: Some(machine),
            target_voxel: Some(VoxelPos::new(2, 1, 2)),
            required_work_ticks: 2,
            priority: JobPriority::HIGH,
            pre_task_hook_tag: None,
        },
    });
    sim.dispatch_contract_command(&EnqueueJobCmd {
        spec: JobSpec {
            job_id: JobId::new(2),
            kind: JobKind::Build,
            title: "Duplicate Machine Job".into(),
            target_entity: Some(machine),
            target_voxel: Some(VoxelPos::new(2, 1, 2)),
            required_work_ticks: 2,
            priority: JobPriority::NORMAL,
            pre_task_hook_tag: None,
        },
    });

    // Tick 1: Pawn A claims job 1 via TryReserve; job 2 cannot also reserve `machine` on same tick.
    sim.sim_tick();
    let snap_1 = sim.store().get(JOBS_SUMMARY_KEY).unwrap().unwrap();
    let j1 = snap_1
        .jobs
        .iter()
        .find(|j| j.job_id == JobId::new(1))
        .unwrap();
    let j2 = snap_1
        .jobs
        .iter()
        .find(|j| j.job_id == JobId::new(2))
        .unwrap();
    assert_eq!(j1.assigned_pawn, Some(pawn_a));
    assert_eq!(j1.status, JobStatus::InProgress);
    assert_eq!(j2.status, JobStatus::Queued);
    assert_ne!(j2.assigned_pawn, Some(pawn_b));

    // Tick 2 + 3: Pawn A is within reach of (2,1,2) so job 1 completes and releases reservation!
    sim.sim_tick();
    sim.sim_tick();
    let snap_3 = sim.store().get(JOBS_SUMMARY_KEY).unwrap().unwrap();
    let j1_done = snap_3
        .jobs
        .iter()
        .find(|j| j.job_id == JobId::new(1))
        .unwrap();
    assert_eq!(j1_done.status, JobStatus::Completed);
    assert!(snap_3.total_completed >= 1);
}

#[test]
fn pre_task_hook_prepends_sub_job_and_resumes_parent_then_save_load() {
    let mut sim = Simulation::new(SimulationConfig::default());
    sim.mount_slice(Box::new(PawnTagSlice)).unwrap();
    sim.mount_slice(Box::new(JobsSlice::new())).unwrap();
    sim.mount_slice(Box::new(CommonSenseMockSlice::default()))
        .unwrap();

    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "test:pawn".into(),
        transform: Transform::from_xyz(1.0, 1.0, 1.0),
        mesh: None,
    }));
    sim.sim_tick(); // Tick 0: spawns pawn & registers pre-task hook

    sim.dispatch_contract_command(&EnqueueJobCmd {
        spec: JobSpec {
            job_id: JobId::new(50),
            kind: JobKind::Haul,
            title: "Haul Coolant Crate".into(),
            target_entity: None,
            target_voxel: Some(VoxelPos::new(1, 1, 1)),
            required_work_ticks: 2,
            priority: JobPriority::HIGH,
            pre_task_hook_tag: Some("haul_prep".into()),
        },
    });
    sim.sim_tick(); // Tick 1: assigns job 50 -> emits PreTaskOpportunityEvent -> prepends sub-job 9001 -> parent blocked

    let snap_blocked = sim.store().get(JOBS_SUMMARY_KEY).unwrap().unwrap();
    assert_eq!(snap_blocked.registered_hooks, 1);
    let parent = snap_blocked
        .jobs
        .iter()
        .find(|j| j.job_id == JobId::new(50))
        .unwrap();
    let sub = snap_blocked
        .jobs
        .iter()
        .find(|j| j.job_id == JobId::new(9001))
        .unwrap();
    assert_eq!(parent.status, JobStatus::Blocked);
    assert_eq!(sub.status, JobStatus::InProgress);
    assert_eq!(sub.parent_job_id, Some(JobId::new(50)));

    // Tick 2: sub-job 9001 completes (1 tick) and automatically resumes parent job 50!
    sim.sim_tick();
    let snap_resumed = sim.store().get(JOBS_SUMMARY_KEY).unwrap().unwrap();
    let parent_resumed = snap_resumed
        .jobs
        .iter()
        .find(|j| j.job_id == JobId::new(50))
        .unwrap();
    assert_eq!(parent_resumed.status, JobStatus::InProgress);

    // Save & load round-trip preserves jobs & hooks cleanly.
    let save_bytes = sim.capture_save_snapshot().encode();
    let decoded = chromaturm_core::SaveGameSnapshot::decode(&save_bytes).unwrap();
    let mut restored = Simulation::new(SimulationConfig::default());
    restored.mount_slice(Box::new(PawnTagSlice)).unwrap();
    restored.mount_slice(Box::new(JobsSlice::new())).unwrap();
    restored.restore_save_snapshot(&decoded).unwrap();
    restored.sim_tick();
    let snap_restored = restored.store().get(JOBS_SUMMARY_KEY).unwrap().unwrap();
    assert_eq!(snap_restored.registered_hooks, 1);

    // Explicit CompleteJobStepCmd & CancelJobCmd work cleanly.
    let pawn = restored.entity_ids()[0];
    restored.dispatch_contract_command(&CompleteJobStepCmd {
        job_id: JobId::new(50),
        pawn,
        work_ticks: 5,
    });
    restored.dispatch_contract_command(&EnqueueJobCmd {
        spec: JobSpec {
            job_id: JobId::new(77),
            kind: JobKind::Hack,
            title: "Cancelable Hack".into(),
            target_entity: None,
            target_voxel: None,
            required_work_ticks: 5,
            priority: JobPriority::LOW,
            pre_task_hook_tag: None,
        },
    });
    restored.dispatch_contract_command(&CancelJobCmd {
        job_id: JobId::new(77),
    });
    restored.sim_tick();
    let snap_final = restored.store().get(JOBS_SUMMARY_KEY).unwrap().unwrap();
    assert!(snap_final.total_cancelled >= 1);
}

#[test]
fn cancelling_prepended_sub_job_resumes_blocked_parent_job() {
    let mut sim = Simulation::new(SimulationConfig::default());
    sim.mount_slice(Box::new(PawnTagSlice)).unwrap();
    sim.mount_slice(Box::new(JobsSlice::new())).unwrap();

    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "test:pawn".into(),
        transform: Transform::from_xyz(1.0, 1.0, 1.0),
        mesh: None,
    }));
    sim.sim_tick();

    sim.dispatch_contract_command(&EnqueueJobCmd {
        spec: JobSpec {
            job_id: JobId::new(80),
            kind: JobKind::Haul,
            title: "Parent Haul".into(),
            target_entity: None,
            target_voxel: None,
            required_work_ticks: 4,
            priority: JobPriority::URGENT,
            pre_task_hook_tag: None,
        },
    });
    sim.sim_tick();

    sim.dispatch_contract_command(&PrependSubJobCmd {
        parent_job_id: JobId::new(80),
        sub_job: JobSpec {
            job_id: JobId::new(81),
            kind: JobKind::Custom(3401),
            title: "Cancelable Sub-Job".into(),
            target_entity: None,
            target_voxel: None,
            required_work_ticks: 4,
            priority: JobPriority::URGENT,
            pre_task_hook_tag: None,
        },
    });
    sim.sim_tick();
    let snap_blocked = sim.store().get(JOBS_SUMMARY_KEY).unwrap().unwrap();
    assert_eq!(
        snap_blocked
            .jobs
            .iter()
            .find(|j| j.job_id == JobId::new(80))
            .unwrap()
            .status,
        JobStatus::Blocked
    );

    // Cancelling the sub-job must resume the blocked parent job instead of deadlocking it.
    sim.dispatch_contract_command(&CancelJobCmd {
        job_id: JobId::new(81),
    });
    sim.sim_tick();
    let snap_resumed = sim.store().get(JOBS_SUMMARY_KEY).unwrap().unwrap();
    assert_eq!(
        snap_resumed
            .jobs
            .iter()
            .find(|j| j.job_id == JobId::new(80))
            .unwrap()
            .status,
        JobStatus::InProgress
    );
}
