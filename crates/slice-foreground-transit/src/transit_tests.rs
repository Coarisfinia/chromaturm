use chromaturm_core::{
    CoreCommand, EntityId, Simulation, SimulationConfig, Slice, SliceContractEvent, SpawnEntityCmd,
    Transform, TypedStore, VoxelPos,
};
use lib_factions_contract::{FactionId, FactionKind, RaidDispatchedEvent, RaidDoctrine};
use lib_transit_contract::{
    DEFAULT_DEPTH_FADE_ALPHA, DispatchTransitVehicleCmd, ForegroundFocusBounds,
    HailInterTowerTransitCmd, InterTowerTransitBoardedEvent, SetForegroundFocusBoundsCmd,
    TRANSIT_SUMMARY_KEY, TransitMission, TransitPassengersDisembarkedEvent, VehicleKind,
    VehiclePhase,
};
use lib_vending_contract::{MegacorpRetaliationEvent, RetaliationKind};

use crate::{ForegroundTransitSlice, SLICE_ID};

fn test_sim() -> Simulation {
    let mut sim = Simulation::new(SimulationConfig::default());
    sim.mount_slice(Box::new(ForegroundTransitSlice::new()))
        .expect("mount slice-foreground-transit");
    sim
}

#[test]
fn ambient_boulevard_and_skylanes_advance_deterministically() {
    let mut sim = test_sim();
    sim.sim_tick();
    let snap1 = sim
        .store()
        .get(TRANSIT_SUMMARY_KEY)
        .unwrap()
        .expect("summary published");
    assert_eq!(snap1.lanes.len(), 5);
    assert!(snap1.ground_vehicle_count() >= 2);
    assert!(snap1.sky_vehicle_count() >= 4);
    assert!(snap1.all_click_through());

    let first_x = snap1.vehicles[0].pos[0];
    sim.sim_tick();
    let snap2 = sim.store().get(TRANSIT_SUMMARY_KEY).unwrap().unwrap();
    assert_ne!(snap2.vehicles[0].pos[0], first_x);
}

#[test]
fn raid_dispatched_triggers_curb_gang_truck_and_disembark() {
    let mut sim = test_sim();
    sim.sim_tick();

    let raiders = vec![EntityId::from_u64(501), EntityId::from_u64(502)];
    sim.publish_contract(&RaidDispatchedEvent {
        raid_id: 1,
        faction_id: FactionId::new(1),
        faction_kind: FactionKind::Gang,
        doctrine: RaidDoctrine::NonLethalStunBonkLootCapture,
        origin_base_id: None,
        target_pos: VoxelPos::new(18, 5, 2),
        raider_entity_ids: raiders.clone(),
        is_fallback_ecology: false,
    })
    .expect("publish RaidDispatchedEvent");

    let mut saw_disembark = false;
    for _ in 0..80 {
        sim.sim_tick();
        if let Some(snap) = sim.store().get(TRANSIT_SUMMARY_KEY).unwrap()
            && snap.total_disembarked >= 2
        {
            saw_disembark = true;
            break;
        }
    }
    assert!(
        saw_disembark,
        "gang truck must arrive and disembark raiders"
    );
}

#[test]
fn megacorp_retaliation_and_inter_tower_hail_work_and_despawn_cleanly() {
    let mut sim = test_sim();
    sim.sim_tick();

    sim.publish_contract(&MegacorpRetaliationEvent {
        machine_id: EntityId::from_u64(88),
        corp_name: "Kurogane".into(),
        kind: RetaliationKind::SecurityDroneDispatch,
        severity: 2,
        offender: EntityId::from_u64(77),
    })
    .expect("publish MegacorpRetaliationEvent");

    sim.dispatch_contract_command(&HailInterTowerTransitCmd {
        requester_id: EntityId::from_u64(900),
        passenger_ids: vec![EntityId::from_u64(900), EntityId::from_u64(901)],
        pickup_pos: VoxelPos::new(12, 10, 2),
        prefer_sky_dock: true,
        destination_tower: "Kowloon Spire".into(),
    });

    sim.sim_tick();
    let mid = sim.store().get(TRANSIT_SUMMARY_KEY).unwrap().unwrap();
    assert!(
        mid.vehicles
            .iter()
            .any(|v| v.kind == VehicleKind::MegacorpDrone
                && v.mission == TransitMission::MegacorpRetaliation)
    );
    assert!(
        mid.vehicles
            .iter()
            .any(|v| v.kind == VehicleKind::InterTowerShuttle
                && v.mission == TransitMission::InterTowerHail)
    );

    for _ in 0..120 {
        sim.sim_tick();
    }
    let after = sim.store().get(TRANSIT_SUMMARY_KEY).unwrap().unwrap();
    assert!(after.total_boarded >= 2, "shuttle must board hailed pawns");
    assert!(
        !after
            .vehicles
            .iter()
            .any(|v| v.kind == VehicleKind::InterTowerShuttle),
        "departed shuttle must despawn cleanly after exiting corridor"
    );
    // Keep imports verified for contract types.
    let _ = (
        TransitPassengersDisembarkedEvent::INTERFACE_ID,
        InterTowerTransitBoardedEvent::INTERFACE_ID,
    );
}

#[test]
fn depth_fade_bounds_and_despawn_cleanup_and_save_load() {
    let mut sim = test_sim();
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "test:pawn".into(),
        transform: Transform::from_xyz(10.0, 5.0, 2.0),
        mesh: None,
    }));
    sim.sim_tick();
    let pawn = sim.entity_ids()[0];

    sim.dispatch_contract_command(&SetForegroundFocusBoundsCmd {
        bounds: Some(ForegroundFocusBounds::new(-20.0, 50.0, 0.0, 25.0)),
    });
    sim.dispatch_contract_command(&DispatchTransitVehicleCmd {
        vehicle_id: None,
        kind: VehicleKind::GangTruck,
        lane_id: None,
        mission: TransitMission::RaiderArrival,
        target_drop_x: Some(15.0),
        passenger_ids: vec![pawn],
    });
    sim.sim_tick();

    let snap = sim.store().get(TRANSIT_SUMMARY_KEY).unwrap().unwrap();
    assert!(snap.faded_vehicle_count() >= 1);
    assert!(
        snap.vehicles
            .iter()
            .all(|v| (v.depth_fade_alpha - DEFAULT_DEPTH_FADE_ALPHA).abs() < 1e-4)
    );
    assert!(
        snap.vehicles
            .iter()
            .any(|v| v.phase == VehiclePhase::ApproachingDrop)
    );

    // Despawn passenger and verify cleanup.
    sim.enqueue_command(CoreCommand::DespawnEntity(pawn));
    sim.sim_tick();
    let after_despawn = sim.store().get(TRANSIT_SUMMARY_KEY).unwrap().unwrap();
    assert!(
        after_despawn
            .vehicles
            .iter()
            .all(|v| !v.passenger_ids.contains(&pawn))
    );

    // Save/load lossless round-trip.
    let save = sim.capture_save_snapshot();
    let blob = save
        .slice_snapshots
        .get(SLICE_ID)
        .expect("slice-foreground-transit snapshot")
        .clone();
    let mut restored = ForegroundTransitSlice::new();
    restored.load(blob.clone()).expect("reload");
    assert_eq!(restored.save().expect("re-save"), blob);
}

#[test]
fn mission_vehicle_evicts_ambient_when_corridor_at_capacity() {
    let mut sim = test_sim();
    sim.sim_tick();

    // Fill corridor to MAX_VEHICLES_IN_SNAPSHOT with ambient spinners.
    for _ in 0..lib_transit_contract::MAX_VEHICLES_IN_SNAPSHOT {
        sim.dispatch_contract_command(&DispatchTransitVehicleCmd {
            vehicle_id: None,
            kind: VehicleKind::AmbientSpinner,
            lane_id: None,
            mission: TransitMission::AmbientTraffic,
            target_drop_x: None,
            passenger_ids: Vec::new(),
        });
    }
    sim.sim_tick();
    assert_eq!(
        sim.store()
            .get(TRANSIT_SUMMARY_KEY)
            .unwrap()
            .unwrap()
            .vehicles
            .len(),
        lib_transit_contract::MAX_VEHICLES_IN_SNAPSHOT
    );

    // High-priority raid drop must evict an ambient vehicle instead of being dropped.
    sim.dispatch_contract_command(&DispatchTransitVehicleCmd {
        vehicle_id: None,
        kind: VehicleKind::RaiderHoverVan,
        lane_id: None,
        mission: TransitMission::RaiderArrival,
        target_drop_x: Some(15.0),
        passenger_ids: vec![EntityId::from_u64(777)],
    });
    sim.sim_tick();
    let snap = sim.store().get(TRANSIT_SUMMARY_KEY).unwrap().unwrap();
    assert!(snap.vehicles.iter().any(
        |v| v.kind == VehicleKind::RaiderHoverVan && v.mission == TransitMission::RaiderArrival
    ));
}
