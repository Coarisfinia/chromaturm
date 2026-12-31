//! Tier 4 typed contract commands handled by `slice-foreground-transit`.

use chromaturm_slice_sdk::{CodecError, EntityId, SliceContractCommand, VoxelPos, fnv1a_64_str};

use crate::codec::{
    ByteReader, write_entity, write_entity_list, write_opt_f32, write_opt_u32, write_opt_u64,
    write_str, write_voxel,
};
use crate::types::{
    ForegroundFocusBounds, MAX_PASSENGERS_PER_VEHICLE, TransitLaneId, TransitLaneSpec,
    TransitMission, VehicleId, VehicleKind,
};

/// Tier 4 command registering or updating a foreground `+Z` transit lane.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RegisterTransitLaneCmd {
    pub lane: TransitLaneSpec,
}

impl SliceContractCommand for RegisterTransitLaneCmd {
    const INTERFACE_ID: &'static str = "chromaturm:transit/register-lane@0.1.0";
    const SCHEMA_HASH: u64 =
        fnv1a_64_str("chromaturm:transit/register-lane@0.1.0|RegisterTransitLaneCmd(lane)");

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(20);
        self.lane.encode_into(&mut out);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let lane = TransitLaneSpec::decode_from(&mut r)?;
        r.finish()?;
        Ok(Self { lane })
    }
}

/// Tier 4 command explicitly dispatching a foreground `+Z` vehicle along a lane.
#[derive(Debug, Clone, PartialEq)]
pub struct DispatchTransitVehicleCmd {
    pub vehicle_id: Option<VehicleId>,
    pub kind: VehicleKind,
    pub lane_id: Option<TransitLaneId>,
    pub mission: TransitMission,
    pub target_drop_x: Option<f32>,
    pub passenger_ids: Vec<EntityId>,
}

impl SliceContractCommand for DispatchTransitVehicleCmd {
    const INTERFACE_ID: &'static str = "chromaturm:transit/dispatch-vehicle@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:transit/dispatch-vehicle@0.1.0|DispatchTransitVehicleCmd(id,kind,lane,mis,drop,pax)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(32 + self.passenger_ids.len() * 8);
        write_opt_u64(&mut out, self.vehicle_id.map(VehicleId::as_u64));
        out.push(self.kind.as_u8());
        write_opt_u32(&mut out, self.lane_id.map(TransitLaneId::as_u32));
        out.push(self.mission.as_u8());
        write_opt_f32(&mut out, self.target_drop_x);
        write_entity_list(&mut out, &self.passenger_ids, MAX_PASSENGERS_PER_VEHICLE);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let vehicle_id = r.read_opt_u64()?.map(VehicleId::new);
        let kind = VehicleKind::from_u8(r.read_u8()?)?;
        let lane_id = r.read_opt_u32()?.map(TransitLaneId::new);
        let mission = TransitMission::from_u8(r.read_u8()?)?;
        let target_drop_x = r.read_opt_f32()?;
        let passenger_ids = r.read_entity_list(MAX_PASSENGERS_PER_VEHICLE)?;
        r.finish()?;
        Ok(Self {
            vehicle_id,
            kind,
            lane_id,
            mission,
            target_drop_x,
            passenger_ids,
        })
    }
}

/// Tier 4 command hailing an `InterTowerShuttle` to pick up pawn(s) at the curb or sky-dock.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HailInterTowerTransitCmd {
    pub requester_id: EntityId,
    pub passenger_ids: Vec<EntityId>,
    pub pickup_pos: VoxelPos,
    pub prefer_sky_dock: bool,
    pub destination_tower: String,
}

impl SliceContractCommand for HailInterTowerTransitCmd {
    const INTERFACE_ID: &'static str = "chromaturm:transit/hail-inter-tower@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:transit/hail-inter-tower@0.1.0|HailInterTowerTransitCmd(req,pax,pos,sky,dest)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out =
            Vec::with_capacity(32 + self.passenger_ids.len() * 8 + self.destination_tower.len());
        write_entity(&mut out, self.requester_id);
        write_entity_list(&mut out, &self.passenger_ids, MAX_PASSENGERS_PER_VEHICLE);
        write_voxel(&mut out, self.pickup_pos);
        out.push(u8::from(self.prefer_sky_dock));
        write_str(&mut out, &self.destination_tower);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let requester_id = r.read_entity()?;
        let passenger_ids = r.read_entity_list(MAX_PASSENGERS_PER_VEHICLE)?;
        let pickup_pos = r.read_voxel()?;
        let prefer_sky_dock = r.read_bool()?;
        let destination_tower = r.read_str()?;
        r.finish()?;
        Ok(Self {
            requester_id,
            passenger_ids,
            pickup_pos,
            prefer_sky_dock,
            destination_tower,
        })
    }
}

/// Tier 4 command updating the focused room/pawn XY bounds used for foreground depth-fade.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SetForegroundFocusBoundsCmd {
    pub bounds: Option<ForegroundFocusBounds>,
}

impl SliceContractCommand for SetForegroundFocusBoundsCmd {
    const INTERFACE_ID: &'static str = "chromaturm:transit/set-focus-bounds@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:transit/set-focus-bounds@0.1.0|SetForegroundFocusBoundsCmd(bounds)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(17);
        match self.bounds {
            Some(b) => {
                out.push(1);
                b.encode_into(&mut out);
            }
            None => out.push(0),
        }
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let bounds = if r.read_bool()? {
            Some(ForegroundFocusBounds::decode_from(&mut r)?)
        } else {
            None
        };
        r.finish()?;
        Ok(Self { bounds })
    }
}
