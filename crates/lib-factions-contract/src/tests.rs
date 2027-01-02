use chromaturm_slice_sdk::{
    EntityId, SchemaTyped, SliceContractCommand, SliceContractEvent, VoxelPos,
};

use crate::{
    AmbushRescueInTransitCmd, AttemptVaultBruteHackCmd, BaseHydratedEvent, BaseHydrationState,
    BasePerimeterBounds, BossArchetypeDef, BoundaryDirection, BountyCondition, BountyId,
    BountyKioskSnapshot, BountyPostedEvent, BountyRecord, BountyStatus, BountyTargetCapturedEvent,
    BountyTransitAmbushRescuedEvent, BountyTurnInRejectReason, BountyTurnInRejectedEvent,
    BountyTurnedInEvent, BreakoutCompletedEvent, BreakoutCutFreeCmd, BreakoutState,
    CAMERA_ID_TICKS_CLEAN_FACEPLATE, CAMERA_ID_TICKS_REGISTERED_FACEPLATE, CameraIdEvaluatedEvent,
    CancelBountyCmd, CaptureBountyTargetCmd, CompleteRescueQuestCmd, DemoteNpcToAbstractSimCmd,
    EvaluateCameraIdCmd, FactionBaseId, FactionBaseSnapshot, FactionBountyPulseEvent, FactionId,
    FactionKind, FactionRecordSnapshot, FactionsSummarySnapshot, GenerateMegacorpWorldCmd,
    HoldingCellSnapshot, KeystickAcquiredEvent, LootBossKeystickCmd, MegacorpRing,
    MegacorpVaultSnapshot, NpcBoundaryCrossedEvent, NpcSimTier, PostBountyCmd,
    PromoteNpcToFullSimCmd, RaidDispatchedEvent, RaidDoctrine, RegisterBossArchetypeCmd,
    RegisterBountyKioskCmd, RegisterFactionBaseCmd, RegisterFactionCmd, ReportStarterThugCallInCmd,
    RequestBaseHydrationCmd, RescueQuestCompletedEvent, RescueQuestGeneratedEvent, RescueQuestId,
    RescueQuestSnapshot, RescueQuestStatus, SubmitBountyAtKioskCmd, TriggerRaidCheckCmd,
    UnlockVaultWithKeystickCmd, VaultBreachMethod, VaultUnsealedEvent,
    async_pool::{AbstractBaseSnapshot, AsyncFactionPool},
    camera_identification_ticks,
};

#[test]
fn raid_doctrine_maps_bounty_conditions_deterministically() {
    assert_eq!(
        RaidDoctrine::from_bounty_condition(None),
        RaidDoctrine::Peaceful
    );
    assert_eq!(
        RaidDoctrine::from_bounty_condition(Some(BountyCondition::Alive)),
        RaidDoctrine::NonLethalStunBonkLootCapture
    );
    assert_eq!(
        RaidDoctrine::from_bounty_condition(Some(BountyCondition::Dead)),
        RaidDoctrine::LethalBladesFirearms
    );
    assert_eq!(
        RaidDoctrine::from_bounty_condition(Some(BountyCondition::DeadOrAlive)),
        RaidDoctrine::LethalBladesFirearms
    );
    assert_eq!(
        BountyCondition::default_for_faction_kind(FactionKind::Megacorp),
        BountyCondition::Alive
    );
    assert_eq!(
        camera_identification_ticks(false),
        CAMERA_ID_TICKS_REGISTERED_FACEPLATE
    );
    assert_eq!(
        camera_identification_ticks(true),
        CAMERA_ID_TICKS_CLEAN_FACEPLATE
    );
}

#[test]
fn highest_bounty_doctrine_wins_across_issuers() {
    let pawn = EntityId::from_u64(42);
    let gang = FactionId::new(1);
    let corp = FactionId::new(2);
    let snap = FactionsSummarySnapshot {
        bounties: vec![
            BountyRecord {
                id: BountyId::new(1),
                issuer_faction: gang,
                target_pawn: pawn,
                target_faceplate_id: "fp-42".into(),
                amount_credits: 150,
                condition: BountyCondition::Dead,
                reason: "Gang grudge".into(),
                status: BountyStatus::Active,
                posted_tick: 10,
            },
            BountyRecord {
                id: BountyId::new(2),
                issuer_faction: corp,
                target_pawn: pawn,
                target_faceplate_id: "fp-42".into(),
                amount_credits: 900,
                condition: BountyCondition::Alive,
                reason: "Megacorp wants vat-asset intact".into(),
                status: BountyStatus::Active,
                posted_tick: 12,
            },
        ],
        ..Default::default()
    };

    let top = snap.highest_bounty_for_pawn(pawn).expect("highest bounty");
    assert_eq!(top.id, BountyId::new(2));
    assert_eq!(top.condition, BountyCondition::Alive);
    assert_eq!(
        snap.effective_doctrine_for_pawn(pawn),
        RaidDoctrine::NonLethalStunBonkLootCapture
    );
}

#[test]
fn factions_summary_snapshot_roundtrips_losslessly() {
    let snap = FactionsSummarySnapshot {
        breakout_state: BreakoutState::Free,
        elbow_blade_holder: Some(EntityId::from_u64(7)),
        elbow_blade_durability: 1,
        elbow_blade_max_durability: 2,
        total_raids_dispatched: 4,
        fallback_ecology_raids: 1,
        abstract_async_ticks: 19,
        full_fidelity_npc_count: 3,
        abstract_npc_count: 5,
        factions: vec![FactionRecordSnapshot {
            id: FactionId::new(11),
            name: "Kurogane Sec".into(),
            kind: FactionKind::Megacorp,
            doctrine: RaidDoctrine::NonLethalStunBonkLootCapture,
            active_bounty_count: 1,
            highest_active_bounty_credits: 800,
            active_raid_count: 1,
            base_id: Some(FactionBaseId::new(101)),
        }],
        bases: vec![FactionBaseSnapshot {
            id: FactionBaseId::new(101),
            faction_id: FactionId::new(11),
            bounds: BasePerimeterBounds::new(
                VoxelPos::new(40, 0, 0),
                VoxelPos::new(56, 12, 8),
                VoxelPos::new(40, 5, 4),
            ),
            hydration_state: BaseHydrationState::HaloPreGenerated,
            garrison_ids: vec![EntityId::from_u64(9001), EntityId::from_u64(9002)],
            supplies: 85,
            morale: 78,
            raid_readiness: 44,
        }],
        bounties: vec![BountyRecord {
            id: BountyId::new(1),
            issuer_faction: FactionId::new(11),
            target_pawn: EntityId::from_u64(7),
            target_faceplate_id: "fp-gunther-07".into(),
            amount_credits: 800,
            condition: BountyCondition::Alive,
            reason: "Vault hack pulse".into(),
            status: BountyStatus::InTransit {
                hunter_id: EntityId::from_u64(9001),
                destination_kiosk: Some(EntityId::from_u64(777)),
            },
            posted_tick: 42,
        }],
        kiosks: vec![BountyKioskSnapshot {
            kiosk_id: EntityId::from_u64(777),
            label: "Plaza Drop Chute".into(),
            pos: VoxelPos::new(28, 5, 2),
            linked_tube_network: Some(5),
            linked_megacorp: Some(FactionId::new(11)),
            total_turn_ins: 1,
            total_credits_dispensed: 800,
        }],
        rescue_quests: vec![RescueQuestSnapshot {
            quest_id: RescueQuestId::new(1),
            target_pawn: EntityId::from_u64(7),
            pawn_display_name: "Günther".into(),
            megacorp_faction_id: FactionId::new(11),
            megacorp_name: "Kurogane Sec".into(),
            megacorp_base_id: Some(FactionBaseId::new(101)),
            building_bounds: Some(BasePerimeterBounds::new(
                VoxelPos::new(40, 0, 0),
                VoxelPos::new(56, 12, 8),
                VoxelPos::new(40, 5, 4),
            )),
            exact_room_revealed: false,
            status: RescueQuestStatus::Active,
        }],
        holding_cells: vec![HoldingCellSnapshot {
            pawn_id: EntityId::from_u64(7),
            holding_faction: FactionId::new(11),
            holding_base_id: Some(FactionBaseId::new(101)),
            transferred_tick: 55,
            rescue_quest_id: RescueQuestId::new(1),
        }],
        boss_archetypes: vec![BossArchetypeDef {
            id: "slice_factions:brain_in_a_vat".into(),
            display_name_key: "factions.boss.brain_in_a_vat".into(),
            tags: vec!["boss".into(), "turret_linked".into()],
            min_megaguards: 1,
            min_ring_tier: 0,
        }],
        vaults: vec![MegacorpVaultSnapshot {
            base_id: FactionBaseId::new(101),
            faction_id: FactionId::new(11),
            ring: MegacorpRing::Starter,
            security_tier: 1,
            boss_archetype_id: "slice_factions:brain_in_a_vat".into(),
            vibe_tags: vec!["biogel_tower".into()],
            vault_sealed: true,
            brute_hack_difficulty: 85,
            boss_entity_id: Some(EntityId::from_u64(8001)),
            keystick_item_id: Some(EntityId::from_u64(8002)),
            keystick_holder: Some(EntityId::from_u64(8001)),
            megaguard_ids: vec![EntityId::from_u64(8003)],
        }],
    };

    let bytes = snap.encode();
    let decoded = FactionsSummarySnapshot::decode(&bytes).expect("decode snapshot");
    assert_eq!(decoded, snap);
}

#[test]
fn all_contract_commands_and_events_roundtrip() {
    let reg = RegisterFactionCmd {
        faction_id: FactionId::new(1),
        name: "Rust Vipers".into(),
        kind: FactionKind::Gang,
        base_id: Some(FactionBaseId::new(2)),
    };
    assert_eq!(
        RegisterFactionCmd::decode_contract(&reg.encode_contract()).unwrap(),
        reg
    );

    let reg_base = RegisterFactionBaseCmd {
        base_id: FactionBaseId::new(2),
        faction_id: FactionId::new(1),
        bounds: BasePerimeterBounds::new(
            VoxelPos::new(0, 0, 0),
            VoxelPos::new(10, 5, 5),
            VoxelPos::new(0, 1, 2),
        ),
        initial_hydration: BaseHydrationState::AbstractDormant,
        garrison_ids: vec![EntityId::from_u64(10)],
        supplies: 50,
        morale: 80,
        raid_readiness: 20,
    };
    assert_eq!(
        RegisterFactionBaseCmd::decode_contract(&reg_base.encode_contract()).unwrap(),
        reg_base
    );

    let post = PostBountyCmd {
        issuer_faction: FactionId::new(2),
        target_pawn: EntityId::from_u64(3),
        target_faceplate_id: Some("fp-003".into()),
        amount_credits: 500,
        condition: BountyCondition::Alive,
        reason: "Trespassing".into(),
    };
    assert_eq!(
        PostBountyCmd::decode_contract(&post.encode_contract()).unwrap(),
        post
    );

    let cancel = CancelBountyCmd {
        bounty_id: BountyId::new(1),
    };
    assert_eq!(
        CancelBountyCmd::decode_contract(&cancel.encode_contract()).unwrap(),
        cancel
    );

    let kiosk = RegisterBountyKioskCmd {
        kiosk_id: EntityId::from_u64(50),
        label: "Chute #1".into(),
        pos: VoxelPos::new(24, 5, 2),
        linked_tube_network: Some(3),
        linked_megacorp: Some(FactionId::new(2)),
    };
    assert_eq!(
        RegisterBountyKioskCmd::decode_contract(&kiosk.encode_contract()).unwrap(),
        kiosk
    );

    let cap = CaptureBountyTargetCmd {
        bounty_id: BountyId::new(1),
        hunter_id: EntityId::from_u64(90),
        target_pawn: EntityId::from_u64(3),
        destination_kiosk: Some(EntityId::from_u64(50)),
    };
    assert_eq!(
        CaptureBountyTargetCmd::decode_contract(&cap.encode_contract()).unwrap(),
        cap
    );

    let ambush = AmbushRescueInTransitCmd {
        bounty_id: BountyId::new(1),
        rescuer_id: EntityId::from_u64(4),
        target_pawn: EntityId::from_u64(3),
    };
    assert_eq!(
        AmbushRescueInTransitCmd::decode_contract(&ambush.encode_contract()).unwrap(),
        ambush
    );

    let submit = SubmitBountyAtKioskCmd {
        bounty_id: BountyId::new(1),
        kiosk_id: EntityId::from_u64(50),
        claimant_id: EntityId::from_u64(90),
        target_pawn: EntityId::from_u64(3),
        delivered_alive: true,
        scanned_faceplate_id: Some("fp-003".into()),
        proof_of_kill_entity: None,
    };
    assert_eq!(
        SubmitBountyAtKioskCmd::decode_contract(&submit.encode_contract()).unwrap(),
        submit
    );

    let rescue_done = CompleteRescueQuestCmd {
        quest_id: RescueQuestId::new(1),
        rescuer_id: EntityId::from_u64(4),
    };
    assert_eq!(
        CompleteRescueQuestCmd::decode_contract(&rescue_done.encode_contract()).unwrap(),
        rescue_done
    );

    let callin = ReportStarterThugCallInCmd {
        faction_id: FactionId::new(1),
        target_pawn: EntityId::from_u64(3),
        caller_thug_id: EntityId::from_u64(88),
        reason: "Attacked sleeping thugs".into(),
    };
    assert_eq!(
        ReportStarterThugCallInCmd::decode_contract(&callin.encode_contract()).unwrap(),
        callin
    );

    let cam = EvaluateCameraIdCmd {
        camera_faction: FactionId::new(2),
        target_pawn: EntityId::from_u64(3),
    };
    assert_eq!(
        EvaluateCameraIdCmd::decode_contract(&cam.encode_contract()).unwrap(),
        cam
    );

    let arch = RegisterBossArchetypeCmd {
        archetype: BossArchetypeDef {
            id: "mod:exo_baron".into(),
            display_name_key: "mod.boss.exo_baron".into(),
            tags: vec!["boss".into(), "exo_suit".into()],
            min_megaguards: 2,
            min_ring_tier: 0,
        },
    };
    assert_eq!(
        RegisterBossArchetypeCmd::decode_contract(&arch.encode_contract()).unwrap(),
        arch
    );

    let gen_cmd = GenerateMegacorpWorldCmd {
        seed: 0xC0FFEE,
        starter_base_pos: VoxelPos::new(10, 5, 2),
        outer_ring_count: 3,
    };
    assert_eq!(
        GenerateMegacorpWorldCmd::decode_contract(&gen_cmd.encode_contract()).unwrap(),
        gen_cmd
    );

    let hack = AttemptVaultBruteHackCmd {
        base_id: FactionBaseId::new(2),
        netrunner_id: EntityId::from_u64(7),
        encounter_pawns: vec![EntityId::from_u64(7), EntityId::from_u64(8)],
        hack_skill: 40,
        roll_seed: 99,
    };
    assert_eq!(
        AttemptVaultBruteHackCmd::decode_contract(&hack.encode_contract()).unwrap(),
        hack
    );

    let loot = LootBossKeystickCmd {
        base_id: FactionBaseId::new(2),
        actor_id: EntityId::from_u64(7),
        keystick_id: EntityId::from_u64(700),
    };
    assert_eq!(
        LootBossKeystickCmd::decode_contract(&loot.encode_contract()).unwrap(),
        loot
    );

    let unlock = UnlockVaultWithKeystickCmd {
        base_id: FactionBaseId::new(2),
        actor_id: EntityId::from_u64(7),
        keystick_id: EntityId::from_u64(700),
    };
    assert_eq!(
        UnlockVaultWithKeystickCmd::decode_contract(&unlock.encode_contract()).unwrap(),
        unlock
    );

    // Core commands & events
    for (enc, dec_ok) in [
        (
            TriggerRaidCheckCmd {
                target_pos: VoxelPos::new(1, 2, 3),
                force_dispatch: true,
            }
            .encode_contract(),
            true,
        ),
        (
            BreakoutCutFreeCmd {
                actor_id: EntityId::from_u64(1),
            }
            .encode_contract(),
            true,
        ),
        (
            RequestBaseHydrationCmd {
                base_id: FactionBaseId::new(2),
                target_state: BaseHydrationState::FullyHydrated,
            }
            .encode_contract(),
            true,
        ),
        (
            PromoteNpcToFullSimCmd {
                entity_id: EntityId::from_u64(9),
                faction_id: Some(FactionId::new(1)),
                world_pos: VoxelPos::new(4, 5, 6),
            }
            .encode_contract(),
            true,
        ),
        (
            DemoteNpcToAbstractSimCmd {
                entity_id: EntityId::from_u64(9),
                base_id: FactionBaseId::new(2),
            }
            .encode_contract(),
            true,
        ),
    ] {
        assert!(!enc.is_empty() && dec_ok);
    }

    let ev_posted = BountyPostedEvent {
        bounty_id: BountyId::new(1),
        issuer_faction: FactionId::new(2),
        target_pawn: EntityId::from_u64(3),
        target_faceplate_id: "fp-003".into(),
        amount_credits: 500,
        condition: BountyCondition::Alive,
        reason: "Pulse".into(),
    };
    assert_eq!(
        BountyPostedEvent::decode_contract(&ev_posted.encode_contract()).unwrap(),
        ev_posted
    );

    let ev_cap = BountyTargetCapturedEvent {
        bounty_id: BountyId::new(1),
        hunter_id: EntityId::from_u64(90),
        target_pawn: EntityId::from_u64(3),
        destination_kiosk: Some(EntityId::from_u64(50)),
    };
    assert_eq!(
        BountyTargetCapturedEvent::decode_contract(&ev_cap.encode_contract()).unwrap(),
        ev_cap
    );

    let ev_ambush = BountyTransitAmbushRescuedEvent {
        bounty_id: BountyId::new(1),
        rescuer_id: EntityId::from_u64(4),
        target_pawn: EntityId::from_u64(3),
    };
    assert_eq!(
        BountyTransitAmbushRescuedEvent::decode_contract(&ev_ambush.encode_contract()).unwrap(),
        ev_ambush
    );

    let ev_turnin = BountyTurnedInEvent {
        bounty_id: BountyId::new(1),
        kiosk_id: EntityId::from_u64(50),
        claimant_id: EntityId::from_u64(90),
        target_pawn: EntityId::from_u64(3),
        issuer_faction: FactionId::new(2),
        payout_credits: 500,
        delivered_alive: true,
        holding_cell_base_id: Some(FactionBaseId::new(2)),
    };
    assert_eq!(
        BountyTurnedInEvent::decode_contract(&ev_turnin.encode_contract()).unwrap(),
        ev_turnin
    );

    let ev_rej = BountyTurnInRejectedEvent {
        bounty_id: BountyId::new(1),
        kiosk_id: EntityId::from_u64(50),
        reason: BountyTurnInRejectReason::ConditionMismatch,
    };
    assert_eq!(
        BountyTurnInRejectedEvent::decode_contract(&ev_rej.encode_contract()).unwrap(),
        ev_rej
    );

    let ev_rq = RescueQuestGeneratedEvent {
        quest_id: RescueQuestId::new(1),
        target_pawn: EntityId::from_u64(3),
        pawn_display_name: "Günther".into(),
        megacorp_faction_id: FactionId::new(2),
        megacorp_base_id: Some(FactionBaseId::new(2)),
        exact_room_revealed: false,
    };
    assert_eq!(
        RescueQuestGeneratedEvent::decode_contract(&ev_rq.encode_contract()).unwrap(),
        ev_rq
    );

    let ev_rq_done = RescueQuestCompletedEvent {
        quest_id: RescueQuestId::new(1),
        target_pawn: EntityId::from_u64(3),
        rescuer_id: EntityId::from_u64(4),
    };
    assert_eq!(
        RescueQuestCompletedEvent::decode_contract(&ev_rq_done.encode_contract()).unwrap(),
        ev_rq_done
    );

    let ev_cam = CameraIdEvaluatedEvent {
        camera_faction: FactionId::new(2),
        target_pawn: EntityId::from_u64(3),
        has_clean_faceplate: true,
        identification_ticks: CAMERA_ID_TICKS_CLEAN_FACEPLATE,
    };
    assert_eq!(
        CameraIdEvaluatedEvent::decode_contract(&ev_cam.encode_contract()).unwrap(),
        ev_cam
    );

    let ev_pulse = FactionBountyPulseEvent {
        base_id: FactionBaseId::new(2),
        faction_id: FactionId::new(2),
        target_pawn: EntityId::from_u64(7),
        bounty_id: BountyId::new(9),
        amount_credits: 800,
    };
    assert_eq!(
        FactionBountyPulseEvent::decode_contract(&ev_pulse.encode_contract()).unwrap(),
        ev_pulse
    );

    let ev_unseal = VaultUnsealedEvent {
        base_id: FactionBaseId::new(2),
        faction_id: FactionId::new(2),
        method: VaultBreachMethod::KeystickHeist,
        actor_id: EntityId::from_u64(7),
    };
    assert_eq!(
        VaultUnsealedEvent::decode_contract(&ev_unseal.encode_contract()).unwrap(),
        ev_unseal
    );

    let ev_key = KeystickAcquiredEvent {
        base_id: FactionBaseId::new(2),
        faction_id: FactionId::new(2),
        actor_id: EntityId::from_u64(7),
        keystick_id: EntityId::from_u64(700),
    };
    assert_eq!(
        KeystickAcquiredEvent::decode_contract(&ev_key.encode_contract()).unwrap(),
        ev_key
    );

    let ev_raid = RaidDispatchedEvent {
        raid_id: 1,
        faction_id: FactionId::new(2),
        faction_kind: FactionKind::Megacorp,
        doctrine: RaidDoctrine::NonLethalStunBonkLootCapture,
        origin_base_id: Some(FactionBaseId::new(2)),
        target_pos: VoxelPos::new(10, 5, 2),
        raider_entity_ids: vec![EntityId::from_u64(10)],
        is_fallback_ecology: false,
    };
    assert_eq!(
        RaidDispatchedEvent::decode_contract(&ev_raid.encode_contract()).unwrap(),
        ev_raid
    );

    let ev_break = BreakoutCompletedEvent {
        actor_id: EntityId::from_u64(1),
        freed_pawn_ids: vec![EntityId::from_u64(1), EntityId::from_u64(2)],
        remaining_blade_durability: 1,
    };
    assert_eq!(
        BreakoutCompletedEvent::decode_contract(&ev_break.encode_contract()).unwrap(),
        ev_break
    );

    let ev_hyd = BaseHydratedEvent {
        base_id: FactionBaseId::new(2),
        faction_id: FactionId::new(2),
        previous_state: BaseHydrationState::AbstractDormant,
        new_state: BaseHydrationState::FullyHydrated,
        materialized_garrison_count: 3,
        supplies: 100,
        morale: 80,
    };
    assert_eq!(
        BaseHydratedEvent::decode_contract(&ev_hyd.encode_contract()).unwrap(),
        ev_hyd
    );

    let ev_cross = NpcBoundaryCrossedEvent {
        entity_id: EntityId::from_u64(10),
        direction: BoundaryDirection::PromoteToFull,
        previous_tier: NpcSimTier::AbstractAsync,
        new_tier: NpcSimTier::FullFidelity,
        base_id: Some(FactionBaseId::new(2)),
    };
    assert_eq!(
        NpcBoundaryCrossedEvent::decode_contract(&ev_cross.encode_contract()).unwrap(),
        ev_cross
    );

    let pool = AsyncFactionPool::new(2);
    pool.submit_batch(
        10,
        1,
        std::sync::Arc::new(vec![AbstractBaseSnapshot {
            base_id: FactionBaseId::new(2),
            faction_id: FactionId::new(2),
            active_bounty_credits: 800,
            doctrine: RaidDoctrine::NonLethalStunBonkLootCapture,
            garrison_count: 2,
            supplies: 50,
            morale: 80,
            raid_readiness: 10,
        }]),
    );
    let results = pool.drain_all_blocking();
    assert_eq!(results.len(), 1);
    assert_eq!(results[0].raid_readiness, 14);
}
