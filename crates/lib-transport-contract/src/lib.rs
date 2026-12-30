//! Pure shared Tier 3 / Tier 4 contract library for Chromaturm's background
//! `-Z` vertical transport layer and anatomy-driven vertical movement status.
//!
//! Enables `slice-transport` and `slice-movement` to interoperate with 100%
//! compile-time type safety and zero direct `slice-*` crate coupling.

mod commands;
mod types;

pub use commands::{
    RegisterTransportShaftCmd, RemoveTransportShaftCmd, SetMoveTarget, SetPawnCargoCmd,
    SetShaftPowerCmd, TransportRejectedEvent,
};
pub use types::{
    CargoClass, MAX_TRANSPORT_SHAFTS, MOVEMENT_NAMESPACE, MovementStatusSnapshot,
    TRANSPORT_NAMESPACE, TRANSPORT_NETWORK_KEY, TransportNetworkSnapshot, TransportRejectReason,
    TransportShaftDesc, TransportShaftKind, VerticalTravelMode, entity_movement_status_key,
};

#[cfg(test)]
mod tests;
