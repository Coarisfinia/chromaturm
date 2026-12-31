use chromaturm_core::{
    CoreCommand, EntityId, RenderDelta, RenderableSpawn, SliceContractCommand, TAG_ACTOR_PAWN,
    Transform, VoxelPos,
};
use lib_door_contract::{DoorRecordSnapshot, DoorState, DoorsSummarySnapshot, OrderDoorToggleCmd};
use lib_transit_contract::TAG_FOREGROUND_TRANSIT;
use lib_ui_contract::SelectPawnCmd;

use crate::render_consumer::RenderDeltaConsumer;
use crate::renderer::Camera;
use crate::renderer::math::Vec3f;

use super::{
    Aabb, PickCandidate, PickTargetKind, ViewportMouseButton, ViewportPick,
    is_foreground_click_through, pick_closest_candidate, pick_viewport_entity, screen_to_world_ray,
    translate_viewport_click,
};

fn side_view_camera() -> Camera {
    Camera {
        position: Vec3f::new(11.0, 15.0, 37.0),
        target: Vec3f::new(11.0, 8.8, 2.0),
        up: Vec3f::Y,
        fov_y_degrees: 36.0,
        near: 0.3,
        far: 180.0,
    }
}

#[test]
fn center_screen_ray_points_directly_through_camera_target() {
    let cam = side_view_camera();
    let ray = screen_to_world_ray(&cam, 640.0, 360.0, 1280.0, 720.0);
    let expected_dir = Vec3f::new(
        cam.target.x - cam.position.x,
        cam.target.y - cam.position.y,
        cam.target.z - cam.position.z,
    )
    .normalize();
    assert!((ray.direction.x - expected_dir.x).abs() < 1e-5);
    assert!((ray.direction.y - expected_dir.y).abs() < 1e-5);
    assert!((ray.direction.z - expected_dir.z).abs() < 1e-5);
}

#[test]
fn ray_aabb_picks_closest_overlapping_candidate() {
    let cam = side_view_camera();
    let ray = screen_to_world_ray(&cam, 640.0, 360.0, 1280.0, 720.0);
    let near_pawn = EntityId::from_u64(1);
    let far_door = EntityId::from_u64(2);
    let candidates = [
        PickCandidate {
            entity_id: far_door,
            kind: PickTargetKind::Door,
            bounds: Aabb::new(Vec3f::new(10.0, 7.0, 0.0), Vec3f::new(12.0, 10.0, 2.0)),
        },
        PickCandidate {
            entity_id: near_pawn,
            kind: PickTargetKind::Pawn,
            bounds: Aabb::new(Vec3f::new(10.0, 7.0, 3.0), Vec3f::new(12.0, 10.0, 5.0)),
        },
    ];
    let hit = pick_closest_candidate(ray, &candidates).expect("should hit closest box");
    assert_eq!(hit.entity_id, near_pawn);
    assert_eq!(hit.kind, PickTargetKind::Pawn);
}

#[test]
fn left_click_pawn_and_right_click_door_translate_to_typed_commands() {
    let pawn_id = EntityId::from_u64(10);
    let door_id = EntityId::from_u64(20);

    // Left-click pawn emits SelectPawnCmd.
    let select_cmd = translate_viewport_click(
        ViewportMouseButton::Left,
        Some(ViewportPick {
            entity_id: pawn_id,
            kind: PickTargetKind::Pawn,
            distance: 15.0,
        }),
        None,
    )
    .expect("left-click on pawn must produce SelectPawnCmd");
    match select_cmd {
        CoreCommand::DispatchContract(env) => {
            assert_eq!(env.interface_id, SelectPawnCmd::INTERFACE_ID);
            let decoded = SelectPawnCmd::decode_contract(&env.payload).unwrap();
            assert_eq!(decoded.pawn, Some(pawn_id));
        }
        other => panic!("expected DispatchContract, got {other:?}"),
    }

    // Right-click door with no selected pawn produces None.
    assert!(
        translate_viewport_click(
            ViewportMouseButton::Right,
            Some(ViewportPick {
                entity_id: door_id,
                kind: PickTargetKind::Door,
                distance: 18.0,
            }),
            None,
        )
        .is_none()
    );

    // Right-click door with selected pawn emits OrderDoorToggleCmd.
    let order_cmd = translate_viewport_click(
        ViewportMouseButton::Right,
        Some(ViewportPick {
            entity_id: door_id,
            kind: PickTargetKind::Door,
            distance: 18.0,
        }),
        Some(pawn_id),
    )
    .expect("right-click on door with selected pawn must produce OrderDoorToggleCmd");
    match order_cmd {
        CoreCommand::DispatchContract(env) => {
            assert_eq!(env.interface_id, OrderDoorToggleCmd::INTERFACE_ID);
            let decoded = OrderDoorToggleCmd::decode_contract(&env.payload).unwrap();
            assert_eq!(decoded.pawn_id, pawn_id);
            assert_eq!(decoded.door_id, door_id);
            assert_eq!(decoded.desired_state, None);
        }
        other => panic!("expected DispatchContract, got {other:?}"),
    }

    // Verify DoorsSummarySnapshot helper consistency.
    let snap = DoorsSummarySnapshot {
        total_doors: 1,
        open_doors: 0,
        closed_doors: 1,
        pending_orders: 0,
        zones_revealed: 0,
        doors: vec![DoorRecordSnapshot {
            door_id,
            label: "Exit".into(),
            pos: VoxelPos::new(21, 5, 2),
            height_voxels: 3,
            state: DoorState::Closed,
            occludes_fog: true,
            linked_reveal_zone: None,
            exterior_revealed: false,
            pending_order_pawn: None,
            pending_desired_state: None,
        }],
    };
    assert!(snap.is_door_closed(door_id));
}

#[test]
fn foreground_plus_z_vehicle_is_strictly_click_through_for_pawn_and_door() {
    let cam = Camera {
        position: Vec3f::new(11.0, 9.0, 32.0),
        target: Vec3f::new(11.0, 9.0, 2.0),
        up: Vec3f::Y,
        fov_y_degrees: 36.0,
        near: 0.3,
        far: 180.0,
    };
    let mut consumer = RenderDeltaConsumer::new(24);
    let pawn_id = EntityId::from_u64(101);
    let vehicle_id = EntityId::from_u64(202);
    let door_id = EntityId::from_u64(303);

    // Place a pawn on the 0-plane (z=2.0) and a foreground +Z vehicle directly in front
    // along the camera ray (z=9.0), even with TAG_ACTOR_PAWN defensively present alongside
    // TAG_FOREGROUND_TRANSIT.
    let mut delta = RenderDelta::new(1);
    delta.spawned_renderables.push(RenderableSpawn {
        entity: pawn_id,
        element_id: "slice_movement:runner_pawn".into(),
        active_element_id: "slice_movement:runner_pawn".into(),
        tags: vec![TAG_ACTOR_PAWN.into()],
        transform: Transform::from_xyz(11.0, 8.2, 2.0),
        mesh: None,
    });
    delta.spawned_renderables.push(RenderableSpawn {
        entity: vehicle_id,
        element_id: "slice_foreground_transit:ambient_spinner".into(),
        active_element_id: "slice_foreground_transit:ambient_spinner".into(),
        tags: vec![TAG_FOREGROUND_TRANSIT.into(), TAG_ACTOR_PAWN.into()],
        transform: Transform::from_xyz(11.0, 8.2, 9.0),
        mesh: None,
    });
    consumer.consume(delta);

    assert!(is_foreground_click_through(
        &consumer.renderable(vehicle_id).unwrap().tags
    ));
    assert!(!is_foreground_click_through(
        &consumer.renderable(pawn_id).unwrap().tags
    ));

    // Left-click directly through the +Z foreground vehicle must pick the 0-plane pawn.
    let pawn_pick =
        pick_viewport_entity(&cam, (1280.0, 720.0), (640.0, 360.0), &consumer, None, 1.0)
            .expect("must pick 0-plane pawn behind +Z vehicle");
    assert_eq!(pawn_pick.entity_id, pawn_id);
    assert_eq!(pawn_pick.kind, PickTargetKind::Pawn);

    // Right-click directly through the +Z foreground vehicle onto a 0-plane door must pick the door.
    let mut door_only_consumer = RenderDeltaConsumer::new(24);
    let mut veh_delta = RenderDelta::new(2);
    veh_delta.spawned_renderables.push(RenderableSpawn {
        entity: vehicle_id,
        element_id: "slice_foreground_transit:gang_truck".into(),
        active_element_id: "slice_foreground_transit:gang_truck".into(),
        tags: vec![TAG_FOREGROUND_TRANSIT.into()],
        transform: Transform::from_xyz(11.0, 8.2, 8.0),
        mesh: None,
    });
    door_only_consumer.consume(veh_delta);

    let doors = DoorsSummarySnapshot {
        total_doors: 1,
        open_doors: 0,
        closed_doors: 1,
        pending_orders: 0,
        zones_revealed: 0,
        doors: vec![DoorRecordSnapshot {
            door_id,
            label: "Curb Exit".into(),
            pos: VoxelPos::new(11, 8, 2),
            height_voxels: 3,
            state: DoorState::Closed,
            occludes_fog: true,
            linked_reveal_zone: None,
            exterior_revealed: false,
            pending_order_pawn: None,
            pending_desired_state: None,
        }],
    };
    let door_pick = pick_viewport_entity(
        &cam,
        (1280.0, 720.0),
        (640.0, 360.0),
        &door_only_consumer,
        Some(&doors),
        1.0,
    )
    .expect("must pick 0-plane door behind +Z vehicle");
    assert_eq!(door_pick.entity_id, door_id);
    assert_eq!(door_pick.kind, PickTargetKind::Door);
    assert!(
        translate_viewport_click(ViewportMouseButton::Right, Some(door_pick), Some(pawn_id))
            .is_some()
    );
}
