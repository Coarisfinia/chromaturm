//! Uniform vertical slice: `slice-movement`.
//!
//! Owns per-entity movement waypoints (Tier 2 internal state), accepts typed
//! [`SetMoveTarget`] and [`SetPawnCargoCmd`] Tier 4 contract commands through the
//! Central Event Bus, submits domain-agnostic async multi-core COW path requests
//! with anatomy-derived climbing costs + `-Z` transport shaft hints, caches resolved
//! paths per pawn, invalidates cached paths strictly when relevant voxel chunks become
//! dirty, and emits strictly typed [`CoreCommand::MoveEntity`] commands.

mod sim;
mod state;

pub use lib_transport_contract::{
    CargoClass, MovementStatusSnapshot, SetMoveTarget, SetPawnCargoCmd, TransportRejectReason,
    TransportRejectedEvent, VerticalTravelMode, entity_movement_status_key,
};
pub use sim::evaluate_climb_speed;
pub use state::{CachedPawnPath, MovementSlice, voxel_to_chunk_coord};

#[cfg(test)]
mod movement_tests;

mod content;
