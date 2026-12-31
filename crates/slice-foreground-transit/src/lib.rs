//! Uniform vertical slice: `slice-foreground-transit` (GitHub Issue #59).
//!
//! Owns the `+Z` foreground layer of Chromaturm's 2.5D Depth Sandwich:
//! - Ground-level `+Z` cyberpunk boulevard (delivery vans, gang trucks pulling up to the curb).
//! - Multi-altitude `+Z` flying-car sky-lanes with deterministic parallax hover-traffic.
//! - Functional world transit integrations: `RaidDispatchedEvent` -> raider drop vehicles,
//!   `MegacorpRetaliationEvent` -> megacorp sky-lane drones, and `HailInterTowerTransitCmd` ->
//!   `InterTowerShuttle` pickup & boarding.
//! - Readability safeguard: automatic `depth_fade_alpha` reduction when overlapping focused
//!   room/pawn bounds, and `click_through = true` on all foreground transit geometry.
//! - Compact vertical `TRANSIT` HUD panel projected via `lib-ui-contract`.

mod sim;
mod state;
mod ui;

pub use sim::ForegroundTransitSlice;
pub use state::{TransitState, VehicleRecord};
pub use ui::{TRANSIT_PANEL_ID, project_transit_panel};

/// Canonical slice ID matching `manifest.toml`.
pub const SLICE_ID: &str = "slice-foreground-transit";

/// Element IDs for foreground `+Z` vehicle archetypes.
pub const ELEMENT_AMBIENT_SPINNER: &str = "slice_foreground_transit:ambient_spinner";
pub const ELEMENT_DELIVERY_VAN: &str = "slice_foreground_transit:delivery_van";
pub const ELEMENT_GANG_TRUCK: &str = "slice_foreground_transit:gang_truck";
pub const ELEMENT_RAIDER_HOVER_VAN: &str = "slice_foreground_transit:raider_hover_van";
pub const ELEMENT_MEGACORP_DRONE: &str = "slice_foreground_transit:megacorp_drone";
pub const ELEMENT_RESTOCK_COURIER: &str = "slice_foreground_transit:restock_courier";
pub const ELEMENT_INTER_TOWER_SHUTTLE: &str = "slice_foreground_transit:inter_tower_shuttle";

#[cfg(test)]
#[path = "transit_tests.rs"]
mod tests;
