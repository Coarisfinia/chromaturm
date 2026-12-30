use chromaturm_slice_sdk::{
    CodecError, EntityId, SliceContractCommand, SliceContractEvent, Vec3, fnv1a_64_str,
};

use crate::types::{CargoClass, TransportRejectReason, TransportShaftKind};

/// Tier 4 command registering or updating a vertical transport shaft in `slice-transport`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RegisterTransportShaftCmd {
    pub shaft_id: u32,
    pub kind: TransportShaftKind,
    pub x: i32,
    pub z: i32,
    pub min_y: i32,
    pub max_y: i32,
    pub powered: bool,
}

impl SliceContractCommand for RegisterTransportShaftCmd {
    const INTERFACE_ID: &'static str = "chromaturm:transport/register-shaft@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:transport/register-shaft@0.1.0|RegisterTransportShaftCmd(id:u32,kind:u8,x:i32,z:i32,min_y:i32,max_y:i32,powered:u8)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(22);
        out.extend_from_slice(&self.shaft_id.to_le_bytes());
        out.push(self.kind.as_u8());
        out.extend_from_slice(&self.x.to_le_bytes());
        out.extend_from_slice(&self.z.to_le_bytes());
        out.extend_from_slice(&self.min_y.to_le_bytes());
        out.extend_from_slice(&self.max_y.to_le_bytes());
        out.push(u8::from(self.powered));
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        if bytes.len() < 22 {
            return Err(CodecError::UnexpectedEof);
        }
        if bytes.len() > 22 {
            return Err(CodecError::TrailingBytes);
        }
        let shaft_id = u32::from_le_bytes(bytes[0..4].try_into().expect("4"));
        let kind = TransportShaftKind::from_u8(bytes[4])?;
        let x = i32::from_le_bytes(bytes[5..9].try_into().expect("4"));
        let z = i32::from_le_bytes(bytes[9..13].try_into().expect("4"));
        let min_y = i32::from_le_bytes(bytes[13..17].try_into().expect("4"));
        let max_y = i32::from_le_bytes(bytes[17..21].try_into().expect("4"));
        let powered = match bytes[21] {
            0 => false,
            1 => true,
            _ => return Err(CodecError::InvalidValue("invalid powered bool")),
        };
        Ok(Self {
            shaft_id,
            kind,
            x,
            z,
            min_y,
            max_y,
            powered,
        })
    }
}

/// Tier 4 command toggling power state on an existing transport shaft.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SetShaftPowerCmd {
    pub shaft_id: u32,
    pub powered: bool,
}

impl SliceContractCommand for SetShaftPowerCmd {
    const INTERFACE_ID: &'static str = "chromaturm:transport/set-shaft-power@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:transport/set-shaft-power@0.1.0|SetShaftPowerCmd(id:u32,powered:u8)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(5);
        out.extend_from_slice(&self.shaft_id.to_le_bytes());
        out.push(u8::from(self.powered));
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        if bytes.len() < 5 {
            return Err(CodecError::UnexpectedEof);
        }
        if bytes.len() > 5 {
            return Err(CodecError::TrailingBytes);
        }
        let shaft_id = u32::from_le_bytes(bytes[0..4].try_into().expect("4"));
        let powered = match bytes[4] {
            0 => false,
            1 => true,
            _ => return Err(CodecError::InvalidValue("invalid powered bool")),
        };
        Ok(Self { shaft_id, powered })
    }
}

/// Tier 4 command removing a transport shaft from `slice-transport`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RemoveTransportShaftCmd {
    pub shaft_id: u32,
}

impl SliceContractCommand for RemoveTransportShaftCmd {
    const INTERFACE_ID: &'static str = "chromaturm:transport/remove-shaft@0.1.0";
    const SCHEMA_HASH: u64 =
        fnv1a_64_str("chromaturm:transport/remove-shaft@0.1.0|RemoveTransportShaftCmd(id:u32)");

    fn encode_contract(&self) -> Vec<u8> {
        self.shaft_id.to_le_bytes().to_vec()
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        if bytes.len() < 4 {
            return Err(CodecError::UnexpectedEof);
        }
        if bytes.len() > 4 {
            return Err(CodecError::TrailingBytes);
        }
        Ok(Self {
            shaft_id: u32::from_le_bytes(bytes[0..4].try_into().expect("4")),
        })
    }
}

/// Tier 4 command setting a pawn's carried [`CargoClass`] in `slice-movement`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SetPawnCargoCmd {
    pub entity: EntityId,
    pub cargo: CargoClass,
}

impl SliceContractCommand for SetPawnCargoCmd {
    const INTERFACE_ID: &'static str = "chromaturm:transport/set-pawn-cargo@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:transport/set-pawn-cargo@0.1.0|SetPawnCargoCmd(entity:u64,cargo:u8)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(9);
        out.extend_from_slice(&self.entity.to_u64().to_le_bytes());
        out.push(self.cargo.as_u8());
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        if bytes.len() < 9 {
            return Err(CodecError::UnexpectedEof);
        }
        if bytes.len() > 9 {
            return Err(CodecError::TrailingBytes);
        }
        let entity = EntityId::from_u64(u64::from_le_bytes(bytes[0..8].try_into().expect("8")));
        let cargo = CargoClass::from_u8(bytes[8])?;
        Ok(Self { entity, cargo })
    }
}

/// Tier 4 event emitted when a pawn's vertical transit is rejected (e.g. Pneumatic Tube heavy cargo jam).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TransportRejectedEvent {
    pub entity: EntityId,
    pub shaft_id: u32,
    pub kind: TransportShaftKind,
    pub reason: TransportRejectReason,
}

impl SliceContractEvent for TransportRejectedEvent {
    const INTERFACE_ID: &'static str = "chromaturm:transport/rejected@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:transport/rejected@0.1.0|TransportRejectedEvent(entity:u64,shaft_id:u32,kind:u8,reason:u8)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(14);
        out.extend_from_slice(&self.entity.to_u64().to_le_bytes());
        out.extend_from_slice(&self.shaft_id.to_le_bytes());
        out.push(self.kind.as_u8());
        out.push(self.reason.as_u8());
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        if bytes.len() < 14 {
            return Err(CodecError::UnexpectedEof);
        }
        if bytes.len() > 14 {
            return Err(CodecError::TrailingBytes);
        }
        let entity = EntityId::from_u64(u64::from_le_bytes(bytes[0..8].try_into().expect("8")));
        let shaft_id = u32::from_le_bytes(bytes[8..12].try_into().expect("4"));
        let kind = TransportShaftKind::from_u8(bytes[12])?;
        let reason = TransportRejectReason::from_u8(bytes[13])?;
        Ok(Self {
            entity,
            shaft_id,
            kind,
            reason,
        })
    }
}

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
