use chromaturm_slice_sdk::{
    EntityId, SchemaTyped, SliceContractCommand, SliceContractEvent, VoxelPos,
};

use crate::{
    DEFAULT_DEPTH_FADE_ALPHA, DispatchTransitVehicleCmd, ForegroundFocusBounds,
    ForegroundVehicleSnapshot, HailInterTowerTransitCmd, InterTowerTransitBoardedEvent,
    RegisterTransitLaneCmd, SetForegroundFocusBoundsCmd, TransitLaneId, TransitLaneKind,
    TransitLaneSpec, TransitMission, TransitPassengersDisembarkedEvent, TransitSummarySnapshot,
    TransitVehicleArrivedEvent, TransitVehicleDispatchedEvent, VehicleId, VehicleKind,
    VehiclePhase,
};

#[test]
fn commands_and_events_round_trip_deterministically() {
    let lane = TransitLaneSpec {
        id: TransitLaneId::new(1),
        kind: TransitLaneKind::GroundBoulevard,
        altitude_y: 4.0,
        z_depth: 7.4,
        speed_x: 0.65,
        direction: 1,
    };
    let reg = RegisterTransitLaneCmd { lane };
    assert_eq!(
        RegisterTransitLaneCmd::decode_contract(&reg.encode_contract()).unwrap(),
        reg
    );

    let dispatch = DispatchTransitVehicleCmd {
        vehicle_id: Some(VehicleId::new(42)),
        kind: VehicleKind::GangTruck,
        lane_id: Some(TransitLaneId::new(1)),
        mission: TransitMission::RaiderArrival,
        target_drop_x: Some(21.5),
        passenger_ids: vec![EntityId::from_u64(101), EntityId::from_u64(102)],
    };
    assert_eq!(
        DispatchTransitVehicleCmd::decode_contract(&dispatch.encode_contract()).unwrap(),
        dispatch
    );

    let hail = HailInterTowerTransitCmd {
        requester_id: EntityId::from_u64(7),
        passenger_ids: vec![EntityId::from_u64(7), EntityId::from_u64(8)],
        pickup_pos: VoxelPos::new(21, 5, 2),
        prefer_sky_dock: true,
        destination_tower: "Neo-Shinjuku Spire 4".into(),
    };
    assert_eq!(
        HailInterTowerTransitCmd::decode_contract(&hail.encode_contract()).unwrap(),
        hail
    );

    let focus = SetForegroundFocusBoundsCmd {
        bounds: Some(ForegroundFocusBounds::new(4.0, 14.0, 4.0, 9.5)),
    };
    assert_eq!(
        SetForegroundFocusBoundsCmd::decode_contract(&focus.encode_contract()).unwrap(),
        focus
    );

    let ev_disp = TransitVehicleDispatchedEvent {
        vehicle_id: VehicleId::new(42),
        kind: VehicleKind::RaiderHoverVan,
        lane_id: TransitLaneId::new(3),
        mission: TransitMission::RaiderArrival,
        passenger_ids: vec![EntityId::from_u64(101)],
        spawn_pos: [-12.0, 9.5, 8.4],
    };
    assert_eq!(
        TransitVehicleDispatchedEvent::decode_contract(&ev_disp.encode_contract()).unwrap(),
        ev_disp
    );

    let ev_arr = TransitVehicleArrivedEvent {
        vehicle_id: VehicleId::new(42),
        kind: VehicleKind::RaiderHoverVan,
        lane_id: TransitLaneId::new(3),
        mission: TransitMission::RaiderArrival,
        arrival_pos: [12.0, 9.5, 8.4],
    };
    assert_eq!(
        TransitVehicleArrivedEvent::decode_contract(&ev_arr.encode_contract()).unwrap(),
        ev_arr
    );

    let ev_dis = TransitPassengersDisembarkedEvent {
        vehicle_id: VehicleId::new(42),
        kind: VehicleKind::GangTruck,
        mission: TransitMission::RaiderArrival,
        disembark_pos: VoxelPos::new(21, 5, 2),
        passenger_ids: vec![EntityId::from_u64(101), EntityId::from_u64(102)],
    };
    assert_eq!(
        TransitPassengersDisembarkedEvent::decode_contract(&ev_dis.encode_contract()).unwrap(),
        ev_dis
    );

    let ev_board = InterTowerTransitBoardedEvent {
        vehicle_id: VehicleId::new(99),
        requester_id: EntityId::from_u64(7),
        passenger_ids: vec![EntityId::from_u64(7)],
        pickup_pos: VoxelPos::new(21, 5, 2),
        destination_tower: "Kurogane Arcology".into(),
    };
    assert_eq!(
        InterTowerTransitBoardedEvent::decode_contract(&ev_board.encode_contract()).unwrap(),
        ev_board
    );
}

#[test]
fn summary_snapshot_round_trips_and_rejects_corrupt_payloads() {
    let snap = TransitSummarySnapshot {
        lanes: vec![TransitLaneSpec {
            id: TransitLaneId::new(1),
            kind: TransitLaneKind::LowSkyLane,
            altitude_y: 9.5,
            z_depth: 8.6,
            speed_x: 0.9,
            direction: -1,
        }],
        vehicles: vec![ForegroundVehicleSnapshot {
            id: VehicleId::new(7),
            kind: VehicleKind::AmbientSpinner,
            lane_id: TransitLaneId::new(1),
            mission: TransitMission::AmbientTraffic,
            phase: VehiclePhase::Cruising,
            pos: [10.0, 9.5, 8.6],
            vel_x: -0.9,
            passenger_ids: Vec::new(),
            depth_fade_alpha: DEFAULT_DEPTH_FADE_ALPHA,
            click_through: true,
        }],
        focus_bounds: Some(ForegroundFocusBounds::new(5.0, 15.0, 5.0, 10.0)),
        total_dispatched: 5,
        total_disembarked: 2,
        total_boarded: 1,
        ..TransitSummarySnapshot::default()
    };

    let bytes = snap.encode();
    let decoded = TransitSummarySnapshot::decode(&bytes).expect("decode summary");
    assert_eq!(decoded, snap);
    assert_eq!(decoded.sky_vehicle_count(), 1);
    assert_eq!(decoded.ground_vehicle_count(), 0);
    assert_eq!(decoded.faded_vehicle_count(), 1);
    assert!(decoded.all_click_through());

    // Truncated bytes rejected cleanly.
    assert!(TransitSummarySnapshot::decode(&bytes[..bytes.len() - 2]).is_err());

    // Invalid direction (0) rejected cleanly.
    let mut bad_lane = RegisterTransitLaneCmd {
        lane: TransitLaneSpec {
            id: TransitLaneId::new(1),
            kind: TransitLaneKind::GroundBoulevard,
            altitude_y: 4.0,
            z_depth: 7.4,
            speed_x: 0.5,
            direction: 1,
        },
    }
    .encode_contract();
    *bad_lane.last_mut().unwrap() = 0;
    assert!(RegisterTransitLaneCmd::decode_contract(&bad_lane).is_err());
}
