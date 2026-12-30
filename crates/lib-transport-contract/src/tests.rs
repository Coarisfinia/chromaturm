use chromaturm_slice_sdk::{EntityId, SchemaTyped, SliceContractCommand, SliceContractEvent, Vec3};

use crate::{
    CargoClass, MovementStatusSnapshot, RegisterTransportShaftCmd, RemoveTransportShaftCmd,
    SetPawnCargoCmd, SetShaftPowerCmd, TransportNetworkSnapshot, TransportRejectReason,
    TransportRejectedEvent, TransportShaftDesc, TransportShaftKind, VerticalTravelMode,
};

#[test]
fn contract_commands_and_snapshots_roundtrip_cleanly() {
    let reg = RegisterTransportShaftCmd {
        shaft_id: 7,
        kind: TransportShaftKind::PneumaticTube,
        x: 10,
        z: -1,
        min_y: 1,
        max_y: 16,
        powered: true,
    };
    assert_eq!(
        RegisterTransportShaftCmd::decode_contract(&reg.encode_contract()).unwrap(),
        reg
    );

    let pwr = SetShaftPowerCmd {
        shaft_id: 7,
        powered: false,
    };
    assert_eq!(
        SetShaftPowerCmd::decode_contract(&pwr.encode_contract()).unwrap(),
        pwr
    );

    let rem = RemoveTransportShaftCmd { shaft_id: 7 };
    assert_eq!(
        RemoveTransportShaftCmd::decode_contract(&rem.encode_contract()).unwrap(),
        rem
    );

    let cargo = SetPawnCargoCmd {
        entity: EntityId::new(4, 1),
        cargo: CargoClass::HeavyFreight,
    };
    assert_eq!(
        SetPawnCargoCmd::decode_contract(&cargo.encode_contract()).unwrap(),
        cargo
    );

    let rej = TransportRejectedEvent {
        entity: EntityId::new(4, 1),
        shaft_id: 7,
        kind: TransportShaftKind::PneumaticTube,
        reason: TransportRejectReason::OversizedHeavyCargo,
    };
    assert_eq!(
        TransportRejectedEvent::decode_contract(&rej.encode_contract()).unwrap(),
        rej
    );

    let net = TransportNetworkSnapshot {
        shafts: vec![
            TransportShaftDesc {
                shaft_id: 1,
                kind: TransportShaftKind::MagRail,
                x: 6,
                z: -1,
                min_y: 1,
                max_y: 15,
                powered: true,
                capacity: 1,
                active_riders: 0,
            },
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
    assert_eq!(
        TransportNetworkSnapshot::decode(&net.encode()).unwrap(),
        net
    );

    // Light cargo prefers fastest shaft (PneumaticTube > MagRail > FreightLift).
    let (best_light, speed_light) = net
        .best_shaft_for(
            Vec3::new(6.0, 5.0, 3.0),
            Vec3::new(6.0, 15.0, 3.0),
            CargoClass::Light,
        )
        .unwrap();
    assert_eq!(best_light.kind, TransportShaftKind::PneumaticTube);
    assert!(speed_light > 3.0);

    // HeavyFreight routes exclusively to FreightLift.
    let (best_heavy, _) = net
        .best_shaft_for(
            Vec3::new(10.0, 5.0, 3.0),
            Vec3::new(10.0, 15.0, 3.0),
            CargoClass::HeavyFreight,
        )
        .unwrap();
    assert_eq!(best_heavy.kind, TransportShaftKind::FreightLift);

    let status = MovementStatusSnapshot {
        mode: VerticalTravelMode::MagRailEmergencySlide,
        active_shaft_id: Some(1),
        last_vertical_speed: 0.95,
        climb_capable: true,
        cargo: CargoClass::Light,
    };
    assert_eq!(
        MovementStatusSnapshot::decode(&status.encode()).unwrap(),
        status
    );
}
