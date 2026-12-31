use chromaturm_slice_sdk::{
    CodecError, EntityId, SchemaTyped, SliceContractCommand, SliceContractEvent, VoxelPos,
};

use crate::{
    AdjustFactionOpinionCmd, BaseHydratedEvent, BaseHydrationState, BasePerimeterBounds,
    BoundaryDirection, BreakoutCompletedEvent, BreakoutCutFreeCmd, BreakoutState,
    DemoteNpcToAbstractSimCmd, FactionBaseId, FactionBaseSnapshot, FactionId, FactionKind,
    FactionOpinionChangedEvent, FactionRecordSnapshot, FactionsSummarySnapshot,
    NpcBoundaryCrossedEvent, NpcSimTier, PromoteNpcToFullSimCmd, RaidDispatchedEvent, RaidDoctrine,
    RegisterFactionBaseCmd, RegisterFactionCmd, RequestBaseHydrationCmd, TriggerRaidCheckCmd,
};

#[test]
fn raid_doctrine_thresholds_match_spec() {
    assert_eq!(RaidDoctrine::from_opinion(25), RaidDoctrine::Peaceful);
    assert_eq!(RaidDoctrine::from_opinion(0), RaidDoctrine::Peaceful);
    assert_eq!(
        RaidDoctrine::from_opinion(-1),
        RaidDoctrine::NonLethalStunBonkLootCapture
    );
    assert_eq!(
        RaidDoctrine::from_opinion(-49),
        RaidDoctrine::NonLethalStunBonkLootCapture
    );
    assert!(!RaidDoctrine::NonLethalStunBonkLootCapture.allows_lethal_weapons());
    assert_eq!(
        RaidDoctrine::from_opinion(-50),
        RaidDoctrine::LethalBladesFirearms
    );
    assert!(RaidDoctrine::LethalBladesFirearms.allows_lethal_weapons());
}

#[test]
fn summary_snapshot_roundtrips_and_rejects_malformed_bytes() {
    let snap = FactionsSummarySnapshot {
        breakout_state: BreakoutState::Free,
        elbow_blade_holder: Some(EntityId::from_u64(42)),
        elbow_blade_durability: 1,
        elbow_blade_max_durability: 2,
        total_raids_dispatched: 3,
        fallback_ecology_raids: 1,
        abstract_async_ticks: 19,
        full_fidelity_npc_count: 5,
        abstract_npc_count: 4,
        factions: vec![FactionRecordSnapshot {
            id: FactionId::new(100),
            name: "Neon Jackals".into(),
            kind: FactionKind::Gang,
            opinion: -25,
            doctrine: RaidDoctrine::NonLethalStunBonkLootCapture,
            active_raid_count: 1,
            base_id: Some(FactionBaseId::new(500)),
        }],
        bases: vec![FactionBaseSnapshot {
            id: FactionBaseId::new(500),
            faction_id: FactionId::new(100),
            bounds: BasePerimeterBounds::new(
                VoxelPos::new(40, 0, 0),
                VoxelPos::new(60, 10, 5),
                VoxelPos::new(40, 5, 2),
            ),
            hydration_state: BaseHydrationState::HaloPreGenerated,
            garrison_ids: vec![EntityId::from_u64(701), EntityId::from_u64(702)],
            supplies: 80,
            morale: 75,
            raid_readiness: 65,
        }],
    };

    let bytes = snap.encode();
    let decoded = FactionsSummarySnapshot::decode(&bytes).expect("decode");
    assert_eq!(decoded, snap);

    assert!(matches!(
        FactionsSummarySnapshot::decode(&bytes[..bytes.len() - 1]),
        Err(CodecError::UnexpectedEof)
    ));
    let mut extra = bytes.clone();
    extra.push(0xAA);
    assert!(matches!(
        FactionsSummarySnapshot::decode(&extra),
        Err(CodecError::TrailingBytes)
    ));
}

#[test]
fn all_commands_and_events_roundtrip_cleanly() {
    let reg_f = RegisterFactionCmd {
        faction_id: FactionId::new(1),
        name: "Chrome Razors".into(),
        kind: FactionKind::Gang,
        initial_opinion: 0,
        base_id: Some(FactionBaseId::new(10)),
    };
    assert_eq!(
        RegisterFactionCmd::decode_contract(&reg_f.encode_contract()).unwrap(),
        reg_f
    );

    let reg_b = RegisterFactionBaseCmd {
        base_id: FactionBaseId::new(10),
        faction_id: FactionId::new(1),
        bounds: BasePerimeterBounds::new(
            VoxelPos::new(34, 4, 0),
            VoxelPos::new(48, 12, 5),
            VoxelPos::new(34, 5, 2),
        ),
        initial_hydration: BaseHydrationState::AbstractDormant,
        garrison_ids: vec![EntityId::from_u64(11), EntityId::from_u64(12)],
        supplies: 100,
        morale: 85,
        raid_readiness: 40,
    };
    assert_eq!(
        RegisterFactionBaseCmd::decode_contract(&reg_b.encode_contract()).unwrap(),
        reg_b
    );

    let adj = AdjustFactionOpinionCmd {
        faction_id: FactionId::new(1),
        delta: -25,
        actor_id: Some(EntityId::from_u64(7)),
        reason: "Ambushed sleeping thugs".into(),
    };
    assert_eq!(
        AdjustFactionOpinionCmd::decode_contract(&adj.encode_contract()).unwrap(),
        adj
    );

    let trig = TriggerRaidCheckCmd {
        target_pos: VoxelPos::new(10, 5, 2),
        force_dispatch: true,
    };
    assert_eq!(
        TriggerRaidCheckCmd::decode_contract(&trig.encode_contract()).unwrap(),
        trig
    );

    let brk = BreakoutCutFreeCmd {
        actor_id: EntityId::from_u64(3),
    };
    assert_eq!(
        BreakoutCutFreeCmd::decode_contract(&brk.encode_contract()).unwrap(),
        brk
    );

    let hyd = RequestBaseHydrationCmd {
        base_id: FactionBaseId::new(10),
        target_state: BaseHydrationState::FullyHydrated,
    };
    assert_eq!(
        RequestBaseHydrationCmd::decode_contract(&hyd.encode_contract()).unwrap(),
        hyd
    );

    let prom = PromoteNpcToFullSimCmd {
        entity_id: EntityId::from_u64(11),
        faction_id: Some(FactionId::new(1)),
        world_pos: VoxelPos::new(28, 5, 2),
    };
    assert_eq!(
        PromoteNpcToFullSimCmd::decode_contract(&prom.encode_contract()).unwrap(),
        prom
    );

    let dem = DemoteNpcToAbstractSimCmd {
        entity_id: EntityId::from_u64(11),
        base_id: FactionBaseId::new(10),
    };
    assert_eq!(
        DemoteNpcToAbstractSimCmd::decode_contract(&dem.encode_contract()).unwrap(),
        dem
    );

    let ev_op = FactionOpinionChangedEvent {
        faction_id: FactionId::new(1),
        previous_opinion: 0,
        new_opinion: -25,
        previous_doctrine: RaidDoctrine::Peaceful,
        new_doctrine: RaidDoctrine::NonLethalStunBonkLootCapture,
        actor_id: Some(EntityId::from_u64(7)),
    };
    assert_eq!(
        FactionOpinionChangedEvent::decode_contract(&ev_op.encode_contract()).unwrap(),
        ev_op
    );

    let ev_raid = RaidDispatchedEvent {
        raid_id: 9,
        faction_id: FactionId::new(1),
        faction_kind: FactionKind::Gang,
        doctrine: RaidDoctrine::NonLethalStunBonkLootCapture,
        origin_base_id: Some(FactionBaseId::new(10)),
        target_pos: VoxelPos::new(10, 5, 2),
        raider_entity_ids: vec![EntityId::from_u64(11)],
        is_fallback_ecology: false,
    };
    assert_eq!(
        RaidDispatchedEvent::decode_contract(&ev_raid.encode_contract()).unwrap(),
        ev_raid
    );

    let ev_brk = BreakoutCompletedEvent {
        actor_id: EntityId::from_u64(3),
        freed_pawn_ids: vec![EntityId::from_u64(3), EntityId::from_u64(4)],
        remaining_blade_durability: 1,
    };
    assert_eq!(
        BreakoutCompletedEvent::decode_contract(&ev_brk.encode_contract()).unwrap(),
        ev_brk
    );

    let ev_hyd = BaseHydratedEvent {
        base_id: FactionBaseId::new(10),
        faction_id: FactionId::new(1),
        previous_state: BaseHydrationState::AbstractDormant,
        new_state: BaseHydrationState::FullyHydrated,
        materialized_garrison_count: 2,
        supplies: 100,
        morale: 85,
    };
    assert_eq!(
        BaseHydratedEvent::decode_contract(&ev_hyd.encode_contract()).unwrap(),
        ev_hyd
    );

    let ev_bnd = NpcBoundaryCrossedEvent {
        entity_id: EntityId::from_u64(11),
        direction: BoundaryDirection::PromoteToFull,
        previous_tier: NpcSimTier::AbstractAsync,
        new_tier: NpcSimTier::FullFidelity,
        base_id: Some(FactionBaseId::new(10)),
    };
    assert_eq!(
        NpcBoundaryCrossedEvent::decode_contract(&ev_bnd.encode_contract()).unwrap(),
        ev_bnd
    );
}
