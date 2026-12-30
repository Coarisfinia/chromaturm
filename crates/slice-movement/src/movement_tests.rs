use chromaturm_core::{
    CoreCommand, CoreEvent, EmptyWorldQuery, EntityId, EntitySpawnedEvent, InMemoryTypedStore,
    Simulation, SimulationConfig, Slice, SpawnEntityCmd, Transform, TypedStore, Vec3,
    VoxelMaterialId, VoxelPos, WorldQuery,
};
use lib_stat_contract::tags::TEMPO;
use lib_stat_contract::{
    BodyPartId, StatEntrySnapshot, StatTableSnapshot, entity_stat_snapshot_key,
};
use lib_transport_contract::{
    CargoClass, SetPawnCargoCmd, TRANSPORT_NETWORK_KEY, TransportNetworkSnapshot,
    TransportRejectReason, TransportRejectedEvent, TransportShaftDesc, TransportShaftKind,
    VerticalTravelMode, entity_movement_status_key,
};

use crate::{MovementSlice, SetMoveTarget, evaluate_climb_speed};

struct SingleEntityWorld(EntityId, Transform);
impl WorldQuery for SingleEntityWorld {
    fn get_voxel(&self, _pos: VoxelPos) -> VoxelMaterialId {
        0
    }
    fn column_top_y(&self, _x: i32, _z: i32) -> Option<i32> {
        None
    }
    fn entity_transform(&self, entity: EntityId) -> Option<Transform> {
        (entity == self.0).then_some(self.1)
    }
    fn entity_has_tag(&self, _entity: EntityId, _tag: &str) -> bool {
        false
    }
    fn entities_with_tag(&self, _tag: &str) -> Vec<EntityId> {
        Vec::new()
    }
    fn entities_in_radius(&self, _center: Vec3, _radius: f32) -> Vec<EntityId> {
        Vec::new()
    }
    fn is_reserved(&self, _target: EntityId) -> Option<EntityId> {
        None
    }
}

fn make_anatomy_snapshot(
    tempo: f32,
    left_arm: f32,
    right_arm: f32,
    left_hand: f32,
    right_hand: f32,
    left_leg: f32,
    right_leg: f32,
) -> StatTableSnapshot {
    let mut entries = vec![StatEntrySnapshot {
        stat_id: TEMPO.id(),
        base_value: tempo,
        effective_value: tempo,
        normalized: tempo / 30.0,
        active_modifier_count: 0,
    }];
    for (part, hp) in [
        (BodyPartId::LeftArm, left_arm),
        (BodyPartId::RightArm, right_arm),
        (BodyPartId::LeftHand, left_hand),
        (BodyPartId::RightHand, right_hand),
        (BodyPartId::LeftLeg, left_leg),
        (BodyPartId::RightLeg, right_leg),
    ] {
        entries.push(StatEntrySnapshot {
            stat_id: part.stat_id(),
            base_value: part.max_hp(),
            effective_value: hp,
            normalized: hp / part.max_hp(),
            active_modifier_count: 0,
        });
    }
    StatTableSnapshot { entries }
}

#[test]
fn handles_set_move_target_contract_and_preserves_target_losslessly_across_snapshots() {
    let mut original = MovementSlice::new(0.5);
    let mut store = InMemoryTypedStore::new();
    let mover_a = EntityId::new(1, 1);
    let mover_b = EntityId::new(2, 1);
    let target_a = Vec3::new(3.0, 1.0, 4.0);

    let world = SingleEntityWorld(mover_a, Transform::from_xyz(0.0, 1.0, 0.0));

    original.on_tick(
        0,
        &[
            CoreEvent::EntitySpawned(EntitySpawnedEvent {
                entity: mover_a,
                element_id: "slice_movement:runner_pawn".into(),
                transform: Transform::from_xyz(0.0, 1.0, 0.0),
                mesh: None,
            }),
            CoreEvent::EntitySpawned(EntitySpawnedEvent {
                entity: mover_b,
                element_id: "slice_movement:runner_pawn".into(),
                transform: Transform::from_xyz(5.0, 1.0, 5.0),
                mesh: None,
            }),
            CoreEvent::contract_command(&SetMoveTarget {
                entity: mover_a,
                target: target_a,
            }),
            CoreEvent::contract_command(&SetPawnCargoCmd {
                entity: mover_a,
                cargo: CargoClass::Light,
            }),
        ],
        &world,
        &mut store,
    );
    assert_eq!(original.target_of(mover_a), Some(target_a));
    assert_eq!(original.target_of(mover_b), None);
    assert_eq!(original.cargo_of(mover_a), CargoClass::Light);

    let snap = original.save().expect("save succeeds");
    let mut restored = MovementSlice::new(0.5);
    restored.load(snap).expect("load succeeds");
    assert_eq!(restored.target_of(mover_a), Some(target_a));
    assert_eq!(restored.cargo_of(mover_a), CargoClass::Light);

    let out_orig = original.on_tick(
        1,
        &[CoreEvent::TickStarted(1)],
        &EmptyWorldQuery,
        &mut store,
    );
    let out_rest = restored.on_tick(
        1,
        &[CoreEvent::TickStarted(1)],
        &EmptyWorldQuery,
        &mut store,
    );
    assert_eq!(out_orig, out_rest);
    assert_eq!(
        out_orig
            .commands
            .iter()
            .filter(|c| matches!(c, CoreCommand::MoveEntity(_)))
            .count(),
        1
    );
    assert_eq!(
        out_orig
            .commands
            .iter()
            .filter(|c| matches!(c, CoreCommand::RequestAsyncPath(_)))
            .count(),
        1
    );
}

#[test]
fn anatomy_driven_climbing_scales_with_limbs_and_tempo_and_blocks_missing_limbs() {
    let intact = make_anatomy_snapshot(15.0, 35.0, 35.0, 20.0, 20.0, 40.0, 40.0);
    let missing_hand = make_anatomy_snapshot(15.0, 35.0, 35.0, 0.0, 20.0, 40.0, 40.0);
    let high_tempo = make_anatomy_snapshot(32.0, 35.0, 35.0, 20.0, 20.0, 40.0, 40.0);
    let no_arms = make_anatomy_snapshot(15.0, 0.0, 0.0, 0.0, 0.0, 40.0, 40.0);
    let no_legs = make_anatomy_snapshot(15.0, 35.0, 35.0, 20.0, 20.0, 0.0, 0.0);

    let (ok_intact, v_intact) = evaluate_climb_speed(0.5, Some(&intact));
    let (ok_hand, v_hand) = evaluate_climb_speed(0.5, Some(&missing_hand));
    let (ok_fast, v_fast) = evaluate_climb_speed(0.5, Some(&high_tempo));
    let (ok_no_arms, v_no_arms) = evaluate_climb_speed(0.5, Some(&no_arms));
    let (ok_no_legs, v_no_legs) = evaluate_climb_speed(0.5, Some(&no_legs));

    assert!(ok_intact && ok_hand && ok_fast);
    assert!(v_hand < v_intact, "missing hand must slow climbing");
    assert!(v_fast > v_intact * 2.0, "high Tempo must boost climbing");
    assert!(!ok_no_arms && v_no_arms == 0.0);
    assert!(!ok_no_legs && v_no_legs == 0.0);
}

#[test]
fn routes_mag_rail_powered_vs_unpowered_slide_and_pneumatic_heavy_rejection() {
    let mut sim = Simulation::new(SimulationConfig::default());
    sim.mount_slice(Box::new(MovementSlice::new(0.5)))
        .expect("mount slice-movement");

    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "slice_movement:runner_pawn".into(),
        transform: Transform::from_xyz(6.5, 5.0, -0.5),
        mesh: None,
    }));
    sim.sim_tick();
    let pawn = sim.entity_ids()[0];

    // Seed an unpowered Mag-Rail at (6, -1) spanning y=1..=15.
    let unpowered_mag = TransportNetworkSnapshot {
        shafts: vec![TransportShaftDesc {
            shaft_id: 1,
            kind: TransportShaftKind::MagRail,
            x: 6,
            z: -1,
            min_y: 1,
            max_y: 15,
            powered: false,
            capacity: 1,
            active_riders: 0,
        }],
    };
    sim.store_mut()
        .set(TRANSPORT_NETWORK_KEY, &unpowered_mag)
        .unwrap();
    sim.store_mut()
        .set(
            entity_stat_snapshot_key(pawn),
            &make_anatomy_snapshot(15.0, 35.0, 35.0, 20.0, 20.0, 40.0, 40.0),
        )
        .unwrap();

    // Going DOWN on unpowered Mag-Rail uses emergency gravity slide-down!
    sim.dispatch_contract_command(&SetMoveTarget {
        entity: pawn,
        target: Vec3::new(6.5, 1.0, -0.5),
    });
    sim.sim_tick();
    sim.sim_tick();
    let status_down = sim
        .store()
        .get(entity_movement_status_key(pawn))
        .unwrap()
        .unwrap();
    assert_eq!(status_down.mode, VerticalTravelMode::MagRailEmergencySlide);

    // Going UP on unpowered Mag-Rail falls back to anatomy-driven Climbing!
    sim.dispatch_contract_command(&SetMoveTarget {
        entity: pawn,
        target: Vec3::new(6.5, 12.0, -0.5),
    });
    sim.sim_tick();
    sim.sim_tick();
    let status_up = sim
        .store()
        .get(entity_movement_status_key(pawn))
        .unwrap()
        .unwrap();
    assert_eq!(status_up.mode, VerticalTravelMode::Climbing);

    // Swap to PneumaticTube only and load HeavyFreight -> rejected!
    let tube_only = TransportNetworkSnapshot {
        shafts: vec![TransportShaftDesc {
            shaft_id: 2,
            kind: TransportShaftKind::PneumaticTube,
            x: 6,
            z: -1,
            min_y: 1,
            max_y: 15,
            powered: true,
            capacity: 1,
            active_riders: 0,
        }],
    };
    sim.store_mut()
        .set(TRANSPORT_NETWORK_KEY, &tube_only)
        .unwrap();
    sim.dispatch_contract_command(&SetPawnCargoCmd {
        entity: pawn,
        cargo: CargoClass::HeavyFreight,
    });
    sim.dispatch_contract_command(&SetMoveTarget {
        entity: pawn,
        target: Vec3::new(6.5, 15.0, -0.5),
    });
    let mut slice = MovementSlice::new(0.5);
    let mut store = InMemoryTypedStore::new();
    store.set(TRANSPORT_NETWORK_KEY, &tube_only).unwrap();
    let out = slice.on_tick(
        1,
        &[
            CoreEvent::TickStarted(1),
            CoreEvent::EntitySpawned(EntitySpawnedEvent {
                entity: pawn,
                element_id: "slice_movement:runner_pawn".into(),
                transform: Transform::from_xyz(6.5, 5.0, -0.5),
                mesh: None,
            }),
            CoreEvent::contract_command(&SetPawnCargoCmd {
                entity: pawn,
                cargo: CargoClass::HeavyFreight,
            }),
            CoreEvent::contract_command(&SetMoveTarget {
                entity: pawn,
                target: Vec3::new(6.5, 15.0, -0.5),
            }),
        ],
        &EmptyWorldQuery,
        &mut store,
    );
    let rejected: Vec<TransportRejectedEvent> =
        chromaturm_core::sdk::decode_contract_events(&out.events)
            .into_iter()
            .flatten()
            .collect();
    assert_eq!(rejected.len(), 1);
    assert_eq!(rejected[0].kind, TransportShaftKind::PneumaticTube);
    assert_eq!(
        rejected[0].reason,
        TransportRejectReason::OversizedHeavyCargo
    );
}

#[test]
fn enforces_shaft_capacity_for_single_rider_tube_and_multi_pawn_freight_lift() {
    let mut sim = Simulation::new(SimulationConfig::default());
    sim.mount_slice(Box::new(MovementSlice::new(0.5)))
        .expect("mount slice-movement");

    for x in [10.5_f32, 11.0] {
        sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
            element_id: "slice_movement:runner_pawn".into(),
            transform: Transform::from_xyz(x, 1.0, -0.5),
            mesh: None,
        }));
    }
    sim.sim_tick();
    let p1 = sim.entity_ids()[0];
    let p2 = sim.entity_ids()[1];

    // Single capacity-1 PneumaticTube + capacity-4 FreightLift.
    let net = TransportNetworkSnapshot {
        shafts: vec![
            TransportShaftDesc {
                shaft_id: 2,
                kind: TransportShaftKind::PneumaticTube,
                x: 10,
                z: -1,
                min_y: 1,
                max_y: 15,
                powered: true,
                capacity: 1,
                active_riders: 0,
            },
            TransportShaftDesc {
                shaft_id: 3,
                kind: TransportShaftKind::FreightLift,
                x: 16,
                z: -1,
                min_y: 1,
                max_y: 15,
                powered: true,
                capacity: 4,
                active_riders: 0,
            },
        ],
    };
    sim.store_mut().set(TRANSPORT_NETWORK_KEY, &net).unwrap();
    for p in [p1, p2] {
        sim.dispatch_contract_command(&SetMoveTarget {
            entity: p,
            target: Vec3::new(10.5, 14.0, -0.5),
        });
    }
    sim.sim_tick();
    sim.sim_tick();

    let s1 = sim
        .store()
        .get(entity_movement_status_key(p1))
        .unwrap()
        .unwrap();
    let s2 = sim
        .store()
        .get(entity_movement_status_key(p2))
        .unwrap()
        .unwrap();
    assert_eq!(
        s1.mode,
        VerticalTravelMode::PneumaticTube,
        "first pawn takes capacity-1 PneumaticTube"
    );
    assert_eq!(
        s2.mode,
        VerticalTravelMode::FreightLift,
        "second simultaneous pawn spills over to capacity-4 FreightLift"
    );
}

#[test]
fn async_path_caches_waypoints_and_invalidates_only_on_dirty_touched_chunk() {
    use chromaturm_core::{
        AsyncPathResolvedEvent, ChunkCoord, CoreEvent, VoxelChangedEvent, VoxelPos,
    };

    let mut slice = MovementSlice::new(0.5);
    let pawn_a = EntityId::new(1, 0);
    let pawn_b = EntityId::new(2, 0);
    slice.set_target(pawn_a, Vec3::new(5.0, 1.0, 1.0));
    slice.set_target(pawn_b, Vec3::new(40.0, 1.0, 1.0));

    let mut store = chromaturm_core::InMemoryTypedStore::new();
    let query = chromaturm_core::EmptyWorldQuery;
    let out = slice.on_tick(
        0,
        &[CoreEvent::TickStarted(0)],
        &query,
        &mut store.scoped("slice-movement"),
    );
    let reqs: Vec<_> = out
        .commands
        .iter()
        .filter_map(|c| match c {
            CoreCommand::RequestAsyncPath(req) => Some(req.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(reqs.len(), 2, "both movers should emit RequestAsyncPath");

    let req_a = reqs.iter().find(|r| r.requester_entity == pawn_a).unwrap();
    let req_b = reqs.iter().find(|r| r.requester_entity == pawn_b).unwrap();

    // Deliver resolved paths: pawn A in chunk (0,0,0), pawn B in chunk (1,0,0).
    let _ = slice.on_tick(
        1,
        &[
            CoreEvent::AsyncPathResolved(AsyncPathResolvedEvent {
                request_id: req_a.request_id,
                requester_entity: pawn_a,
                origin_tick: 0,
                path: Some(vec![VoxelPos::new(0, 1, 1), VoxelPos::new(5, 1, 1)]),
            }),
            CoreEvent::AsyncPathResolved(AsyncPathResolvedEvent {
                request_id: req_b.request_id,
                requester_entity: pawn_b,
                origin_tick: 0,
                path: Some(vec![VoxelPos::new(35, 1, 1), VoxelPos::new(40, 1, 1)]),
            }),
        ],
        &query,
        &mut store.scoped("slice-movement"),
    );
    assert!(slice.cached_path_of(pawn_a).is_some());
    assert!(slice.cached_path_of(pawn_b).is_some());
    assert_eq!(slice.dirty_invalidations_count(), 0);
    assert!(
        slice
            .cached_path_of(pawn_a)
            .unwrap()
            .touched_chunks
            .contains(&ChunkCoord::new(0, 0, 0))
    );

    // Mutating a voxel in chunk (0,0,0) invalidates ONLY pawn A, leaving pawn B cached!
    let _ = slice.on_tick(
        2,
        &[CoreEvent::VoxelChanged(VoxelChangedEvent {
            pos: VoxelPos::new(3, 1, 1),
            old_material: 0,
            new_material: 1,
        })],
        &query,
        &mut store.scoped("slice-movement"),
    );
    assert!(
        slice.cached_path_of(pawn_a).is_none(),
        "pawn A path in dirty chunk (0,0,0) must be invalidated"
    );
    assert!(
        slice.cached_path_of(pawn_b).is_some(),
        "pawn B path in untouched chunk (1,0,0) must remain cached"
    );
    assert_eq!(slice.dirty_invalidations_count(), 1);
}
