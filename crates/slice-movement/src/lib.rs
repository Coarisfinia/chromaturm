//! Uniform vertical slice: `slice-movement`.
//!
//! Owns per-entity movement waypoints (Tier 2 internal state), accepts typed
//! [`SetMoveTarget`] and [`SetPawnCargoCmd`] Tier 4 contract commands through the
//! Central Event Bus, performs anatomy-driven vertical climbing/vaulting (scaled by
//! intact limbs + `Tempo` from `lib-stat-contract`), automatically routes between
//! floors using the fastest available background `-Z` transport shaft published by
//! `slice-transport`, and emits strictly typed [`CoreCommand::MoveEntity`] commands.

mod sim;
mod state;

use chromaturm_slice_sdk::{CodecError, EntityId, SliceContractCommand, Vec3, fnv1a_64_str};

pub use lib_transport_contract::{
    CargoClass, MovementStatusSnapshot, SetPawnCargoCmd, TransportRejectReason,
    TransportRejectedEvent, VerticalTravelMode, entity_movement_status_key,
};
pub use sim::evaluate_climb_speed;
pub use state::MovementSlice;

/// Tier 4 typed slice command directing `slice-movement` to steer `entity` toward `target`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SetMoveTarget {
    pub entity: EntityId,
    pub target: Vec3,
}

impl SliceContractCommand for SetMoveTarget {
    const INTERFACE_ID: &'static str = "chromaturm:movement/set_target@0.1.0";
    const SCHEMA_HASH: u64 =
        fnv1a_64_str("chromaturm:movement/set_target@0.1.0|SetMoveTarget(entity:u64,target:vec3)");

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(20);
        out.extend_from_slice(&self.entity.to_u64().to_le_bytes());
        out.extend_from_slice(&self.target.x.to_le_bytes());
        out.extend_from_slice(&self.target.y.to_le_bytes());
        out.extend_from_slice(&self.target.z.to_le_bytes());
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        if bytes.len() < 20 {
            return Err(CodecError::UnexpectedEof);
        }
        if bytes.len() > 20 {
            return Err(CodecError::TrailingBytes);
        }
        let entity = EntityId::from_u64(u64::from_le_bytes(bytes[0..8].try_into().expect("8")));
        let x = f32::from_le_bytes(bytes[8..12].try_into().expect("4"));
        let y = f32::from_le_bytes(bytes[12..16].try_into().expect("4"));
        let z = f32::from_le_bytes(bytes[16..20].try_into().expect("4"));
        if !x.is_finite() || !y.is_finite() || !z.is_finite() {
            return Err(CodecError::InvalidValue(
                "SetMoveTarget coordinates must be finite",
            ));
        }
        Ok(Self {
            entity,
            target: Vec3::new(x, y, z),
        })
    }
}

#[cfg(test)]
mod movement_tests;
