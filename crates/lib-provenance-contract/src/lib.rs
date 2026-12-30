//! Pure shared Tier 3 / Tier 4 contract library for Entity Provenance History,
//! Deterministic Cyberpunk Name Registry, and Field Jury-Rigging (GitHub Issue #31).
//!
//! Zero `core-*`, `slice-*`, or `app-*` dependencies — strictly pure Rust data types,
//! deterministic name/day formatters, bounds-checked codecs, and typed Central Event Bus
//! commands and events.

pub mod codec;
mod commands;
pub mod naming;
mod types;

#[cfg(test)]
mod tests;

pub use commands::{
    AssignEntityNameCmd, GenerateEntityNameCmd, JuryRigCompletedEvent, JuryRigPartCmd,
    JuryRigRejectReason, JuryRigRejectedEvent, ProvenanceRecordedEvent, RecordProvenanceCmd,
};
pub use naming::{
    DEFAULT_NAME_SEED, EntityArchetype, TICKS_PER_CYBER_DAY, cyberpunk_day_tick,
    format_cyberpunk_day, generate_cyberpunk_name,
};
pub use types::{
    EntityProvenanceSnapshot, JuryRigRecord, MAX_PROVENANCE_ENTRIES_PER_ENTITY,
    PROVENANCE_NAMESPACE, PROVENANCE_SUMMARY_KEY, ProvenanceEntry, ProvenanceEventKind,
    ProvenanceSummarySnapshot, entity_provenance_key,
};
