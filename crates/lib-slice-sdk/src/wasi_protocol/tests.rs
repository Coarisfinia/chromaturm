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
