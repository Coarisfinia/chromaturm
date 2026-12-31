//! Tier 3 `TypedStore` summary snapshot published by `slice-foreground-transit`.

use chromaturm_slice_sdk::{CodecError, EntityId, SchemaTyped};

use crate::codec::{ByteReader, write_entity_list, write_f32, write_u32, write_u64, write_vec3};
use crate::types::{
    DEFAULT_BOULEVARD_MAX_X, DEFAULT_BOULEVARD_MIN_X, DEFAULT_BOULEVARD_Y, DEFAULT_BOULEVARD_Z,
    ForegroundFocusBounds, MAX_LANES_IN_SNAPSHOT, MAX_PASSENGERS_PER_VEHICLE,
    MAX_VEHICLES_IN_SNAPSHOT, TransitLaneId, TransitLaneSpec, TransitMission, VehicleId,
    VehicleKind, VehiclePhase,
};

/// Immutable snapshot of a single foreground `+Z` vehicle for Thin Shell rendering & HUD.
#[derive(Debug, Clone, PartialEq)]
pub struct ForegroundVehicleSnapshot {
    pub id: VehicleId,
    pub kind: VehicleKind,
    pub lane_id: TransitLaneId,
    pub mission: TransitMission,
    pub phase: VehiclePhase,
    pub pos: [f32; 3],
    pub vel_x: f32,
    pub passenger_ids: Vec<EntityId>,
    pub depth_fade_alpha: f32,
    pub click_through: bool,
}

impl ForegroundVehicleSnapshot {
    pub fn encode_into(&self, out: &mut Vec<u8>) {
        write_u64(out, self.id.as_u64());
        out.push(self.kind.as_u8());
        write_u32(out, self.lane_id.as_u32());
        out.push(self.mission.as_u8());
        out.push(self.phase.as_u8());
        write_vec3(out, self.pos);
        write_f32(out, self.vel_x);
        write_entity_list(out, &self.passenger_ids, MAX_PASSENGERS_PER_VEHICLE);
        write_f32(out, self.depth_fade_alpha.clamp(0.0, 1.0));
        out.push(u8::from(self.click_through));
    }

    pub fn decode_from(r: &mut ByteReader<'_>) -> Result<Self, CodecError> {
        let id = VehicleId::new(r.read_u64()?);
        let kind = VehicleKind::from_u8(r.read_u8()?)?;
        let lane_id = TransitLaneId::new(r.read_u32()?);
        let mission = TransitMission::from_u8(r.read_u8()?)?;
        let phase = VehiclePhase::from_u8(r.read_u8()?)?;
        let pos = r.read_vec3()?;
        let vel_x = r.read_finite_f32()?;
        let passenger_ids = r.read_entity_list(MAX_PASSENGERS_PER_VEHICLE)?;
        let depth_fade_alpha = r.read_finite_f32()?;
        if !(0.0..=1.0).contains(&depth_fade_alpha) {
            return Err(CodecError::InvalidValue(
                "depth_fade_alpha must be in [0.0, 1.0]",
            ));
        }
        let click_through = r.read_bool()?;
        Ok(Self {
            id,
            kind,
            lane_id,
            mission,
            phase,
            pos,
            vel_x,
            passenger_ids,
            depth_fade_alpha,
            click_through,
        })
    }
}

/// Tier 3 `TypedStore` summary snapshot published by `slice-foreground-transit`.
#[derive(Debug, Clone, PartialEq)]
pub struct TransitSummarySnapshot {
    pub lanes: Vec<TransitLaneSpec>,
    pub vehicles: Vec<ForegroundVehicleSnapshot>,
    pub focus_bounds: Option<ForegroundFocusBounds>,
    pub total_dispatched: u64,
    pub total_disembarked: u64,
    pub total_boarded: u64,
    pub boulevard_min_x: f32,
    pub boulevard_max_x: f32,
    pub boulevard_y: f32,
    pub boulevard_z: f32,
}

impl Default for TransitSummarySnapshot {
    fn default() -> Self {
        Self {
            lanes: Vec::new(),
            vehicles: Vec::new(),
            focus_bounds: None,
            total_dispatched: 0,
            total_disembarked: 0,
            total_boarded: 0,
            boulevard_min_x: DEFAULT_BOULEVARD_MIN_X,
            boulevard_max_x: DEFAULT_BOULEVARD_MAX_X,
            boulevard_y: DEFAULT_BOULEVARD_Y,
            boulevard_z: DEFAULT_BOULEVARD_Z,
        }
    }
}

impl TransitSummarySnapshot {
    pub fn lane(&self, id: TransitLaneId) -> Option<&TransitLaneSpec> {
        self.lanes.iter().find(|l| l.id == id)
    }

    pub fn vehicle(&self, id: VehicleId) -> Option<&ForegroundVehicleSnapshot> {
        self.vehicles.iter().find(|v| v.id == id)
    }

    pub fn ground_vehicle_count(&self) -> usize {
        self.vehicles
            .iter()
            .filter(|v| v.kind.is_ground_vehicle())
            .count()
    }

    pub fn sky_vehicle_count(&self) -> usize {
        self.vehicles
            .iter()
            .filter(|v| !v.kind.is_ground_vehicle())
            .count()
    }

    pub fn faded_vehicle_count(&self) -> usize {
        self.vehicles
            .iter()
            .filter(|v| v.depth_fade_alpha < 0.99)
            .count()
    }

    pub fn all_click_through(&self) -> bool {
        self.vehicles.iter().all(|v| v.click_through)
    }
}

impl SchemaTyped for TransitSummarySnapshot {
    const SCHEMA_NAME: &'static str = "chromaturm:lib_transit_contract/transit_summary:v1";

    fn encode(&self) -> Vec<u8> {
        let lane_count = self.lanes.len().min(MAX_LANES_IN_SNAPSHOT);
        let veh_count = self.vehicles.len().min(MAX_VEHICLES_IN_SNAPSHOT);
        let mut out = Vec::with_capacity(64 + lane_count * 20 + veh_count * 48);

        write_u32(&mut out, u32::try_from(lane_count).unwrap_or(0));
        for lane in self.lanes.iter().take(lane_count) {
            lane.encode_into(&mut out);
        }

        write_u32(&mut out, u32::try_from(veh_count).unwrap_or(0));
        for veh in self.vehicles.iter().take(veh_count) {
            veh.encode_into(&mut out);
        }

        match self.focus_bounds {
            Some(bounds) => {
                out.push(1);
                bounds.encode_into(&mut out);
            }
            None => out.push(0),
        }

        write_u64(&mut out, self.total_dispatched);
        write_u64(&mut out, self.total_disembarked);
        write_u64(&mut out, self.total_boarded);
        write_f32(&mut out, self.boulevard_min_x);
        write_f32(&mut out, self.boulevard_max_x);
        write_f32(&mut out, self.boulevard_y);
        write_f32(&mut out, self.boulevard_z);
        out
    }

    fn decode(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);

        let lane_count = r.read_u32()? as usize;
        if lane_count > MAX_LANES_IN_SNAPSHOT {
            return Err(CodecError::InvalidValue("lane count exceeds limit"));
        }
        let mut lanes = Vec::with_capacity(lane_count);
        for _ in 0..lane_count {
            lanes.push(TransitLaneSpec::decode_from(&mut r)?);
        }

        let veh_count = r.read_u32()? as usize;
        if veh_count > MAX_VEHICLES_IN_SNAPSHOT {
            return Err(CodecError::InvalidValue("vehicle count exceeds limit"));
        }
        let mut vehicles = Vec::with_capacity(veh_count);
        for _ in 0..veh_count {
            vehicles.push(ForegroundVehicleSnapshot::decode_from(&mut r)?);
        }

        let focus_bounds = if r.read_bool()? {
            Some(ForegroundFocusBounds::decode_from(&mut r)?)
        } else {
            None
        };

        let total_dispatched = r.read_u64()?;
        let total_disembarked = r.read_u64()?;
        let total_boarded = r.read_u64()?;
        let boulevard_min_x = r.read_finite_f32()?;
        let boulevard_max_x = r.read_finite_f32()?;
        let boulevard_y = r.read_finite_f32()?;
        let boulevard_z = r.read_finite_f32()?;

        r.finish()?;
        Ok(Self {
            lanes,
            vehicles,
            focus_bounds,
            total_dispatched,
            total_disembarked,
            total_boarded,
            boulevard_min_x,
            boulevard_max_x,
            boulevard_y,
            boulevard_z,
        })
    }
}
