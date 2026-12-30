use chromaturm_core::{CoreCommand, EntityId, SliceContractCommand, VoxelPos};
use lib_door_contract::{DoorRecordSnapshot, DoorState, DoorsSummarySnapshot, OrderDoorToggleCmd};
use lib_ui_contract::SelectPawnCmd;

use crate::renderer::Camera;
use crate::renderer::math::Vec3f;

use super::{
    Aabb, PickCandidate, PickTargetKind, ViewportMouseButton, ViewportPick, pick_closest_candidate,
    screen_to_world_ray, translate_viewport_click,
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
