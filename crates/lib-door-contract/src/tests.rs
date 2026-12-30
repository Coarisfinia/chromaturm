use chromaturm_slice_sdk::{
    EntityId, SchemaTyped, SliceContractCommand, SliceContractEvent, VoxelPos,
};

use crate::{
    DoorRecordSnapshot, DoorState, DoorStateChangedEvent, DoorsSummarySnapshot, OrderDoorToggleCmd,
    RegisterDoorCmd, RevealZoneBounds,
};

#[test]
fn register_door_cmd_roundtrips_binary_codec() {
    let cmd = RegisterDoorCmd {
        door_id: EntityId::from_u64(42),
        label: "Street Exit Bulkhead".into(),
        pos: VoxelPos::new(21, 5, 2),
        height_voxels: 3,
        initial_state: DoorState::Closed,
        occludes_fog: true,
        linked_reveal_zone: Some(RevealZoneBounds::new(
            VoxelPos::new(22, 4, 0),
            VoxelPos::new(35, 12, 5),
        )),
        closed_material: 40,
    };
    let encoded = cmd.encode_contract();
    let decoded = RegisterDoorCmd::decode_contract(&encoded).expect("decode RegisterDoorCmd");
    assert_eq!(decoded, cmd);
}

#[test]
fn order_door_toggle_and_event_roundtrip_binary_codec() {
    let cmd = OrderDoorToggleCmd::open(EntityId::from_u64(7), EntityId::from_u64(42));
    let decoded_cmd =
        OrderDoorToggleCmd::decode_contract(&cmd.encode_contract()).expect("decode order");
    assert_eq!(decoded_cmd, cmd);

    let ev = DoorStateChangedEvent {
        door_id: EntityId::from_u64(42),
        pawn_id: Some(EntityId::from_u64(7)),
        pos: VoxelPos::new(21, 5, 2),
        previous_state: DoorState::Closed,
        new_state: DoorState::Open,
        revealed_fog_zone: true,
    };
    let decoded_ev =
        DoorStateChangedEvent::decode_contract(&ev.encode_contract()).expect("decode event");
    assert_eq!(decoded_ev, ev);
}

#[test]
fn doors_summary_snapshot_roundtrips_and_queries() {
    let door_id = EntityId::from_u64(99);
    let snap = DoorsSummarySnapshot {
        total_doors: 1,
        open_doors: 0,
        closed_doors: 1,
        pending_orders: 1,
        zones_revealed: 0,
        doors: vec![DoorRecordSnapshot {
            door_id,
            label: "Exit Door".into(),
            pos: VoxelPos::new(21, 5, 2),
            height_voxels: 3,
            state: DoorState::Closed,
            occludes_fog: true,
            linked_reveal_zone: Some(RevealZoneBounds::new(
                VoxelPos::new(22, 4, 0),
                VoxelPos::new(35, 12, 5),
            )),
            exterior_revealed: false,
            pending_order_pawn: Some(EntityId::from_u64(11)),
            pending_desired_state: Some(DoorState::Open),
        }],
    };
    let bytes = snap.encode();
    let decoded = DoorsSummarySnapshot::decode(&bytes).expect("decode DoorsSummarySnapshot");
    assert_eq!(decoded, snap);
    assert!(decoded.is_door_closed(door_id));
    assert!(!decoded.is_door_open(door_id));
}

#[test]
fn invalid_zone_bounds_and_discriminants_are_rejected() {
    assert!(DoorState::from_u8(9).is_err());
    let bad_bounds = RevealZoneBounds::new(VoxelPos::new(10, 0, 0), VoxelPos::new(5, 0, 0));
    assert!(!bad_bounds.is_valid());
    let mut raw = Vec::new();
    bad_bounds.encode_into(&mut raw);
    let mut cursor = 0;
    assert!(RevealZoneBounds::decode_from(&raw, &mut cursor).is_err());
}
