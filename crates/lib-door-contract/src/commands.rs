use chromaturm_slice_sdk::{
    CodecError, EntityId, SliceContractCommand, SliceContractEvent, VoxelMaterialId, VoxelPos,
    fnv1a_64_str,
};

use crate::types::{
    DoorState, RevealZoneBounds, ensure_eof, read_bool, read_opt_door_state, read_opt_entity,
    read_opt_zone, read_str, read_u8, read_u16, read_u64, read_voxel, write_opt_door_state,
    write_opt_entity, write_opt_zone, write_str, write_voxel,
};

/// Tier 4 command registering an interactive door entity/fixture with `slice-doors`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegisterDoorCmd {
    pub door_id: EntityId,
    pub label: String,
    pub pos: VoxelPos,
    /// Vertical height of the door opening in voxels (clamped to `1..=4`).
    pub height_voxels: u8,
    pub initial_state: DoorState,
    pub occludes_fog: bool,
    pub linked_reveal_zone: Option<RevealZoneBounds>,
    /// Non-zero voxel material placed at `pos` (across `height_voxels`) when closed to block passage.
    pub closed_material: VoxelMaterialId,
}

impl SliceContractCommand for RegisterDoorCmd {
    const INTERFACE_ID: &'static str = "chromaturm:doors/register@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:doors/register@0.1.0|RegisterDoorCmd(id,label,pos,h,state,occ,zone,mat)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(64);
        out.extend_from_slice(&self.door_id.to_u64().to_le_bytes());
        write_str(&mut out, &self.label);
        write_voxel(&mut out, self.pos);
        out.push(self.height_voxels);
        out.push(self.initial_state.as_u8());
        out.push(u8::from(self.occludes_fog));
        write_opt_zone(&mut out, self.linked_reveal_zone);
        out.extend_from_slice(&self.closed_material.to_le_bytes());
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut cursor = 0usize;
        let door_id = EntityId::from_u64(read_u64(bytes, &mut cursor)?);
        let label = read_str(bytes, &mut cursor)?;
        let pos = read_voxel(bytes, &mut cursor)?;
        let height_voxels = read_u8(bytes, &mut cursor)?.clamp(1, 4);
        let initial_state = DoorState::from_u8(read_u8(bytes, &mut cursor)?)?;
        let occludes_fog = read_bool(bytes, &mut cursor)?;
        let linked_reveal_zone = read_opt_zone(bytes, &mut cursor)?;
        let closed_material = read_u16(bytes, &mut cursor)?;
        ensure_eof(bytes, cursor)?;
        Ok(Self {
            door_id,
            label,
            pos,
            height_voxels,
            initial_state,
            occludes_fog,
            linked_reveal_zone,
            closed_material,
        })
    }
}

/// Tier 4 command ordering `pawn_id` to walk to `door_id` and open/close/toggle it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OrderDoorToggleCmd {
    pub pawn_id: EntityId,
    pub door_id: EntityId,
    /// When `None`, toggles the door's current state; when `Some(s)`, transitions to `s`.
    pub desired_state: Option<DoorState>,
}

impl OrderDoorToggleCmd {
    pub const fn toggle(pawn_id: EntityId, door_id: EntityId) -> Self {
        Self {
            pawn_id,
            door_id,
            desired_state: None,
        }
    }

    pub const fn open(pawn_id: EntityId, door_id: EntityId) -> Self {
        Self {
            pawn_id,
            door_id,
            desired_state: Some(DoorState::Open),
        }
    }

    pub const fn close(pawn_id: EntityId, door_id: EntityId) -> Self {
        Self {
            pawn_id,
            door_id,
            desired_state: Some(DoorState::Closed),
        }
    }
}

impl SliceContractCommand for OrderDoorToggleCmd {
    const INTERFACE_ID: &'static str = "chromaturm:doors/order-toggle@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:doors/order-toggle@0.1.0|OrderDoorToggleCmd(pawn:u64,door:u64,desired:opt<u8>)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(18);
        out.extend_from_slice(&self.pawn_id.to_u64().to_le_bytes());
        out.extend_from_slice(&self.door_id.to_u64().to_le_bytes());
        write_opt_door_state(&mut out, self.desired_state);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut cursor = 0usize;
        let pawn_id = EntityId::from_u64(read_u64(bytes, &mut cursor)?);
        let door_id = EntityId::from_u64(read_u64(bytes, &mut cursor)?);
        let desired_state = read_opt_door_state(bytes, &mut cursor)?;
        ensure_eof(bytes, cursor)?;
        Ok(Self {
            pawn_id,
            door_id,
            desired_state,
        })
    }
}

/// Tier 4 event emitted by `slice-doors` whenever a door transitions between `Closed` and `Open`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DoorStateChangedEvent {
    pub door_id: EntityId,
    pub pawn_id: Option<EntityId>,
    pub pos: VoxelPos,
    pub previous_state: DoorState,
    pub new_state: DoorState,
    pub revealed_fog_zone: bool,
}

impl SliceContractEvent for DoorStateChangedEvent {
    const INTERFACE_ID: &'static str = "chromaturm:doors/state-changed@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:doors/state-changed@0.1.0|DoorStateChangedEvent(door,pawn,pos,prev,new,fog)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(32);
        out.extend_from_slice(&self.door_id.to_u64().to_le_bytes());
        write_opt_entity(&mut out, self.pawn_id);
        write_voxel(&mut out, self.pos);
        out.push(self.previous_state.as_u8());
        out.push(self.new_state.as_u8());
        out.push(u8::from(self.revealed_fog_zone));
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut cursor = 0usize;
        let door_id = EntityId::from_u64(read_u64(bytes, &mut cursor)?);
        let pawn_id = read_opt_entity(bytes, &mut cursor)?;
        let pos = read_voxel(bytes, &mut cursor)?;
        let previous_state = DoorState::from_u8(read_u8(bytes, &mut cursor)?)?;
        let new_state = DoorState::from_u8(read_u8(bytes, &mut cursor)?)?;
        let revealed_fog_zone = read_bool(bytes, &mut cursor)?;
        ensure_eof(bytes, cursor)?;
        Ok(Self {
            door_id,
            pawn_id,
            pos,
            previous_state,
            new_state,
            revealed_fog_zone,
        })
    }
}
