use super::*;
use crate::bus::ModifyNeedCmd;
use crate::bus::{
    CoreCommand, ItemDispensedEvent, SetExpressionCmd, SetVoxelCmd, SparkEffectEvent,
};
use crate::types::{ExpressionId, NeedKind};

#[test]
fn host_and_guest_wire_messages_roundtrip_losslessly() {
    let on_tick = HostToGuest::OnTick {
        state_snapshot: Snapshot::new(2, vec![1, 2, 3, 4]),
        tick: 42,
        events: vec![
            CoreEvent::TickStarted(42),
            CoreEvent::ItemDispensed(ItemDispensedEvent {
                dispenser: EntityId::new(1, 2),
                recipient: EntityId::new(3, 4),
                item_element_id: "slice_faulty_vending:synth_noodles".into(),
                position: Vec3::new(1.5, 2.0, -3.25),
            }),
            CoreEvent::contract_command(&ModifyNeedCmd {
                entity: EntityId::new(3, 4),
                need: NeedKind::Mood,
                delta: -20.0,
            }),
        ],
    };
    assert_eq!(HostToGuest::decode(&on_tick.encode()).unwrap(), on_tick);

    let mut output = TickOutput::new();
    output.push_command(CoreCommand::SetVoxel(SetVoxelCmd {
        pos: VoxelPos::new(4, 5, 6),
        material: 3,
    }));
    output.push_command(CoreCommand::SetExpression(SetExpressionCmd::new(
        EntityId::new(3, 4),
        ExpressionId::Annoyed,
        80,
        4,
        "slice-faulty-vending",
    )));
    output.push_event(CoreEvent::SparkEffect(SparkEffectEvent {
        position: Vec3::new(1.0, 2.0, 3.0),
        intensity: 0.9,
    }));
    let guest_resp = GuestToHost::OnTickResult {
        output,
        state_snapshot: Snapshot::new(2, vec![9, 8, 7]),
    };
    assert_eq!(
        GuestToHost::decode(&guest_resp.encode()).unwrap(),
        guest_resp
    );
}

#[test]
fn spatial_queries_and_projection_batches_preserve_order_and_types() {
    let c = crate::ChunkCoord::new(-1, 4, 0);
    let id = EntityId::new(1, 2);
    let k = TypedKeyHeader::new("owner", 12, 34);
    for req in [
        WorldQueryRequest::EntityMetadata(id),
        WorldQueryRequest::ElementMetadata("example:cloud".into()),
        WorldQueryRequest::NamingPool("storm".into()),
        WorldQueryRequest::Chunks(vec![c, c]),
        WorldQueryRequest::Version(c),
        WorldQueryRequest::Tagged(Vec3::ONE, 5., "tag".into()),
        WorldQueryRequest::Los(Vec3::ZERO, Vec3::ONE),
        WorldQueryRequest::Fov(Vec3::ZERO, Vec3::ONE, 15., 0.75),
        WorldQueryRequest::Positions(vec![id], true),
    ] {
        let msg = GuestToHost::QueryRequest(req);
        assert_eq!(GuestToHost::decode(&msg.encode()).unwrap(), msg);
    }
    for msg in [
        GuestToHost::StoreRequest(StoreWireRequest::Publish(vec![(k.clone(), vec![1, 2])])),
        GuestToHost::StoreRequest(StoreWireRequest::Projections(vec![k])),
    ] {
        assert_eq!(GuestToHost::decode(&msg.encode()).unwrap(), msg);
    }
    for msg in [
        HostToGuest::QueryResponse(WorldQueryResponse::ElementMetadata(
            crate::ElementMetadata {
                naming_pool: Some("storm".into()),
                tags: vec!["cloud".into()],
            },
        )),
        HostToGuest::QueryResponse(WorldQueryResponse::NamingPool(Some(crate::NamingPool {
            roots: vec!["Bolt".into()],
            ..Default::default()
        }))),
        HostToGuest::QueryResponse(WorldQueryResponse::Version(u64::MAX)),
        HostToGuest::QueryResponse(WorldQueryResponse::Positions(vec![(id, Vec3::ONE)])),
        HostToGuest::StoreResponse(StoreWireResponse::Projections(vec![
            None,
            Some(vec![0, 1]),
            Some(vec![]),
        ])),
    ] {
        assert_eq!(HostToGuest::decode(&msg.encode()).unwrap(), msg);
    }
}
