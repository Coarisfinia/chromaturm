use std::collections::BTreeSet;

use chromaturm_slice_sdk::{
    CoreCommand, EntityId, ReleaseReservationCmd, TAG_ACTOR_PAWN, TickOutput, TryReserveCmd, Vec3,
    WorldQuery,
};
use lib_jobs_contract::{
    JobAssignedEvent, JobCancelledEvent, JobCompletedEvent, JobId, JobStatus,
    PreTaskOpportunityEvent,
};
use lib_transport_contract::SetMoveTarget;

use crate::state::{JobRecord, JobsSlice, voxel_center};

pub(super) const DEFAULT_RESERVATION_TTL_TICKS: u32 = 60;
pub(super) const WORK_REACH_DISTANCE: f32 = 1.65;

pub(super) fn resolve_job_target_pos(job: &JobRecord, query: &dyn WorldQuery) -> Option<Vec3> {
    if let Some(voxel) = job.spec.target_voxel {
        return Some(voxel_center(voxel));
    }
    job.spec
        .target_entity
        .and_then(|e| query.entity_transform(e))
        .map(|tf| tf.position)
}

impl JobsSlice {
    pub(super) fn activate_assigned_job(
        &mut self,
        job_id: JobId,
        pawn: EntityId,
        query: &dyn WorldQuery,
        out: &mut TickOutput,
    ) {
        let Some(job) = self.jobs.get(&job_id) else {
            return;
        };
        let kind = job.spec.kind;
        let hook_tag = job.spec.pre_task_hook_tag.clone();
        let target_entity = job.spec.target_entity;
        let target_voxel = job.spec.target_voxel;
        let should_emit_hook =
            !job.hook_emitted && self.any_hook_matches(kind, hook_tag.as_deref());
        let move_target = resolve_job_target_pos(job, query);

        if let Some(job) = self.jobs.get_mut(&job_id) {
            job.status = JobStatus::InProgress;
            job.assigned_pawn = Some(pawn);
            if should_emit_hook {
                job.hook_emitted = true;
            }
            if move_target.is_some() {
                job.move_dispatched = true;
            }
        }

        out.push_contract_event(&JobAssignedEvent { job_id, pawn, kind });

        if should_emit_hook {
            out.push_contract_event(&PreTaskOpportunityEvent {
                job_id,
                pawn,
                kind,
                target_entity,
                target_voxel,
                hook_tag,
            });
        }

        if let Some(target) = move_target {
            out.push_contract_command(&SetMoveTarget {
                entity: pawn,
                target,
            });
        }
    }

    pub(super) fn complete_job(
        &mut self,
        job_id: JobId,
        pawn: EntityId,
        query: &dyn WorldQuery,
        out: &mut TickOutput,
    ) {
        let (kind, target_entity, parent_id) = match self.jobs.get_mut(&job_id) {
            Some(job) if job.status == JobStatus::InProgress => {
                job.status = JobStatus::Completed;
                job.work_done_ticks = job.spec.required_work_ticks;
                (job.spec.kind, job.spec.target_entity, job.parent_job_id)
            }
            _ => return,
        };

        self.total_completed = self.total_completed.saturating_add(1);
        if let Some(target) = target_entity {
            out.push_command(CoreCommand::ReleaseReservation(ReleaseReservationCmd {
                target,
                claimant: pawn,
            }));
        }
        out.push_contract_event(&JobCompletedEvent { job_id, pawn, kind });

        // If this was a prepended sub-job, resume the blocked parent job seamlessly.
        if let Some(pid) = parent_id
            && let Some(parent) = self.jobs.get_mut(&pid)
            && parent.status == JobStatus::Blocked
            && parent.blocked_by_sub_job == Some(job_id)
        {
            parent.status = JobStatus::InProgress;
            parent.blocked_by_sub_job = None;
            parent.move_dispatched = false;
            if let Some(target) = resolve_job_target_pos(parent, query) {
                parent.move_dispatched = true;
                out.push_contract_command(&SetMoveTarget {
                    entity: pawn,
                    target,
                });
            }
        }
    }

    pub(super) fn cancel_job(
        &mut self,
        job_id: JobId,
        query: &dyn WorldQuery,
        out: &mut TickOutput,
    ) {
        let Some(job) = self.jobs.get_mut(&job_id) else {
            return;
        };
        if matches!(job.status, JobStatus::Completed | JobStatus::Cancelled) {
            return;
        }
        let previous_pawn = job.assigned_pawn;
        let target_entity = job.spec.target_entity;
        let parent_id = job.parent_job_id;
        let sub_job_id = job.blocked_by_sub_job;
        job.status = JobStatus::Cancelled;
        job.assigned_pawn = None;
        self.total_cancelled = self.total_cancelled.saturating_add(1);

        if let (Some(target), Some(pawn)) = (target_entity, previous_pawn) {
            out.push_command(CoreCommand::ReleaseReservation(ReleaseReservationCmd {
                target,
                claimant: pawn,
            }));
        }
        out.push_contract_event(&JobCancelledEvent {
            job_id,
            previous_pawn,
        });

        // If this was a prepended sub-job and its parent is still Blocked waiting on it,
        // resume the parent job so the pawn is never soft-locked.
        if let Some(pid) = parent_id
            && let Some(parent) = self.jobs.get_mut(&pid)
            && parent.status == JobStatus::Blocked
            && parent.blocked_by_sub_job == Some(job_id)
        {
            parent.status = JobStatus::InProgress;
            parent.blocked_by_sub_job = None;
            parent.move_dispatched = false;
            if let Some(pawn) = previous_pawn
                && query.entity_transform(pawn).is_some()
                && let Some(target) = resolve_job_target_pos(parent, query)
            {
                parent.move_dispatched = true;
                out.push_contract_command(&SetMoveTarget {
                    entity: pawn,
                    target,
                });
            }
        }

        if let Some(sub_id) = sub_job_id {
            self.cancel_job(sub_id, query, out);
        }
    }

    pub(super) fn advance_in_progress_jobs(
        &mut self,
        query: &dyn WorldQuery,
        out: &mut TickOutput,
    ) {
        let active_jobs: Vec<(JobId, EntityId)> = self
            .jobs
            .iter()
            .filter_map(|(&id, j)| {
                (j.status == JobStatus::InProgress).then_some((id, j.assigned_pawn?))
            })
            .collect();

        for (job_id, pawn) in active_jobs {
            let Some(job) = self.jobs.get(&job_id) else {
                continue;
            };
            let target_pos = resolve_job_target_pos(job, query);
            let in_reach = match (target_pos, query.entity_transform(pawn)) {
                (Some(t), Some(tf)) => tf.position.distance(t) <= WORK_REACH_DISTANCE,
                (None, Some(_)) => true,
                _ => false,
            };

            if in_reach {
                let done = if let Some(job) = self.jobs.get_mut(&job_id) {
                    job.work_done_ticks = job.work_done_ticks.saturating_add(1);
                    job.work_done_ticks >= job.spec.required_work_ticks
                } else {
                    false
                };
                if done {
                    self.complete_job(job_id, pawn, query, out);
                }
            } else if let Some(target) = target_pos
                && let Some(job) = self.jobs.get_mut(&job_id)
                && !job.move_dispatched
            {
                job.move_dispatched = true;
                out.push_contract_command(&SetMoveTarget {
                    entity: pawn,
                    target,
                });
            }
        }
    }

    pub(super) fn assign_queued_jobs(&mut self, query: &dyn WorldQuery, out: &mut TickOutput) {
        let pawns = query.entities_with_tag(TAG_ACTOR_PAWN);
        let mut claimed_targets: BTreeSet<EntityId> = BTreeSet::new();
        for job in self.jobs.values() {
            if matches!(
                job.status,
                JobStatus::Reserved | JobStatus::InProgress | JobStatus::Blocked
            ) && let Some(t) = job.spec.target_entity
            {
                claimed_targets.insert(t);
            }
        }

        for pawn in pawns {
            if self.pawn_has_active_job(pawn) {
                continue;
            }

            let best_job_id = self
                .jobs
                .values()
                .filter(|j| j.status == JobStatus::Queued)
                .filter(|j| self.pawn_work_pref(pawn, j.spec.kind).enabled)
                .filter(|j| match j.spec.target_entity {
                    None => true,
                    Some(target) => {
                        !claimed_targets.contains(&target)
                            && query
                                .is_reserved(target)
                                .is_none_or(|holder| holder == pawn)
                    }
                })
                .min_by_key(|j| {
                    let pref = self.pawn_work_pref(pawn, j.spec.kind);
                    (
                        pref.priority.as_u8(),
                        j.spec.priority.as_u8(),
                        j.spec.job_id.to_u64(),
                    )
                })
                .map(|j| j.spec.job_id);

            let Some(job_id) = best_job_id else {
                continue;
            };

            let target_entity = self.jobs.get(&job_id).and_then(|j| j.spec.target_entity);
            if let Some(target) = target_entity {
                claimed_targets.insert(target);
                if let Some(job) = self.jobs.get_mut(&job_id) {
                    job.status = JobStatus::Reserved;
                    job.assigned_pawn = Some(pawn);
                }
                out.push_command(CoreCommand::TryReserve(TryReserveCmd {
                    target,
                    claimant: pawn,
                    ttl_ticks: DEFAULT_RESERVATION_TTL_TICKS,
                }));
            } else {
                self.activate_assigned_job(job_id, pawn, query, out);
            }
        }
    }
}
