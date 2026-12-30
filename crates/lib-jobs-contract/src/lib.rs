//! Pure shared Tier 3 / Tier 4 contract library for Chromaturm's dynamic job
//! manager (`slice-jobs`), pawn work priorities, and slice-extensible pre-task
//! opportunity hooks (ready for Pawn Common Sense AI #34 and Dynamic Field
//! Disassembly #28).
//!
//! Strictly `lib-*` only: zero `core-*`, `slice-*`, or `app-*` dependencies.

mod commands;
mod types;

pub use commands::{
    AssignPawnJobCmd, CancelJobCmd, CompleteJobStepCmd, EnqueueJobCmd, JobAssignedEvent,
    JobCancelledEvent, JobCompletedEvent, PreTaskOpportunityEvent, PrependSubJobCmd,
    RegisterPreTaskHookCmd, SetPawnWorkPriorityCmd,
};
pub use types::{
    JOBS_NAMESPACE, JOBS_SUMMARY_KEY, JobId, JobKind, JobPriority, JobSpec, JobStatus,
    JobSummaryEntry, JobsSummarySnapshot, MAX_JOBS_IN_SNAPSHOT,
};

#[cfg(test)]
mod tests;
