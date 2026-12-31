//! Tier 4 typed contract events published by `slice-foreground-transit`.

use chromaturm_slice_sdk::{CodecError, EntityId, SliceContractEvent, VoxelPos, fnv1a_64_str};

use crate::codec::{
    ByteReader, write_entity, write_entity_list, write_str, write_u32, write_u64, write_vec3,
    write_voxel,
};
use crate::types::{
    MAX_PASSENGERS_PER_VEHICLE, TransitLaneId, TransitMission, VehicleId, VehicleKind,
};

/// Tier 4 event emitted whenever a foreground `+Z` transit vehicle is dispatched.
#[derive(Debug, Clone, PartialEq)]
pub struct TransitVehicleDispatchedEvent {
    pub vehicle_id: VehicleId,
    pub kind: VehicleKind,
    pub lane_id: TransitLaneId,
    pub mission: TransitMission,
    pub passenger_ids: Vec<EntityId>,
    pub spawn_pos: [f32; 3],
}

impl SliceContractEvent for TransitVehicleDispatchedEvent {
    const INTERFACE_ID: &'static str = "chromaturm:transit/vehicle-dispatched@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:transit/vehicle-dispatched@0.1.0|TransitVehicleDispatchedEvent(id,kind,lane,mis,pax,pos)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(32 + self.passenger_ids.len() * 8);
        write_u64(&mut out, self.vehicle_id.as_u64());
        out.push(self.kind.as_u8());
        write_u32(&mut out, self.lane_id.as_u32());
        out.push(self.mission.as_u8());
        write_entity_list(&mut out, &self.passenger_ids, MAX_PASSENGERS_PER_VEHICLE);
        write_vec3(&mut out, self.spawn_pos);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let vehicle_id = VehicleId::new(r.read_u64()?);
        let kind = VehicleKind::from_u8(r.read_u8()?)?;
        let lane_id = TransitLaneId::new(r.read_u32()?);
        let mission = TransitMission::from_u8(r.read_u8()?)?;
        let passenger_ids = r.read_entity_list(MAX_PASSENGERS_PER_VEHICLE)?;
        let spawn_pos = r.read_vec3()?;
        r.finish()?;
        Ok(Self {
            vehicle_id,
            kind,
            lane_id,
            mission,
            passenger_ids,
            spawn_pos,
        })
    }
}

/// Tier 4 event emitted when a foreground `+Z` mission vehicle arrives at its drop/pickup point.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TransitVehicleArrivedEvent {
    pub vehicle_id: VehicleId,
    pub kind: VehicleKind,
    pub lane_id: TransitLaneId,
    pub mission: TransitMission,
    pub arrival_pos: [f32; 3],
}

impl SliceContractEvent for TransitVehicleArrivedEvent {
    const INTERFACE_ID: &'static str = "chromaturm:transit/vehicle-arrived@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:transit/vehicle-arrived@0.1.0|TransitVehicleArrivedEvent(id,kind,lane,mis,pos)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(26);
        write_u64(&mut out, self.vehicle_id.as_u64());
        out.push(self.kind.as_u8());
        write_u32(&mut out, self.lane_id.as_u32());
        out.push(self.mission.as_u8());
        write_vec3(&mut out, self.arrival_pos);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let vehicle_id = VehicleId::new(r.read_u64()?);
        let kind = VehicleKind::from_u8(r.read_u8()?)?;
        let lane_id = TransitLaneId::new(r.read_u32()?);
        let mission = TransitMission::from_u8(r.read_u8()?)?;
        let arrival_pos = r.read_vec3()?;
        r.finish()?;
        Ok(Self {
            vehicle_id,
            kind,
            lane_id,
            mission,
            arrival_pos,
        })
    }
}

/// Tier 4 event emitted when raiders or megacorp units disembark from a foreground `+Z` vehicle.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransitPassengersDisembarkedEvent {
    pub vehicle_id: VehicleId,
    pub kind: VehicleKind,
    pub mission: TransitMission,
    pub disembark_pos: VoxelPos,
    pub passenger_ids: Vec<EntityId>,
}

impl SliceContractEvent for TransitPassengersDisembarkedEvent {
    const INTERFACE_ID: &'static str = "chromaturm:transit/passengers-disembarked@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:transit/passengers-disembarked@0.1.0|TransitPassengersDisembarkedEvent(id,kind,mis,pos,pax)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(28 + self.passenger_ids.len() * 8);
        write_u64(&mut out, self.vehicle_id.as_u64());
        out.push(self.kind.as_u8());
        out.push(self.mission.as_u8());
        write_voxel(&mut out, self.disembark_pos);
        write_entity_list(&mut out, &self.passenger_ids, MAX_PASSENGERS_PER_VEHICLE);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let vehicle_id = VehicleId::new(r.read_u64()?);
        let kind = VehicleKind::from_u8(r.read_u8()?)?;
        let mission = TransitMission::from_u8(r.read_u8()?)?;
        let disembark_pos = r.read_voxel()?;
        let passenger_ids = r.read_entity_list(MAX_PASSENGERS_PER_VEHICLE)?;
        r.finish()?;
        Ok(Self {
            vehicle_id,
            kind,
            mission,
            disembark_pos,
            passenger_ids,
        })
    }
}

/// Tier 4 event emitted when hailed pawn(s) board an `InterTowerShuttle`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InterTowerTransitBoardedEvent {
    pub vehicle_id: VehicleId,
    pub requester_id: EntityId,
    pub passenger_ids: Vec<EntityId>,
    pub pickup_pos: VoxelPos,
    pub destination_tower: String,
}

impl SliceContractEvent for InterTowerTransitBoardedEvent {
    const INTERFACE_ID: &'static str = "chromaturm:transit/inter-tower-boarded@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:transit/inter-tower-boarded@0.1.0|InterTowerTransitBoardedEvent(id,req,pax,pos,dest)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out =
            Vec::with_capacity(36 + self.passenger_ids.len() * 8 + self.destination_tower.len());
        write_u64(&mut out, self.vehicle_id.as_u64());
        write_entity(&mut out, self.requester_id);
        write_entity_list(&mut out, &self.passenger_ids, MAX_PASSENGERS_PER_VEHICLE);
        write_voxel(&mut out, self.pickup_pos);
        write_str(&mut out, &self.destination_tower);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let vehicle_id = VehicleId::new(r.read_u64()?);
        let requester_id = r.read_entity()?;
        let passenger_ids = r.read_entity_list(MAX_PASSENGERS_PER_VEHICLE)?;
        let pickup_pos = r.read_voxel()?;
        let destination_tower = r.read_str()?;
        r.finish()?;
        Ok(Self {
            vehicle_id,
            requester_id,
            passenger_ids,
            pickup_pos,
            destination_tower,
        })
    }
}
