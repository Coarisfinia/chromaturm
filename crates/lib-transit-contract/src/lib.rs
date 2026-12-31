//! Pure shared Tier 3 / Tier 4 contract library for Foreground `+Z` Cyberpunk
//! Boulevard & Flying-Car Sky-Lanes (`slice-foreground-transit`, GitHub Issue #59).
//!
//! Strictly `lib-*` only: zero `core-*`, `slice-*`, or `app-*` dependencies.

pub mod codec;
mod commands;
mod events;
mod summary;
mod types;

pub use commands::{
    DispatchTransitVehicleCmd, HailInterTowerTransitCmd, RegisterTransitLaneCmd,
    SetForegroundFocusBoundsCmd,
};
pub use events::{
    InterTowerTransitBoardedEvent, TransitPassengersDisembarkedEvent, TransitVehicleArrivedEvent,
    TransitVehicleDispatchedEvent,
};
pub use summary::{ForegroundVehicleSnapshot, TransitSummarySnapshot};
pub use types::{
    DEFAULT_BOULEVARD_MAX_X, DEFAULT_BOULEVARD_MIN_X, DEFAULT_BOULEVARD_Y, DEFAULT_BOULEVARD_Z,
    DEFAULT_DEPTH_FADE_ALPHA, ForegroundFocusBounds, MAX_LANES_IN_SNAPSHOT,
    MAX_PASSENGERS_PER_VEHICLE, MAX_VEHICLES_IN_SNAPSHOT, TAG_FOREGROUND_TRANSIT,
    TRANSIT_NAMESPACE, TRANSIT_SUMMARY_KEY, TransitLaneId, TransitLaneKind, TransitLaneSpec,
    TransitMission, VehicleId, VehicleKind, VehiclePhase,
};

#[cfg(test)]
mod tests;
