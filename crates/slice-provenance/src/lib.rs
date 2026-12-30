//! Uniform vertical slice: `slice-provenance` (21st workspace slice).
//!
//! Implements three tightly integrated signature Chromaturm mechanics (GitHub Issue #31):
//! - **Deterministic Cyberpunk Name Registry:** assigns persistent, seeded cyberpunk names
//!   to pawns, security drones, corporations, vending machines, turrets, and salvaged parts.
//! - **Per-Entity Provenance History ("Ship of Theseus" Lineage):** bounded, ring-safe,
//!   actor-despawn-safe lineage log with deterministic cyberpunk calendar formatting
//!   (e.g. `"Fibblecorp Security Drone Herbert shot this arm on day 3z5"`).
//! - **Field Jury-Rigging (No Surgery Bench):** bolts salvaged mechanical parts (or
//!   on-the-spot field-disassembled drones/turrets/machines) onto missing anatomical
//!   sockets, restoring partial limb function with a `-Stability` tradeoff, mounting a
//!   visibly mismatched industrial prosthetic on the procedural rig, and recording full
//!   lineage on both the salvage part and recipient pawn.

pub mod content;
mod sim;
mod state;
pub mod ui;

#[cfg(test)]
mod tests;

pub const SLICE_ID: &str = "slice-provenance";

pub use content::{
    JURY_RIG_RESTORE_FRACTION, JURY_RIG_STABILITY_PENALTY, MODIFIER_JURY_RIG_STABILITY,
    jury_rig_prosthetic_attachment,
};
pub use lib_provenance_contract::{
    AssignEntityNameCmd, DEFAULT_NAME_SEED, EntityArchetype, EntityProvenanceSnapshot,
    GenerateEntityNameCmd, JuryRigCompletedEvent, JuryRigPartCmd, JuryRigRecord,
    JuryRigRejectReason, JuryRigRejectedEvent, MAX_PROVENANCE_ENTRIES_PER_ENTITY,
    PROVENANCE_NAMESPACE, PROVENANCE_SUMMARY_KEY, ProvenanceEntry, ProvenanceEventKind,
    ProvenanceRecordedEvent, ProvenanceSummarySnapshot, RecordProvenanceCmd, TICKS_PER_CYBER_DAY,
    cyberpunk_day_tick, entity_provenance_key, format_cyberpunk_day, generate_cyberpunk_name,
};
pub use state::ProvenanceSlice;
pub use ui::{PROVENANCE_PANEL_ID, project_provenance_panel};
