//! Authoritative deterministic state and versioned binary save/load codec
//! for `slice-foreground-transit`.

use std::collections::BTreeMap;

use chromaturm_slice_sdk::{CodecError, EntityId, SliceError, Snapshot, VoxelPos};
use lib_transit_contract::codec::{
    ByteReader, write_entity, write_entity_list, write_f32, write_opt_f32, write_str, write_u32,
    write_u64, write_vec3, write_voxel,
};
use lib_transit_contract::{
    DEFAULT_BOULEVARD_MAX_X, DEFAULT_BOULEVARD_MIN_X, DEFAULT_BOULEVARD_Y, DEFAULT_BOULEVARD_Z,
    DEFAULT_DEPTH_FADE_ALPHA, ForegroundFocusBounds, ForegroundVehicleSnapshot,
    MAX_LANES_IN_SNAPSHOT, MAX_PASSENGERS_PER_VEHICLE, MAX_VEHICLES_IN_SNAPSHOT, TransitLaneId,
    TransitLaneKind, TransitLaneSpec, TransitMission, TransitSummarySnapshot, VehicleId,
    VehicleKind, VehiclePhase,
};

const SNAPSHOT_MAGIC: &[u8; 4] = b"TRN1";
const SNAPSHOT_VERSION: u8 = 1;

/// Half-extents of a foreground vehicle's XY footprint for depth-fade overlap checks.
pub const VEHICLE_FADE_HALF_WIDTH: f32 = 1.6;
pub const VEHICLE_FADE_HALF_HEIGHT: f32 = 0.85;

/// Authoritative record of an active foreground `+Z` vehicle.
#[derive(Debug, Clone, PartialEq)]
pub struct VehicleRecord {
    pub id: VehicleId,
    pub kind: VehicleKind,
    pub lane_id: TransitLaneId,
    pub mission: TransitMission,
    pub phase: VehiclePhase,
    pub pos: [f32; 3],
    pub vel_x: f32,
    pub target_drop_x: Option<f32>,
    pub disembark_pos: VoxelPos,
    pub dwell_ticks_remaining: u8,
    pub passenger_ids: Vec<EntityId>,
    pub hail_requester: Option<EntityId>,
    pub destination_tower: String,
    pub depth_fade_alpha: f32,
}

impl VehicleRecord {
    pub fn to_snapshot(&self) -> ForegroundVehicleSnapshot {
        ForegroundVehicleSnapshot {
            id: self.id,
            kind: self.kind,
            lane_id: self.lane_id,
            mission: self.mission,
            phase: self.phase,
            pos: self.pos,
            vel_x: self.vel_x,
            passenger_ids: self.passenger_ids.clone(),
            depth_fade_alpha: self.depth_fade_alpha,
            click_through: true,
        }
    }

    pub fn recompute_depth_fade(&mut self, focus_bounds: Option<ForegroundFocusBounds>) {
        self.depth_fade_alpha = match focus_bounds {
            Some(bounds)
                if bounds.overlaps_xy(
                    self.pos[0],
                    self.pos[1],
                    VEHICLE_FADE_HALF_WIDTH,
                    VEHICLE_FADE_HALF_HEIGHT,
                ) =>
            {
                DEFAULT_DEPTH_FADE_ALPHA
            }
            _ => 1.0,
        };
    }

    fn encode_into(&self, out: &mut Vec<u8>) {
        write_u64(out, self.id.as_u64());
        out.push(self.kind.as_u8());
        write_u32(out, self.lane_id.as_u32());
        out.push(self.mission.as_u8());
        out.push(self.phase.as_u8());
        write_vec3(out, self.pos);
        write_f32(out, self.vel_x);
        write_opt_f32(out, self.target_drop_x);
        write_voxel(out, self.disembark_pos);
        out.push(self.dwell_ticks_remaining);
        write_entity_list(out, &self.passenger_ids, MAX_PASSENGERS_PER_VEHICLE);
        match self.hail_requester {
            Some(req) => {
                out.push(1);
                write_entity(out, req);
            }
            None => out.push(0),
        }
        write_str(out, &self.destination_tower);
        write_f32(out, self.depth_fade_alpha.clamp(0.0, 1.0));
    }

    fn decode_from(r: &mut ByteReader<'_>) -> Result<Self, CodecError> {
        let id = VehicleId::new(r.read_u64()?);
        let kind = VehicleKind::from_u8(r.read_u8()?)?;
        let lane_id = TransitLaneId::new(r.read_u32()?);
        let mission = TransitMission::from_u8(r.read_u8()?)?;
        let phase = VehiclePhase::from_u8(r.read_u8()?)?;
        let pos = r.read_vec3()?;
        let vel_x = r.read_finite_f32()?;
        let target_drop_x = r.read_opt_f32()?;
        let disembark_pos = r.read_voxel()?;
        let dwell_ticks_remaining = r.read_u8()?;
        let passenger_ids = r.read_entity_list(MAX_PASSENGERS_PER_VEHICLE)?;
        let hail_requester = if r.read_bool()? {
            Some(r.read_entity()?)
        } else {
            None
        };
        let destination_tower = r.read_str()?;
        let depth_fade_alpha = r.read_finite_f32()?;
        if !(0.0..=1.0).contains(&depth_fade_alpha) {
            return Err(CodecError::InvalidValue(
                "depth_fade_alpha must be in [0.0, 1.0]",
            ));
        }
        Ok(Self {
            id,
            kind,
            lane_id,
            mission,
            phase,
            pos,
            vel_x,
            target_drop_x,
            disembark_pos,
            dwell_ticks_remaining,
            passenger_ids,
            hail_requester,
            destination_tower,
            depth_fade_alpha,
        })
    }
}

/// Authoritative deterministic state for `slice-foreground-transit`.
#[derive(Debug, Clone)]
pub struct TransitState {
    pub lanes: BTreeMap<TransitLaneId, TransitLaneSpec>,
    pub vehicles: BTreeMap<VehicleId, VehicleRecord>,
    pub focus_bounds: Option<ForegroundFocusBounds>,
    pub next_vehicle_id: u64,
    pub total_dispatched: u64,
    pub total_disembarked: u64,
    pub total_boarded: u64,
    pub seeded_defaults: bool,
    pub last_published_summary: Option<TransitSummarySnapshot>,
}

impl Default for TransitState {
    fn default() -> Self {
        Self::new()
    }
}

impl TransitState {
    pub fn new() -> Self {
        Self {
            lanes: BTreeMap::new(),
            vehicles: BTreeMap::new(),
            focus_bounds: None,
            next_vehicle_id: 1,
            total_dispatched: 0,
            total_disembarked: 0,
            total_boarded: 0,
            seeded_defaults: false,
            last_published_summary: None,
        }
    }

    pub fn alloc_vehicle_id(&mut self, requested: Option<VehicleId>) -> VehicleId {
        match requested {
            Some(id) => {
                if id.as_u64() >= self.next_vehicle_id {
                    self.next_vehicle_id = id.as_u64().saturating_add(1);
                }
                id
            }
            None => {
                let id = VehicleId::new(self.next_vehicle_id);
                self.next_vehicle_id = self.next_vehicle_id.saturating_add(1);
                id
            }
        }
    }

    /// Seeds the canonical `+Z` depth-sandwich lanes and initial ambient traffic once.
    pub fn ensure_default_lanes_and_ambient(&mut self) {
        if self.seeded_defaults {
            return;
        }
        self.seeded_defaults = true;

        let default_lanes = [
            // Ground-level +Z cyberpunk boulevard (eastbound & westbound lanes).
            TransitLaneSpec {
                id: TransitLaneId::new(1),
                kind: TransitLaneKind::GroundBoulevard,
                altitude_y: DEFAULT_BOULEVARD_Y,
                z_depth: DEFAULT_BOULEVARD_Z - 0.55,
                speed_x: 0.55,
                direction: 1,
            },
            TransitLaneSpec {
                id: TransitLaneId::new(2),
                kind: TransitLaneKind::GroundBoulevard,
                altitude_y: DEFAULT_BOULEVARD_Y,
                z_depth: DEFAULT_BOULEVARD_Z + 0.55,
                speed_x: 0.60,
                direction: -1,
            },
            // Multi-altitude +Z flying-car sky-lanes with parallax speed & Z separation.
            TransitLaneSpec {
                id: TransitLaneId::new(3),
                kind: TransitLaneKind::LowSkyLane,
                altitude_y: 9.8,
                z_depth: 8.6,
                speed_x: 0.85,
                direction: 1,
            },
            TransitLaneSpec {
                id: TransitLaneId::new(4),
                kind: TransitLaneKind::MidSkyLane,
                altitude_y: 14.2,
                z_depth: 9.8,
                speed_x: 1.15,
                direction: -1,
            },
            TransitLaneSpec {
                id: TransitLaneId::new(5),
                kind: TransitLaneKind::HighSkyLane,
                altitude_y: 18.0,
                z_depth: 11.2,
                speed_x: 1.45,
                direction: 1,
            },
        ];

        for lane in default_lanes {
            self.lanes.entry(lane.id).or_insert(lane);
        }

        // Seed deterministic ambient boulevard & sky-lane vehicles so the foreground is alive immediately.
        let ambient_seeds = [
            (VehicleKind::DeliveryVan, TransitLaneId::new(1), 2.5),
            (VehicleKind::DeliveryVan, TransitLaneId::new(2), 26.0),
            (VehicleKind::AmbientSpinner, TransitLaneId::new(3), 5.0),
            (VehicleKind::AmbientSpinner, TransitLaneId::new(3), 24.5),
            (VehicleKind::AmbientSpinner, TransitLaneId::new(4), 17.5),
            (VehicleKind::AmbientSpinner, TransitLaneId::new(5), 9.0),
            (VehicleKind::AmbientSpinner, TransitLaneId::new(5), 29.0),
        ];

        for (kind, lane_id, start_x) in ambient_seeds {
            if let Some(&lane) = self.lanes.get(&lane_id) {
                let id = self.alloc_vehicle_id(None);
                let vel_x = lane.speed_x * f32::from(lane.direction);
                let mut record = VehicleRecord {
                    id,
                    kind,
                    lane_id,
                    mission: TransitMission::AmbientTraffic,
                    phase: VehiclePhase::Cruising,
                    pos: [start_x, lane.altitude_y, lane.z_depth],
                    vel_x,
                    target_drop_x: None,
                    disembark_pos: VoxelPos::new(start_x.round() as i32, lane.altitude_y as i32, 2),
                    dwell_ticks_remaining: 0,
                    passenger_ids: Vec::new(),
                    hail_requester: None,
                    destination_tower: String::new(),
                    depth_fade_alpha: 1.0,
                };
                record.recompute_depth_fade(self.focus_bounds);
                self.vehicles.insert(id, record);
            }
        }
    }

    pub fn summary_snapshot(&self) -> TransitSummarySnapshot {
        let lanes: Vec<TransitLaneSpec> = self
            .lanes
            .values()
            .take(MAX_LANES_IN_SNAPSHOT)
            .copied()
            .collect();
        let vehicles: Vec<ForegroundVehicleSnapshot> = self
            .vehicles
            .values()
            .take(MAX_VEHICLES_IN_SNAPSHOT)
            .map(VehicleRecord::to_snapshot)
            .collect();

        TransitSummarySnapshot {
            lanes,
            vehicles,
            focus_bounds: self.focus_bounds,
            total_dispatched: self.total_dispatched,
            total_disembarked: self.total_disembarked,
            total_boarded: self.total_boarded,
            boulevard_min_x: DEFAULT_BOULEVARD_MIN_X,
            boulevard_max_x: DEFAULT_BOULEVARD_MAX_X,
            boulevard_y: DEFAULT_BOULEVARD_Y,
            boulevard_z: DEFAULT_BOULEVARD_Z,
        }
    }

    pub fn save_state(&self) -> Result<Snapshot, SliceError> {
        let mut out = Vec::with_capacity(128 + self.lanes.len() * 20 + self.vehicles.len() * 64);
        out.extend_from_slice(SNAPSHOT_MAGIC);
        out.push(SNAPSHOT_VERSION);
        out.push(u8::from(self.seeded_defaults));
        write_u64(&mut out, self.next_vehicle_id);
        write_u64(&mut out, self.total_dispatched);
        write_u64(&mut out, self.total_disembarked);
        write_u64(&mut out, self.total_boarded);

        match self.focus_bounds {
            Some(bounds) => {
                out.push(1);
                bounds.encode_into(&mut out);
            }
            None => out.push(0),
        }

        let lane_count = self.lanes.len().min(MAX_LANES_IN_SNAPSHOT);
        write_u32(&mut out, u32::try_from(lane_count).unwrap_or(0));
        for lane in self.lanes.values().take(lane_count) {
            lane.encode_into(&mut out);
        }

        let veh_count = self.vehicles.len().min(MAX_VEHICLES_IN_SNAPSHOT);
        write_u32(&mut out, u32::try_from(veh_count).unwrap_or(0));
        for veh in self.vehicles.values().take(veh_count) {
            veh.encode_into(&mut out);
        }

        Ok(Snapshot {
            schema_version: u32::from(SNAPSHOT_VERSION),
            payload: out,
        })
    }

    pub fn load_state(&mut self, snapshot: Snapshot) -> Result<(), SliceError> {
        let map_err = |e: CodecError| {
            SliceError::new(format!("corrupt slice-foreground-transit snapshot: {e}"))
        };
        let mut r = ByteReader::new(&snapshot.payload);
        let magic = r.read_slice(4).map_err(map_err)?;
        if magic != SNAPSHOT_MAGIC {
            return Err(SliceError::new(
                "invalid slice-foreground-transit snapshot magic",
            ));
        }
        let version = r.read_u8().map_err(map_err)?;
        if version != SNAPSHOT_VERSION {
            return Err(SliceError::new(format!(
                "unsupported slice-foreground-transit snapshot version {version}"
            )));
        }

        let seeded_defaults = r.read_bool().map_err(map_err)?;
        let next_vehicle_id = r.read_u64().map_err(map_err)?;
        let total_dispatched = r.read_u64().map_err(map_err)?;
        let total_disembarked = r.read_u64().map_err(map_err)?;
        let total_boarded = r.read_u64().map_err(map_err)?;
        let focus_bounds = if r.read_bool().map_err(map_err)? {
            Some(ForegroundFocusBounds::decode_from(&mut r).map_err(map_err)?)
        } else {
            None
        };

        let lane_count = r.read_u32().map_err(map_err)? as usize;
        if lane_count > MAX_LANES_IN_SNAPSHOT {
            return Err(SliceError::new("lane count exceeds limit"));
        }
        let mut lanes = BTreeMap::new();
        for _ in 0..lane_count {
            let lane = TransitLaneSpec::decode_from(&mut r).map_err(map_err)?;
            lanes.insert(lane.id, lane);
        }

        let veh_count = r.read_u32().map_err(map_err)? as usize;
        if veh_count > MAX_VEHICLES_IN_SNAPSHOT {
            return Err(SliceError::new("vehicle count exceeds limit"));
        }
        let mut vehicles = BTreeMap::new();
        for _ in 0..veh_count {
            let veh = VehicleRecord::decode_from(&mut r).map_err(map_err)?;
            vehicles.insert(veh.id, veh);
        }

        r.finish().map_err(map_err)?;

        self.seeded_defaults = seeded_defaults;
        self.next_vehicle_id = next_vehicle_id;
        self.total_dispatched = total_dispatched;
        self.total_disembarked = total_disembarked;
        self.total_boarded = total_boarded;
        self.focus_bounds = focus_bounds;
        self.lanes = lanes;
        self.vehicles = vehicles;
        self.last_published_summary = None;
        Ok(())
    }
}
