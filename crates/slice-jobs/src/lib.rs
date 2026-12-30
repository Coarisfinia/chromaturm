//! Uniform vertical slice: `slice-jobs` (18th workspace slice).
//!
//! Manages the colony job queue, per-pawn work priorities, atomic `TryReserve`
//! target leases, movement dispatch via `lib-transport-contract::SetMoveTarget`,
//! slice-extensible pre-task opportunity hooks (`PreTaskOpportunityEvent` +
//! `PrependSubJobCmd`), and a stateless Approach B `JOBS` HUD panel docked into
//! `slice-ui-base`.

mod sim;
mod state;
mod ui;

pub const SLICE_ID: &str = "slice-jobs";

pub use lib_jobs_contract::{
    CancelJobCmd, CompleteJobStepCmd, EnqueueJobCmd, JOBS_NAMESPACE, JOBS_SUMMARY_KEY,
    JobAssignedEvent, JobCancelledEvent, JobCompletedEvent, JobId, JobKind, JobPriority, JobSpec,
    JobStatus, JobSummaryEntry, JobsSummarySnapshot, PreTaskOpportunityEvent, PrependSubJobCmd,
    RegisterPreTaskHookCmd, SetPawnWorkPriorityCmd,
};
pub use state::{JobRecord, JobsSlice, PreTaskHookRecord};
pub use ui::{JOBS_PANEL_ID, project_jobs_panel};

#[cfg(test)]
mod tests;
