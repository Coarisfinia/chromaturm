mod assign;

use chromaturm_slice_sdk::{
    ContractTopic, CoreCommand, CoreEvent, EventTopic, RawTypedStore, Slice, SliceError, Snapshot,
    TickOutput, TryReserveCmd, TypedStore, WorldQuery, decode_contract_commands,
};
use lib_jobs_contract::{
    AssignPawnJobCmd, CancelJobCmd, CompleteJobStepCmd, EnqueueJobCmd, JOBS_SUMMARY_KEY,
    JobAssignedEvent, JobCancelledEvent, JobCompletedEvent, JobId, JobStatus,
    PreTaskOpportunityEvent, PrependSubJobCmd, RegisterPreTaskHookCmd, SetPawnWorkPriorityCmd,
};
use lib_transport_contract::SetMoveTarget;

use crate::SLICE_ID;
use crate::state::{JobRecord, JobsSlice, PreTaskHookRecord, WorkPreference};
use crate::ui::project_jobs_panel;

use self::assign::resolve_job_target_pos;

impl JobsSlice {
    fn publish_state_and_hud(&mut self, store: &mut dyn RawTypedStore, out: &mut TickOutput) {
        let snap = self.summary_snapshot();
        if self.last_published_summary.as_ref() != Some(&snap) {
            let _ = store.set(JOBS_SUMMARY_KEY, &snap);
            out.push_contract_command(&project_jobs_panel(&snap));
            self.last_published_summary = Some(snap);
        }
    }
}

impl Slice for JobsSlice {
    fn id(&self) -> &'static str {
        SLICE_ID
    }

    fn subscriptions(&self) -> &[EventTopic] {
        &[
            EventTopic::TickStarted,
            EventTopic::EntityLifecycle,
            EventTopic::Reservation,
            EventTopic::SliceLifecycle,
        ]
    }

    fn published_contracts(&self) -> &[ContractTopic] {
        const PUBLISHED: &[ContractTopic] = &[
            ContractTopic::of::<PreTaskOpportunityEvent>(),
            ContractTopic::of::<JobAssignedEvent>(),
            ContractTopic::of::<JobCompletedEvent>(),
            ContractTopic::of::<JobCancelledEvent>(),
        ];
        PUBLISHED
    }

    fn handled_contract_commands(&self) -> &[ContractTopic] {
        const COMMANDS: &[ContractTopic] = &[
            ContractTopic::of_command::<EnqueueJobCmd>(),
            ContractTopic::of_command::<AssignPawnJobCmd>(),
            ContractTopic::of_command::<CancelJobCmd>(),
            ContractTopic::of_command::<SetPawnWorkPriorityCmd>(),
            ContractTopic::of_command::<CompleteJobStepCmd>(),
            ContractTopic::of_command::<RegisterPreTaskHookCmd>(),
            ContractTopic::of_command::<PrependSubJobCmd>(),
        ];
        COMMANDS
    }

    fn on_tick(
        &mut self,
        _tick: u64,
        events: &[CoreEvent],
        query: &dyn WorldQuery,
        store: &mut dyn RawTypedStore,
    ) -> TickOutput {
        let mut out = TickOutput::new();
        let mut saw_tick_started = false;

        for event in events {
            match event {
                CoreEvent::TickStarted(_) => saw_tick_started = true,
                CoreEvent::SliceUnmounted(unmounted_id) => {
                    self.hooks
                        .retain(|_, hook| hook.owner_slice != *unmounted_id);
                }
                CoreEvent::EntityDespawned(dead) => {
                    self.work_prefs.retain(|&(pawn, _), _| pawn != *dead);
                    let affected: Vec<JobId> = self
                        .jobs
                        .iter()
                        .filter(|(_, j)| {
                            j.assigned_pawn == Some(*dead)
                                && matches!(
                                    j.status,
                                    JobStatus::Reserved
                                        | JobStatus::InProgress
                                        | JobStatus::Blocked
                                )
                        })
                        .map(|(&id, _)| id)
                        .collect();
                    for id in affected {
                        if let Some(job) = self.jobs.get_mut(&id) {
                            job.status = JobStatus::Queued;
                            job.assigned_pawn = None;
                            job.move_dispatched = false;
                        }
                    }
                }
                CoreEvent::ReservationGranted(ev) => {
                    let matching: Vec<JobId> = self
                        .jobs
                        .iter()
                        .filter(|(_, j)| {
                            j.status == JobStatus::Reserved
                                && j.spec.target_entity == Some(ev.target)
                                && j.assigned_pawn == Some(ev.claimant)
                        })
                        .map(|(&id, _)| id)
                        .collect();
                    for job_id in matching {
                        self.activate_assigned_job(job_id, ev.claimant, query, &mut out);
                    }
                }
                CoreEvent::ReservationDenied(ev) => {
                    let mut pinned_to_cancel = Vec::new();
                    for (&job_id, job) in &mut self.jobs {
                        if job.status == JobStatus::Reserved
                            && job.spec.target_entity == Some(ev.target)
                            && job.assigned_pawn == Some(ev.claimant)
                        {
                            if job.pinned_pawn {
                                pinned_to_cancel.push(job_id);
                            } else {
                                job.status = JobStatus::Queued;
                                job.assigned_pawn = None;
                                job.move_dispatched = false;
                            }
                        }
                    }
                    for job_id in pinned_to_cancel {
                        self.cancel_job(job_id, query, &mut out);
                    }
                }
                _ => {}
            }
        }

        // 1. Register pre-task opportunity hooks.
        for cmd in decode_contract_commands::<RegisterPreTaskHookCmd>(events)
            .into_iter()
            .flatten()
        {
            if !cmd.hook_id.is_empty() {
                self.hooks.insert(
                    cmd.hook_id.clone(),
                    PreTaskHookRecord {
                        hook_id: cmd.hook_id,
                        owner_slice: cmd.owner_slice,
                        match_kind: cmd.match_kind,
                        match_tag: cmd.match_tag,
                    },
                );
            }
        }

        // 2. Apply pawn work priority updates.
        for cmd in decode_contract_commands::<SetPawnWorkPriorityCmd>(events)
            .into_iter()
            .flatten()
        {
            self.work_prefs.insert(
                (cmd.pawn, cmd.kind),
                WorkPreference {
                    priority: cmd.priority,
                    enabled: cmd.enabled,
                },
            );
        }

        // 3a. Enqueue new jobs first so same-tick enqueue + cancel still cancels cleanly.
        let mut enqueued_any = false;
        for cmd in decode_contract_commands::<EnqueueJobCmd>(events)
            .into_iter()
            .flatten()
        {
            let mut spec = cmd.spec;
            spec.required_work_ticks = spec.required_work_ticks.max(1);
            self.jobs
                .entry(spec.job_id)
                .or_insert_with(|| JobRecord::new_queued(spec));
            enqueued_any = true;
        }

        // 3b. Process explicit cancellations before `AssignPawnJobCmd` so released reservations
        //     settle ahead of same-tick pawn reassignment.
        for cmd in decode_contract_commands::<CancelJobCmd>(events)
            .into_iter()
            .flatten()
        {
            self.cancel_job(cmd.job_id, query, &mut out);
        }

        // 3c. Handle explicit player-ordered pawn-specific job assignments.
        for cmd in decode_contract_commands::<AssignPawnJobCmd>(events)
            .into_iter()
            .flatten()
        {
            if query.entity_transform(cmd.pawn).is_none() {
                continue;
            }
            let mut spec = cmd.spec;
            spec.required_work_ticks = spec.required_work_ticks.max(1);
            let job_id = spec.job_id;
            if self.jobs.contains_key(&job_id) {
                continue;
            }
            // Cancel any prior active/reserved job held by this pawn so direct orders respond immediately.
            let prior_jobs: Vec<JobId> = self
                .jobs
                .iter()
                .filter(|(_, j)| {
                    j.assigned_pawn == Some(cmd.pawn)
                        && matches!(
                            j.status,
                            JobStatus::Reserved | JobStatus::InProgress | JobStatus::Blocked
                        )
                })
                .map(|(&id, _)| id)
                .collect();
            for old_id in prior_jobs {
                self.cancel_job(old_id, query, &mut out);
            }
            let target_entity = spec.target_entity;
            let mut record = JobRecord::new_queued(spec);
            record.pinned_pawn = true;
            if let Some(target) = target_entity {
                record.status = JobStatus::Reserved;
                record.assigned_pawn = Some(cmd.pawn);
                self.jobs.insert(job_id, record);
                out.push_command(CoreCommand::TryReserve(TryReserveCmd {
                    target,
                    claimant: cmd.pawn,
                    ttl_ticks: assign::DEFAULT_RESERVATION_TTL_TICKS,
                }));
            } else {
                self.jobs.insert(job_id, record);
                self.activate_assigned_job(job_id, cmd.pawn, query, &mut out);
            }
        }

        // 4. Prepend opportunistic sub-jobs ahead of an assigned parent job (supporting chained
        //    pre-tasks when multiple hooks or slices prepend onto the same parent job).
        for cmd in decode_contract_commands::<PrependSubJobCmd>(events)
            .into_iter()
            .flatten()
        {
            let mut attach_parent_id = cmd.parent_job_id;
            for _ in 0..8 {
                let next_sub = self.jobs.get(&attach_parent_id).and_then(|p| {
                    (p.status == JobStatus::Blocked)
                        .then_some(p.blocked_by_sub_job)
                        .flatten()
                });
                match next_sub {
                    Some(sub_id) if sub_id != attach_parent_id => attach_parent_id = sub_id,
                    _ => break,
                }
            }

            let assigned_pawn = self
                .jobs
                .get(&attach_parent_id)
                .filter(|p| matches!(p.status, JobStatus::InProgress | JobStatus::Reserved))
                .and_then(|p| p.assigned_pawn);
            if let Some(pawn) = assigned_pawn {
                let mut sub_spec = cmd.sub_job;
                sub_spec.required_work_ticks = sub_spec.required_work_ticks.max(1);
                let sub_id = sub_spec.job_id;
                if self.jobs.contains_key(&sub_id) {
                    continue;
                }

                if let Some(parent) = self.jobs.get_mut(&attach_parent_id) {
                    parent.status = JobStatus::Blocked;
                    parent.blocked_by_sub_job = Some(sub_id);
                }

                let mut sub_record = JobRecord::new_queued(sub_spec);
                sub_record.parent_job_id = Some(attach_parent_id);
                sub_record.status = JobStatus::InProgress;
                sub_record.assigned_pawn = Some(pawn);
                sub_record.hook_emitted = true;
                let sub_target = resolve_job_target_pos(&sub_record, query);
                if sub_target.is_some() {
                    sub_record.move_dispatched = true;
                }
                let sub_kind = sub_record.spec.kind;
                self.jobs.insert(sub_id, sub_record);

                out.push_contract_event(&JobAssignedEvent {
                    job_id: sub_id,
                    pawn,
                    kind: sub_kind,
                });
                if let Some(target) = sub_target {
                    out.push_contract_command(&SetMoveTarget {
                        entity: pawn,
                        target,
                    });
                }
            }
        }

        // 5. Handle external work steps.
        for cmd in decode_contract_commands::<CompleteJobStepCmd>(events)
            .into_iter()
            .flatten()
        {
            let completed_now = if let Some(job) = self.jobs.get_mut(&cmd.job_id)
                && job.status == JobStatus::InProgress
                && job.assigned_pawn == Some(cmd.pawn)
            {
                job.work_done_ticks = job.work_done_ticks.saturating_add(cmd.work_ticks);
                job.work_done_ticks >= job.spec.required_work_ticks
            } else {
                false
            };
            if completed_now {
                self.complete_job(cmd.job_id, cmd.pawn, query, &mut out);
            }
        }

        if saw_tick_started {
            self.advance_in_progress_jobs(query, &mut out);
        }
        if saw_tick_started || enqueued_any {
            self.assign_queued_jobs(query, &mut out);
        }

        self.publish_state_and_hud(store, &mut out);
        out
    }

    fn save(&self) -> Result<Snapshot, SliceError> {
        self.save_state()
    }

    fn load(&mut self, snapshot: Snapshot) -> Result<(), SliceError> {
        self.load_state(snapshot)
    }
}
