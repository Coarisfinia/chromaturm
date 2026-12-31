//! Simulation logic and [`Slice`] implementation for `slice-foreground-transit`.

mod advance;

use chromaturm_slice_sdk::{
    ContractTopic, CoreEvent, CorePrimitive, ElementRegistration, EntityId, EventTopic,
    FallbackChain, RawTypedStore, Slice, SliceError, Snapshot, TickOutput, TypedStore, VoxelPos,
    WorldQuery, decode_contract_commands, decode_contract_events,
};
use lib_factions_contract::RaidDispatchedEvent;
use lib_transit_contract::{
    DEFAULT_BOULEVARD_MAX_X, DEFAULT_BOULEVARD_MIN_X, DispatchTransitVehicleCmd,
    HailInterTowerTransitCmd, InterTowerTransitBoardedEvent, MAX_VEHICLES_IN_SNAPSHOT,
    RegisterTransitLaneCmd, SetForegroundFocusBoundsCmd, TAG_FOREGROUND_TRANSIT,
    TRANSIT_SUMMARY_KEY, TransitLaneId, TransitLaneKind, TransitLaneSpec, TransitMission,
    TransitPassengersDisembarkedEvent, TransitVehicleArrivedEvent, TransitVehicleDispatchedEvent,
    VehicleId, VehicleKind, VehiclePhase,
};
use lib_vending_contract::{MegacorpRetaliationEvent, RetaliationKind};

use crate::state::{TransitState, VehicleRecord};
use crate::ui::project_transit_panel;
use crate::{
    ELEMENT_AMBIENT_SPINNER, ELEMENT_DELIVERY_VAN, ELEMENT_GANG_TRUCK, ELEMENT_INTER_TOWER_SHUTTLE,
    ELEMENT_MEGACORP_DRONE, ELEMENT_RAIDER_HOVER_VAN, ELEMENT_RESTOCK_COURIER, SLICE_ID,
};

struct SpawnVehicleSpec {
    requested_id: Option<VehicleId>,
    kind: VehicleKind,
    lane: TransitLaneSpec,
    mission: TransitMission,
    target_drop_x: Option<f32>,
    disembark_pos: VoxelPos,
    passenger_ids: Vec<EntityId>,
    hail_requester: Option<EntityId>,
    destination_tower: String,
}

/// Uniform vertical slice owning the foreground `+Z` cyberpunk boulevard & flying-car sky-lanes.
#[derive(Debug, Default)]
pub struct ForegroundTransitSlice {
    state: TransitState,
}

impl ForegroundTransitSlice {
    pub fn new() -> Self {
        Self {
            state: TransitState::new(),
        }
    }

    pub fn state(&self) -> &TransitState {
        &self.state
    }

    fn resolve_lane(
        &self,
        requested: Option<TransitLaneId>,
        kind: VehicleKind,
    ) -> Option<TransitLaneSpec> {
        if let Some(id) = requested
            && let Some(&lane) = self.state.lanes.get(&id)
        {
            return Some(lane);
        }
        let preferred_kind = match kind {
            VehicleKind::DeliveryVan | VehicleKind::GangTruck => TransitLaneKind::GroundBoulevard,
            VehicleKind::RaiderHoverVan | VehicleKind::InterTowerShuttle => {
                TransitLaneKind::LowSkyLane
            }
            VehicleKind::MegacorpDrone | VehicleKind::RestockCourier => TransitLaneKind::MidSkyLane,
            VehicleKind::AmbientSpinner => TransitLaneKind::HighSkyLane,
        };
        self.state
            .lanes
            .values()
            .find(|l| l.kind == preferred_kind)
            .or_else(|| self.state.lanes.values().next())
            .copied()
    }

    fn spawn_vehicle(&mut self, spec: SpawnVehicleSpec, out: &mut TickOutput) -> Option<VehicleId> {
        if self.state.vehicles.len() >= MAX_VEHICLES_IN_SNAPSHOT {
            if spec.mission == TransitMission::AmbientTraffic {
                return None;
            }
            let ambient_to_evict = self
                .state
                .vehicles
                .iter()
                .find(|(_, v)| v.mission == TransitMission::AmbientTraffic)
                .map(|(&id, _)| id);
            let evict_id = ambient_to_evict?;
            self.state.vehicles.remove(&evict_id);
        }
        let id = self.state.alloc_vehicle_id(spec.requested_id);
        let spawn_x = if spec.lane.direction >= 0 {
            DEFAULT_BOULEVARD_MIN_X
        } else {
            DEFAULT_BOULEVARD_MAX_X
        };
        let vel_x = spec.lane.speed_x * f32::from(spec.lane.direction);
        let phase =
            if spec.mission == TransitMission::AmbientTraffic || spec.target_drop_x.is_none() {
                VehiclePhase::Cruising
            } else {
                VehiclePhase::ApproachingDrop
            };
        let spawn_pos = [spawn_x, spec.lane.altitude_y, spec.lane.z_depth];

        let mut record = VehicleRecord {
            id,
            kind: spec.kind,
            lane_id: spec.lane.id,
            mission: spec.mission,
            phase,
            pos: spawn_pos,
            vel_x,
            target_drop_x: spec.target_drop_x,
            disembark_pos: spec.disembark_pos,
            dwell_ticks_remaining: 0,
            passenger_ids: spec.passenger_ids.clone(),
            hail_requester: spec.hail_requester,
            destination_tower: spec.destination_tower,
            depth_fade_alpha: 1.0,
        };
        record.recompute_depth_fade(self.state.focus_bounds);
        self.state.vehicles.insert(id, record);
        self.state.total_dispatched = self.state.total_dispatched.saturating_add(1);

        out.push_contract_event(&TransitVehicleDispatchedEvent {
            vehicle_id: id,
            kind: spec.kind,
            lane_id: spec.lane.id,
            mission: spec.mission,
            passenger_ids: spec.passenger_ids,
            spawn_pos,
        });
        Some(id)
    }

    fn handle_register_lane(&mut self, cmd: RegisterTransitLaneCmd) {
        let mut lane = cmd.lane;
        if !lane.altitude_y.is_finite() || !lane.z_depth.is_finite() || !lane.speed_x.is_finite() {
            return;
        }
        lane.direction = if lane.direction >= 0 { 1 } else { -1 };
        lane.speed_x = lane.speed_x.max(0.05);
        self.state.lanes.insert(lane.id, lane);
    }

    fn handle_dispatch_vehicle(&mut self, cmd: DispatchTransitVehicleCmd, out: &mut TickOutput) {
        let Some(lane) = self.resolve_lane(cmd.lane_id, cmd.kind) else {
            return;
        };
        let drop_x = cmd
            .target_drop_x
            .filter(|x| x.is_finite())
            .map(|x| x.clamp(DEFAULT_BOULEVARD_MIN_X + 1.0, DEFAULT_BOULEVARD_MAX_X - 1.0));
        let disembark_pos = VoxelPos::new(
            drop_x.unwrap_or(21.0).round() as i32,
            lane.altitude_y.round() as i32,
            2,
        );
        self.spawn_vehicle(
            SpawnVehicleSpec {
                requested_id: cmd.vehicle_id,
                kind: cmd.kind,
                lane,
                mission: cmd.mission,
                target_drop_x: drop_x,
                disembark_pos,
                passenger_ids: cmd.passenger_ids,
                hail_requester: None,
                destination_tower: String::new(),
            },
            out,
        );
    }

    fn handle_hail_inter_tower(&mut self, cmd: HailInterTowerTransitCmd, out: &mut TickOutput) {
        let target_lane_kind = if cmd.prefer_sky_dock || cmd.pickup_pos.y > 7 {
            TransitLaneKind::LowSkyLane
        } else {
            TransitLaneKind::GroundBoulevard
        };
        let Some(lane) = self
            .state
            .lanes
            .values()
            .find(|l| l.kind == target_lane_kind)
            .or_else(|| self.state.lanes.values().next())
            .copied()
        else {
            return;
        };

        let mut passengers = cmd.passenger_ids;
        if passengers.is_empty() {
            passengers.push(cmd.requester_id);
        }
        let target_x = (cmd.pickup_pos.x as f32)
            .clamp(DEFAULT_BOULEVARD_MIN_X + 1.0, DEFAULT_BOULEVARD_MAX_X - 1.0);
        self.spawn_vehicle(
            SpawnVehicleSpec {
                requested_id: None,
                kind: VehicleKind::InterTowerShuttle,
                lane,
                mission: TransitMission::InterTowerHail,
                target_drop_x: Some(target_x),
                disembark_pos: cmd.pickup_pos,
                passenger_ids: passengers,
                hail_requester: Some(cmd.requester_id),
                destination_tower: cmd.destination_tower,
            },
            out,
        );
    }

    fn handle_raid_dispatched(&mut self, ev: RaidDispatchedEvent, out: &mut TickOutput) {
        let (kind, lane_kind) = if ev.target_pos.y <= 7 {
            (VehicleKind::GangTruck, TransitLaneKind::GroundBoulevard)
        } else {
            (VehicleKind::RaiderHoverVan, TransitLaneKind::LowSkyLane)
        };
        let Some(lane) = self
            .state
            .lanes
            .values()
            .find(|l| l.kind == lane_kind)
            .or_else(|| self.state.lanes.values().next())
            .copied()
        else {
            return;
        };
        let drop_x = (ev.target_pos.x as f32)
            .clamp(DEFAULT_BOULEVARD_MIN_X + 1.0, DEFAULT_BOULEVARD_MAX_X - 1.0);
        self.spawn_vehicle(
            SpawnVehicleSpec {
                requested_id: None,
                kind,
                lane,
                mission: TransitMission::RaiderArrival,
                target_drop_x: Some(drop_x),
                disembark_pos: ev.target_pos,
                passenger_ids: ev.raider_entity_ids,
                hail_requester: None,
                destination_tower: String::new(),
            },
            out,
        );
    }

    fn handle_megacorp_retaliation(&mut self, ev: MegacorpRetaliationEvent, out: &mut TickOutput) {
        let (kind, mission) = match ev.kind {
            RetaliationKind::SecurityDroneDispatch => (
                VehicleKind::MegacorpDrone,
                TransitMission::MegacorpRetaliation,
            ),
            RetaliationKind::SignalInterference => (
                VehicleKind::RestockCourier,
                TransitMission::MegacorpRetaliation,
            ),
        };
        let Some(lane) = self.resolve_lane(None, kind) else {
            return;
        };
        let drop_x = 14.0_f32;
        self.spawn_vehicle(
            SpawnVehicleSpec {
                requested_id: None,
                kind,
                lane,
                mission,
                target_drop_x: Some(drop_x),
                disembark_pos: VoxelPos::new(14, lane.altitude_y.round() as i32, 2),
                passenger_ids: vec![ev.offender],
                hail_requester: None,
                destination_tower: ev.corp_name,
            },
            out,
        );
    }

    fn publish_state_and_hud(&mut self, store: &mut dyn RawTypedStore, out: &mut TickOutput) {
        let snap = self.state.summary_snapshot();
        if self.state.last_published_summary.as_ref() != Some(&snap) {
            let _ = store.set(TRANSIT_SUMMARY_KEY, &snap);
            out.push_contract_command(&project_transit_panel(&snap));
            self.state.last_published_summary = Some(snap);
        }
    }
}

impl Slice for ForegroundTransitSlice {
    fn id(&self) -> &'static str {
        SLICE_ID
    }

    fn subscriptions(&self) -> &[EventTopic] {
        &[EventTopic::TickStarted, EventTopic::EntityLifecycle]
    }

    fn contract_subscriptions(&self) -> &[ContractTopic] {
        const SUBS: &[ContractTopic] = &[
            ContractTopic::of::<RaidDispatchedEvent>(),
            ContractTopic::of::<MegacorpRetaliationEvent>(),
        ];
        SUBS
    }

    fn published_contracts(&self) -> &[ContractTopic] {
        const PUBLISHED: &[ContractTopic] = &[
            ContractTopic::of::<TransitVehicleDispatchedEvent>(),
            ContractTopic::of::<TransitVehicleArrivedEvent>(),
            ContractTopic::of::<TransitPassengersDisembarkedEvent>(),
            ContractTopic::of::<InterTowerTransitBoardedEvent>(),
        ];
        PUBLISHED
    }

    fn handled_contract_commands(&self) -> &[ContractTopic] {
        const COMMANDS: &[ContractTopic] = &[
            ContractTopic::of_command::<RegisterTransitLaneCmd>(),
            ContractTopic::of_command::<DispatchTransitVehicleCmd>(),
            ContractTopic::of_command::<HailInterTowerTransitCmd>(),
            ContractTopic::of_command::<SetForegroundFocusBoundsCmd>(),
        ];
        COMMANDS
    }

    fn registered_elements(&self) -> Vec<ElementRegistration> {
        let make = |id: &str, tier_tag: &str| {
            ElementRegistration::new(
                id,
                FallbackChain::builder().floor(CorePrimitive::PropStatic),
            )
            .with_tag(TAG_FOREGROUND_TRANSIT)
            .with_tag("transit_vehicle")
            .with_tag(tier_tag)
        };
        vec![
            make(ELEMENT_AMBIENT_SPINNER, "sky_vehicle"),
            make(ELEMENT_DELIVERY_VAN, "ground_vehicle"),
            make(ELEMENT_GANG_TRUCK, "ground_vehicle"),
            make(ELEMENT_RAIDER_HOVER_VAN, "sky_vehicle"),
            make(ELEMENT_MEGACORP_DRONE, "sky_vehicle"),
            make(ELEMENT_RESTOCK_COURIER, "sky_vehicle"),
            make(ELEMENT_INTER_TOWER_SHUTTLE, "sky_vehicle"),
        ]
    }

    fn on_tick(
        &mut self,
        _tick: u64,
        events: &[CoreEvent],
        _query: &dyn WorldQuery,
        store: &mut dyn RawTypedStore,
    ) -> TickOutput {
        let mut out = TickOutput::new();
        self.state.ensure_default_lanes_and_ambient();

        for event in events {
            if let CoreEvent::EntityDespawned(dead) = event {
                advance::handle_entity_despawned(&mut self.state, *dead);
            }
        }

        for cmd in decode_contract_commands::<RegisterTransitLaneCmd>(events)
            .into_iter()
            .flatten()
        {
            self.handle_register_lane(cmd);
        }

        for cmd in decode_contract_commands::<SetForegroundFocusBoundsCmd>(events)
            .into_iter()
            .flatten()
        {
            self.state.focus_bounds = cmd.bounds;
            for veh in self.state.vehicles.values_mut() {
                veh.recompute_depth_fade(self.state.focus_bounds);
            }
        }

        for cmd in decode_contract_commands::<DispatchTransitVehicleCmd>(events)
            .into_iter()
            .flatten()
        {
            self.handle_dispatch_vehicle(cmd, &mut out);
        }

        for cmd in decode_contract_commands::<HailInterTowerTransitCmd>(events)
            .into_iter()
            .flatten()
        {
            self.handle_hail_inter_tower(cmd, &mut out);
        }

        for ev in decode_contract_events::<RaidDispatchedEvent>(events)
            .into_iter()
            .flatten()
        {
            self.handle_raid_dispatched(ev, &mut out);
        }

        for ev in decode_contract_events::<MegacorpRetaliationEvent>(events)
            .into_iter()
            .flatten()
        {
            self.handle_megacorp_retaliation(ev, &mut out);
        }

        if events
            .iter()
            .any(|e| matches!(e, CoreEvent::TickStarted(_)))
        {
            advance::advance_vehicles(&mut self.state, &mut out);
        }

        self.publish_state_and_hud(store, &mut out);
        out
    }

    fn save(&self) -> Result<Snapshot, SliceError> {
        self.state.save_state()
    }

    fn load(&mut self, snapshot: Snapshot) -> Result<(), SliceError> {
        self.state.load_state(snapshot)
    }
}
