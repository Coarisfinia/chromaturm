//! Pure shared Tier 3 / Tier 4 contract library for Interactive Doors & Fog-of-War
//! Reveal (`slice-doors`, GitHub Issue #56).
//!
//! Strictly `lib-*` only: zero `core-*`, `slice-*`, or `app-*` dependencies.

mod commands;
mod types;

pub use commands::{DoorStateChangedEvent, OrderDoorToggleCmd, RegisterDoorCmd};
pub use types::{
    DOOR_TOGGLE_JOB_CODE, DOORS_NAMESPACE, DOORS_SUMMARY_KEY, DoorRecordSnapshot, DoorState,
    DoorsSummarySnapshot, MAX_DOORS_IN_SNAPSHOT, RevealZoneBounds,
};

#[cfg(test)]
mod tests;
