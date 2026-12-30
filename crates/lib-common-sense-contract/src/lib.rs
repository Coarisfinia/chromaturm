//! Pure shared Tier 3 / Tier 4 contract library for Pawn Common Sense AI (GitHub Issue #34).
//!
//! Zero `core-*`, `slice-*`, or `app-*` dependencies — strictly pure Rust data types,
//! deterministic codecs, and typed Central Event Bus commands/events.

pub mod codec;
mod commands;
mod types;

#[cfg(test)]
mod tests;

pub use commands::{
    ConfigureCommonSenseCmd, OpportunisticPocketFillEvent, OpportunityRuleTriggeredEvent,
    RegisterOpportunityRuleCmd, RegisterPrepToolCmd, SetHazardTileCmd, ToolPrepExecutedEvent,
    UnregisterOpportunityRuleCmd,
};
pub use types::{
    COMMON_SENSE_NAMESPACE, COMMON_SENSE_SUMMARY_KEY, CommonSenseConfig,
    CommonSenseSummarySnapshot, HazardKind, JOB_KIND_CUSTOM_OPPORTUNITY, JOB_KIND_POCKET_FILL,
    JOB_KIND_SHRINK_PREP, OpportunityRuleSpec,
};
