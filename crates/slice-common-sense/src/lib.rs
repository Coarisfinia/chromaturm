//! Uniform vertical slice: `slice-common-sense` (20th workspace slice).
//!
//! Implements RimWorld-Common-Sense / Pick-Up-And-Haul style opportunistic intelligence
//! (GitHub Issue #34):
//! - **Opportunistic Pocket-Fill Before Heavy Haul:** evaluates haulable loot within
//!   `radius N` fitting remaining personal container `weight_kg` + `volume_l` capacity.
//! - **Strict Visibility & Safety Gating:** never picks up or detours into unexplored
//!   fog-of-war cells or active hazard tiles.
//! - **Automatic Tool/Equipment Prep Queuing (Shrink Ray Showcase):** automatically
//!   queues a shrink pre-task ahead of bulky furniture hauls when the pawn carries a
//!   Shrink Ray, invoking `ApplyShrinkCmd` without double-shrinking.
//! - **Slice-Extensible Opportunity Rules:** integrates with `slice-jobs`'s
//!   `PreTaskOpportunityEvent` / chained `PrependSubJobCmd` and exposes typed
//!   `RegisterOpportunityRuleCmd` for peer slices.

pub mod content;
mod sim;
mod state;
pub mod ui;

#[cfg(test)]
mod tests;

pub const SLICE_ID: &str = "slice-common-sense";

pub use content::{
    ELEMENT_SHRINK_RAY, HOOK_ID_COMMON_SENSE, SHRINK_RAY_ITEM_NAME, shrink_ray_equipment_spec,
};
pub use lib_common_sense_contract::{
    COMMON_SENSE_NAMESPACE, COMMON_SENSE_SUMMARY_KEY, CommonSenseConfig,
    CommonSenseSummarySnapshot, ConfigureCommonSenseCmd, HazardKind, JOB_KIND_CUSTOM_OPPORTUNITY,
    JOB_KIND_POCKET_FILL, JOB_KIND_SHRINK_PREP, OpportunisticPocketFillEvent, OpportunityRuleSpec,
    OpportunityRuleTriggeredEvent, RegisterOpportunityRuleCmd, RegisterPrepToolCmd,
    SetHazardTileCmd, ToolPrepExecutedEvent, UnregisterOpportunityRuleCmd,
};
pub use state::CommonSenseSlice;
pub use ui::{COMMON_SENSE_PANEL_ID, project_common_sense_panel};
