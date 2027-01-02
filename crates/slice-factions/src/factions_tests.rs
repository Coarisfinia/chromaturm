use std::collections::BTreeSet;

use chromaturm_core::{
    CoreCommand, EntityId, Simulation, SimulationConfig, Slice, SpawnEntityCmd, Transform,
    TypedStore, VoxelPos,
};
use lib_factions_contract::{
    AmbushRescueInTransitCmd, AttemptVaultBruteHackCmd, BaseHydrationState, BasePerimeterBounds,
    BossArchetypeDef, BountyCondition, BountyId, BountyStatus, BreakoutCutFreeCmd, BreakoutState,
    CAMERA_ID_TICKS_CLEAN_FACEPLATE, CAMERA_ID_TICKS_REGISTERED_FACEPLATE, CameraIdEvaluatedEvent,
    CaptureBountyTargetCmd, CompleteRescueQuestCmd, DEFAULT_STARTER_CALLIN_BOUNTY_CREDITS,
    DemoteNpcToAbstractSimCmd, EvaluateCameraIdCmd, FACTIONS_SUMMARY_KEY, FactionBaseId, FactionId,
    FactionKind, GenerateMegacorpWorldCmd, LootBossKeystickCmd, MegacorpRing, NpcSimTier,
    OUTER_RING_MIN_DISTANCE, PostBountyCmd, PromoteNpcToFullSimCmd, RaidDoctrine,
    RegisterBossArchetypeCmd, RegisterBountyKioskCmd, RegisterFactionBaseCmd, RegisterFactionCmd,
    ReportStarterThugCallInCmd, RequestBaseHydrationCmd, RescueQuestStatus,
    STARTER_RING_MAX_DISTANCE, STARTER_RING_MEGACORP_COUNT, STARTER_RING_MIN_DISTANCE,
    SubmitBountyAtKioskCmd, TriggerRaidCheckCmd, UnlockVaultWithKeystickCmd,
};

use crate::{AsyncFactionPool, FactionsSlice, sim::AbstractBaseSnapshot};

fn spawn_test_sim() -> (Simulation, Vec<EntityId>) {
    let mut sim = Simulation::new(SimulationConfig::default());
    sim.mount_slice(Box::new(FactionsSlice::new()))
        .expect("mount slice-factions");
    for x in [2.0_f32, 4.0, 6.0] {
        sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
            element_id: "core:actor_pawn".into(),
            transform: Transform::from_xyz(x, 5.0, 2.0),
            mesh: None,
        }));
    }
    sim.sim_tick();
    let ids = sim.entity_ids();
    (sim, ids)
}

#[test]
fn captive_breakout_and_starter_thug_callin_posts_local_alive_bounty() {
    let (mut sim, ids) = spawn_test_sim();
    let holder = ids[0];
    let gang_id = FactionId::new(10);

    sim.dispatch_contract_command(&RegisterFactionCmd {
        faction_id: gang_id,
        name: "Rust Vipers".into(),
        kind: FactionKind::Gang,
        base_id: None,
    });

    let before = sim.store().get(FACTIONS_SUMMARY_KEY).unwrap().unwrap();
    assert_eq!(before.breakout_state, BreakoutState::Captive);
    assert_eq!(before.elbow_blade_durability, 2);

    sim.dispatch_contract_command(&BreakoutCutFreeCmd { actor_id: holder });
    sim.dispatch_contract_command(&ReportStarterThugCallInCmd {
        faction_id: gang_id,
        target_pawn: holder,
        caller_thug_id: EntityId::from_u64(9901),
        reason: "Attacked sleeping starter thugs".into(),
    });
    sim.sim_tick();

    let after = sim.store().get(FACTIONS_SUMMARY_KEY).unwrap().unwrap();
    assert_eq!(after.breakout_state, BreakoutState::Free);
    assert_eq!(after.elbow_blade_durability, 1);
    let top = after
        .highest_bounty_for_pawn(holder)
        .expect("starter call-in bounty posted");
    assert_eq!(top.issuer_faction, gang_id);
    assert_eq!(top.condition, BountyCondition::Alive);
    assert_eq!(top.amount_credits, DEFAULT_STARTER_CALLIN_BOUNTY_CREDITS);
    assert_eq!(
        after.faction(gang_id).unwrap().doctrine,
        RaidDoctrine::NonLethalStunBonkLootCapture
    );
}

#[test]
fn highest_bounty_doctrine_wins_and_depletes_garrison_on_dispatch() {
    let (mut sim, ids) = spawn_test_sim();
    let target = ids[0];
    let gang_id = FactionId::new(101);
    let gang_base = FactionBaseId::new(201);
    let corp_id = FactionId::new(102);
    let thug_a = EntityId::from_u64(5001);
    let thug_b = EntityId::from_u64(5002);
    let thug_c = EntityId::from_u64(5003);

    sim.dispatch_contract_command(&RegisterFactionCmd {
        faction_id: gang_id,
        name: "Rust Vipers".into(),
        kind: FactionKind::Gang,
        base_id: Some(gang_base),
    });
    sim.dispatch_contract_command(&RegisterFactionBaseCmd {
        base_id: gang_base,
        faction_id: gang_id,
        bounds: BasePerimeterBounds::new(
            VoxelPos::new(40, 4, 0),
            VoxelPos::new(52, 10, 5),
            VoxelPos::new(40, 5, 2),
        ),
        initial_hydration: BaseHydrationState::AbstractDormant,
        garrison_ids: vec![thug_a, thug_b, thug_c],
        supplies: 60,
        morale: 75,
        raid_readiness: 80,
    });
    sim.dispatch_contract_command(&RegisterFactionCmd {
        faction_id: corp_id,
        name: "Kurogane Sec".into(),
        kind: FactionKind::Megacorp,
        base_id: None,
    });
    sim.sim_tick();

    // 1. Gang posts 150cr Dead bounty -> lethal doctrine.
    sim.dispatch_contract_command(&PostBountyCmd {
        issuer_faction: gang_id,
        target_pawn: target,
        target_faceplate_id: Some("fp-target-01".into()),
        amount_credits: 150,
        condition: BountyCondition::Dead,
        reason: "Gang vendetta".into(),
    });
    sim.sim_tick();
    let snap_dead = sim.store().get(FACTIONS_SUMMARY_KEY).unwrap().unwrap();
    assert_eq!(
        snap_dead.effective_doctrine_for_pawn(target),
        RaidDoctrine::LethalBladesFirearms
    );

    // 2. Megacorp outbids with 900cr Alive bounty -> highest-bounty doctrine flips to Non-Lethal!
    sim.dispatch_contract_command(&PostBountyCmd {
        issuer_faction: corp_id,
        target_pawn: target,
        target_faceplate_id: Some("fp-target-01".into()),
        amount_credits: 900,
        condition: BountyCondition::Alive,
        reason: "Megacorp vat-asset recovery".into(),
    });
    sim.dispatch_contract_command(&TriggerRaidCheckCmd {
        target_pos: VoxelPos::new(10, 5, 2),
        force_dispatch: true,
    });
    sim.sim_tick();

    let snap_alive = sim.store().get(FACTIONS_SUMMARY_KEY).unwrap().unwrap();
    assert_eq!(
        snap_alive.effective_doctrine_for_pawn(target),
        RaidDoctrine::NonLethalStunBonkLootCapture
    );
    assert_eq!(snap_alive.faction(gang_id).unwrap().active_raid_count, 1);
    assert_eq!(
        snap_alive.base(gang_base).unwrap().garrison_ids.len(),
        1,
        "2 hunters physically departed from gang base"
    );
}

#[test]
fn mid_transit_ambush_and_kiosk_alive_turnin_generates_building_only_rescue_quest() {
    let (mut sim, ids) = spawn_test_sim();
    let target = ids[0];
    let rescuer = ids[1];
    let hunter = EntityId::from_u64(8080);
    let kiosk = EntityId::from_u64(7070);
    let corp_id = FactionId::new(202);
    let corp_base = FactionBaseId::new(302);

    sim.dispatch_contract_command(&RegisterFactionCmd {
        faction_id: corp_id,
        name: "Helios Bioworks".into(),
        kind: FactionKind::Megacorp,
        base_id: Some(corp_base),
    });
    sim.dispatch_contract_command(&RegisterFactionBaseCmd {
        base_id: corp_base,
        faction_id: corp_id,
        bounds: BasePerimeterBounds::new(
            VoxelPos::new(50, 0, 0),
            VoxelPos::new(66, 18, 12),
            VoxelPos::new(50, 5, 6),
        ),
        initial_hydration: BaseHydrationState::AbstractDormant,
        garrison_ids: vec![hunter],
        supplies: 100,
        morale: 90,
        raid_readiness: 40,
    });
    sim.dispatch_contract_command(&RegisterBountyKioskCmd {
        kiosk_id: kiosk,
        label: "Plaza Drop Chute".into(),
        pos: VoxelPos::new(26, 5, 2),
        linked_tube_network: Some(4),
        linked_megacorp: Some(corp_id),
    });
    sim.dispatch_contract_command(&PostBountyCmd {
        issuer_faction: corp_id,
        target_pawn: target,
        target_faceplate_id: Some("fp-gunther".into()),
        amount_credits: 750,
        condition: BountyCondition::Alive,
        reason: "Escaped vat-asset".into(),
    });
    sim.sim_tick();

    let bid = BountyId::new(1);

    // 1. Capture -> InTransit -> Player ambushes hunter mid-transit -> back to Active!
    sim.dispatch_contract_command(&CaptureBountyTargetCmd {
        bounty_id: bid,
        hunter_id: hunter,
        target_pawn: target,
        destination_kiosk: Some(kiosk),
    });
    sim.sim_tick();
    assert!(matches!(
        sim.store()
            .get(FACTIONS_SUMMARY_KEY)
            .unwrap()
            .unwrap()
            .bounty(bid)
            .unwrap()
            .status,
        BountyStatus::InTransit { .. }
    ));

    sim.dispatch_contract_command(&AmbushRescueInTransitCmd {
        bounty_id: bid,
        rescuer_id: rescuer,
        target_pawn: target,
    });
    sim.sim_tick();
    assert_eq!(
        sim.store()
            .get(FACTIONS_SUMMARY_KEY)
            .unwrap()
            .unwrap()
            .bounty(bid)
            .unwrap()
            .status,
        BountyStatus::Active
    );

    // 2. Delivering Dead to an Alive bounty is rejected (zero payout).
    sim.dispatch_contract_command(&SubmitBountyAtKioskCmd {
        bounty_id: bid,
        kiosk_id: kiosk,
        claimant_id: hunter,
        target_pawn: target,
        delivered_alive: false,
        scanned_faceplate_id: Some("fp-gunther".into()),
        proof_of_kill_entity: Some(EntityId::from_u64(9999)),
    });
    sim.sim_tick();
    assert_eq!(
        sim.store()
            .get(FACTIONS_SUMMARY_KEY)
            .unwrap()
            .unwrap()
            .bounty(bid)
            .unwrap()
            .status,
        BountyStatus::Active
    );

    // 3. Delivering Alive with faceplate scan dispenses credits, keeps pawn alive in holding cell,
    //    and auto-generates `"Rescue <Pawn>"` quest pointing to building (exact_room_revealed = false).
    sim.dispatch_contract_command(&SubmitBountyAtKioskCmd {
        bounty_id: bid,
        kiosk_id: kiosk,
        claimant_id: hunter,
        target_pawn: target,
        delivered_alive: true,
        scanned_faceplate_id: Some("fp-gunther".into()),
        proof_of_kill_entity: None,
    });
    sim.sim_tick();

    let snap = sim.store().get(FACTIONS_SUMMARY_KEY).unwrap().unwrap();
    assert!(matches!(
        snap.bounty(bid).unwrap().status,
        BountyStatus::TurnedIn { .. }
    ));
    assert_eq!(snap.kiosks[0].total_turn_ins, 1);
    assert_eq!(snap.kiosks[0].total_credits_dispensed, 750);
    assert!(
        sim.entity_ids().contains(&target),
        "alive turned-in pawn MUST NOT be deleted"
    );
    assert_eq!(snap.holding_cells.len(), 1);
    assert_eq!(snap.holding_cells[0].pawn_id, target);
    assert_eq!(snap.holding_cells[0].holding_base_id, Some(corp_base));

    let quest = &snap.rescue_quests[0];
    assert_eq!(quest.target_pawn, target);
    assert_eq!(quest.megacorp_base_id, Some(corp_base));
    assert!(quest.building_bounds.is_some());
    assert!(
        !quest.exact_room_revealed,
        "rescue quest must point to Megacorp building, NOT exact room"
    );
    assert_eq!(quest.status, RescueQuestStatus::Active);

    // 4. Complete rescue quest -> frees detainee from holding cell.
    sim.dispatch_contract_command(&CompleteRescueQuestCmd {
        quest_id: quest.quest_id,
        rescuer_id: rescuer,
    });
    sim.sim_tick();
    let freed = sim.store().get(FACTIONS_SUMMARY_KEY).unwrap().unwrap();
    assert!(freed.holding_cells.is_empty());
    assert_eq!(
        freed.rescue_quest(quest.quest_id).unwrap().status,
        RescueQuestStatus::Completed
    );
}

#[test]
fn starter_ring_spawns_3_unique_boss_archetypes_never_next_door_and_supports_mod_extensions() {
    let mut sim = Simulation::new(SimulationConfig::default());
    sim.mount_slice(Box::new(FactionsSlice::new()))
        .expect("mount slice-factions");

    // Mod slice adds a 5th open boss archetype without touching any closed enum.
    sim.dispatch_contract_command(&RegisterBossArchetypeCmd {
        archetype: BossArchetypeDef {
            id: "mod_orbital:sat_overmind".into(),
            display_name_key: "mod_orbital.boss.overmind".into(),
            tags: vec!["boss".into(), "orbital_uplink".into()],
            min_megaguards: 2,
            min_ring_tier: 0,
        },
    });
    let starter_pos = VoxelPos::new(10, 5, 2);
    sim.dispatch_contract_command(&GenerateMegacorpWorldCmd {
        seed: 0x5EED_0072,
        starter_base_pos: starter_pos,
        outer_ring_count: 3,
    });
    sim.sim_tick();

    let snap = sim.store().get(FACTIONS_SUMMARY_KEY).unwrap().unwrap();
    assert_eq!(
        snap.boss_archetypes.len(),
        5,
        "4 built-in + 1 mod archetype"
    );

    let starter_vaults: Vec<_> = snap
        .vaults
        .iter()
        .filter(|v| v.ring == MegacorpRing::Starter)
        .collect();
    assert_eq!(starter_vaults.len(), STARTER_RING_MEGACORP_COUNT);

    let mut seen_archetypes = BTreeSet::new();
    for v in &starter_vaults {
        assert!(
            seen_archetypes.insert(v.boss_archetype_id.clone()),
            "Starter Ring must draw boss archetypes WITHOUT repetition"
        );
        assert!(v.vault_sealed);
        assert!(
            !v.megaguard_ids.is_empty(),
            "every Megacorp penthouse must have at least 1 chromed-out Megaguard"
        );
        let base = snap.base(v.base_id).unwrap();
        let dx = (base.bounds.min_pos.x - starter_pos.x).abs();
        let dz = (base.bounds.min_pos.z - starter_pos.z).abs();
        let chebyshev = dx.max(dz);
        assert!(
            (STARTER_RING_MIN_DISTANCE..=STARTER_RING_MAX_DISTANCE).contains(&chebyshev),
            "Starter Ring Megacorp must be close but NEVER next door (dist={chebyshev})"
        );
    }

    let outer_vaults: Vec<_> = snap
        .vaults
        .iter()
        .filter(|v| v.ring == MegacorpRing::Outer)
        .collect();
    assert_eq!(outer_vaults.len(), 3);
    for v in &outer_vaults {
        assert!(v.security_tier >= 2);
        let base = snap.base(v.base_id).unwrap();
        let dist = (base.bounds.min_pos.x - starter_pos.x)
            .abs()
            .max((base.bounds.min_pos.z - starter_pos.z).abs());
        assert!(dist >= OUTER_RING_MIN_DISTANCE);
    }
}

#[test]
fn two_path_megacorp_basement_breach_brute_hack_pulse_and_keystick_heist() {
    let (mut sim, ids) = spawn_test_sim();
    let netrunner = ids[0];
    let infiltrator = ids[1];

    sim.dispatch_contract_command(&GenerateMegacorpWorldCmd {
        seed: 72,
        starter_base_pos: VoxelPos::new(10, 5, 2),
        outer_ring_count: 0,
    });
    sim.sim_tick();

    let snap0 = sim.store().get(FACTIONS_SUMMARY_KEY).unwrap().unwrap();
    let vault_a = snap0.vaults[0].clone();
    let vault_b = snap0.vaults[1].clone();

    // Path A failure (low hack skill) -> vault stays sealed + fires Faction Bounty Pulse targeting netrunner!
    sim.dispatch_contract_command(&AttemptVaultBruteHackCmd {
        base_id: vault_a.base_id,
        netrunner_id: netrunner,
        encounter_pawns: vec![netrunner, infiltrator],
        hack_skill: 10,
        roll_seed: 1,
    });
    sim.sim_tick();

    let snap_fail = sim.store().get(FACTIONS_SUMMARY_KEY).unwrap().unwrap();
    assert!(snap_fail.vault(vault_a.base_id).unwrap().vault_sealed);
    let pulse_bounty = snap_fail
        .highest_bounty_for_pawn(netrunner)
        .expect("failed brute hack must broadcast Faction Bounty Pulse");
    assert_eq!(pulse_bounty.issuer_faction, vault_a.faction_id);
    assert_eq!(pulse_bounty.condition, BountyCondition::Alive);

    // Path A success (master netrunner skill) -> quietly unseals vault without new bounty.
    let bounty_count_before = snap_fail.bounties.len();
    sim.dispatch_contract_command(&AttemptVaultBruteHackCmd {
        base_id: vault_a.base_id,
        netrunner_id: netrunner,
        encounter_pawns: vec![netrunner],
        hack_skill: 100,
        roll_seed: 2,
    });
    sim.sim_tick();
    let snap_ok = sim.store().get(FACTIONS_SUMMARY_KEY).unwrap().unwrap();
    assert!(!snap_ok.vault(vault_a.base_id).unwrap().vault_sealed);
    assert_eq!(snap_ok.bounties.len(), bounty_count_before);

    // Path B — Top-Floor Keystick Heist on vault_b.
    let keystick = vault_b.keystick_item_id.expect("boss carries keystick");
    sim.dispatch_contract_command(&LootBossKeystickCmd {
        base_id: vault_b.base_id,
        actor_id: infiltrator,
        keystick_id: keystick,
    });
    sim.dispatch_contract_command(&UnlockVaultWithKeystickCmd {
        base_id: vault_b.base_id,
        actor_id: infiltrator,
        keystick_id: keystick,
    });
    sim.sim_tick();
    let snap_b = sim.store().get(FACTIONS_SUMMARY_KEY).unwrap().unwrap();
    assert!(!snap_b.vault(vault_b.base_id).unwrap().vault_sealed);
}

#[test]
fn clean_faceplate_tag_slows_megacorp_camera_identification() {
    use chromaturm_slice_sdk::{CoreEvent, Transform, Vec3, WorldQuery};

    struct FaceplateWorld {
        clean: EntityId,
        stock: EntityId,
    }
    impl WorldQuery for FaceplateWorld {
        fn get_voxel(&self, _: VoxelPos) -> u16 {
            0
        }
        fn column_top_y(&self, _: i32, _: i32) -> Option<i32> {
            None
        }
        fn entity_transform(&self, _: EntityId) -> Option<Transform> {
            Some(Transform::from_xyz(0.0, 0.0, 0.0))
        }
        fn entity_has_tag(&self, e: EntityId, t: &str) -> bool {
            e == self.clean && t == "clean_faceplate"
        }
        fn entities_with_tag(&self, _: &str) -> Vec<EntityId> {
            vec![self.clean, self.stock]
        }
        fn entities_in_radius(&self, _: Vec3, _: f32) -> Vec<EntityId> {
            vec![self.clean, self.stock]
        }
        fn is_reserved(&self, _: EntityId) -> Option<EntityId> {
            None
        }
    }

    let mut slice = FactionsSlice::new();
    let mut store = chromaturm_core::InMemoryTypedStore::new();
    let clean = EntityId::from_u64(10);
    let stock = EntityId::from_u64(11);
    let world = FaceplateWorld { clean, stock };

    let out = slice.on_tick(
        1,
        &[
            CoreEvent::contract_command(&EvaluateCameraIdCmd {
                camera_faction: FactionId::new(1),
                target_pawn: clean,
            }),
            CoreEvent::contract_command(&EvaluateCameraIdCmd {
                camera_faction: FactionId::new(1),
                target_pawn: stock,
            }),
        ],
        &world,
        &mut store,
    );
    let evals: Vec<CameraIdEvaluatedEvent> =
        chromaturm_slice_sdk::decode_contract_events::<CameraIdEvaluatedEvent>(&out.events)
            .into_iter()
            .flatten()
            .collect();
    assert_eq!(evals.len(), 2);
    assert_eq!(evals[0].target_pawn, clean);
    assert!(evals[0].has_clean_faceplate);
    assert_eq!(
        evals[0].identification_ticks,
        CAMERA_ID_TICKS_CLEAN_FACEPLATE
    );
    assert_eq!(evals[1].target_pawn, stock);
    assert!(!evals[1].has_clean_faceplate);
    assert_eq!(
        evals[1].identification_ticks,
        CAMERA_ID_TICKS_REGISTERED_FACEPLATE
    );
}

#[test]
fn peaceful_fallback_ecology_dispatches_when_zero_open_bounties() {
    let (mut sim, _) = spawn_test_sim();
    sim.dispatch_contract_command(&TriggerRaidCheckCmd {
        target_pos: VoxelPos::new(8, 5, 2),
        force_dispatch: true,
    });
    sim.sim_tick();

    let snap = sim.store().get(FACTIONS_SUMMARY_KEY).unwrap().unwrap();
    assert_eq!(snap.hostile_faction_count(), 0);
    assert_eq!(snap.fallback_ecology_raids, 1);
    assert_eq!(snap.total_raids_dispatched, 1);
}

#[test]
fn async_faction_pool_barrier_is_bit_deterministic_and_save_load_is_lossless() {
    let pool_a = AsyncFactionPool::new(4);
    let pool_b = AsyncFactionPool::new(1);
    let batch = std::sync::Arc::new(vec![
        AbstractBaseSnapshot {
            base_id: FactionBaseId::new(3),
            faction_id: FactionId::new(1),
            active_bounty_credits: 500,
            doctrine: RaidDoctrine::NonLethalStunBonkLootCapture,
            garrison_count: 3,
            supplies: 40,
            morale: 70,
            raid_readiness: 20,
        },
        AbstractBaseSnapshot {
            base_id: FactionBaseId::new(1),
            faction_id: FactionId::new(2),
            active_bounty_credits: 1500,
            doctrine: RaidDoctrine::LethalBladesFirearms,
            garrison_count: 2,
            supplies: 18,
            morale: 65,
            raid_readiness: 35,
        },
    ]);
    pool_a.submit_batch(10, 1, std::sync::Arc::clone(&batch));
    pool_b.submit_batch(10, 1, batch);
    assert_eq!(pool_a.drain_all_blocking(), pool_b.drain_all_blocking());

    // Full save/load round-trip with bounties, kiosks, vaults, and NPC boundary crossing.
    let mut slice = FactionsSlice::new();
    let mut store = chromaturm_core::InMemoryTypedStore::new();
    struct EmptyWorld;
    impl chromaturm_slice_sdk::WorldQuery for EmptyWorld {
        fn get_voxel(&self, _: VoxelPos) -> u16 {
            0
        }
        fn column_top_y(&self, _: i32, _: i32) -> Option<i32> {
            None
        }
        fn entity_transform(&self, _: EntityId) -> Option<Transform> {
            None
        }
        fn entity_has_tag(&self, _: EntityId, _: &str) -> bool {
            false
        }
        fn entities_with_tag(&self, _: &str) -> Vec<EntityId> {
            Vec::new()
        }
        fn entities_in_radius(&self, _: chromaturm_slice_sdk::Vec3, _: f32) -> Vec<EntityId> {
            Vec::new()
        }
        fn is_reserved(&self, _: EntityId) -> Option<EntityId> {
            None
        }
    }
    store.begin_tick();
    slice.on_tick(
        1,
        &[
            chromaturm_slice_sdk::CoreEvent::contract_command(&GenerateMegacorpWorldCmd {
                seed: 99,
                starter_base_pos: VoxelPos::new(10, 5, 2),
                outer_ring_count: 1,
            }),
            chromaturm_slice_sdk::CoreEvent::contract_command(&RegisterBountyKioskCmd {
                kiosk_id: EntityId::from_u64(555),
                label: "Corner Chute".into(),
                pos: VoxelPos::new(20, 5, 2),
                linked_tube_network: Some(2),
                linked_megacorp: None,
            }),
        ],
        &EmptyWorld,
        &mut store,
    );
    store.commit_tick();

    let snap_before = store.get(FACTIONS_SUMMARY_KEY).unwrap().unwrap();
    let corp = snap_before.vaults[0].faction_id;
    let base = snap_before.vaults[0].base_id;
    store.begin_tick();
    slice.on_tick(
        2,
        &[
            chromaturm_slice_sdk::CoreEvent::contract_command(&PostBountyCmd {
                issuer_faction: corp,
                target_pawn: EntityId::from_u64(42),
                target_faceplate_id: Some("fp-save".into()),
                amount_credits: 600,
                condition: BountyCondition::Alive,
                reason: "Save test".into(),
            }),
            chromaturm_slice_sdk::CoreEvent::contract_command(&RequestBaseHydrationCmd {
                base_id: base,
                target_state: BaseHydrationState::FullyHydrated,
            }),
            chromaturm_slice_sdk::CoreEvent::contract_command(&PromoteNpcToFullSimCmd {
                entity_id: EntityId::from_u64(777),
                faction_id: Some(corp),
                world_pos: VoxelPos::new(12, 5, 2),
            }),
            chromaturm_slice_sdk::CoreEvent::contract_command(&DemoteNpcToAbstractSimCmd {
                entity_id: EntityId::from_u64(777),
                base_id: base,
            }),
        ],
        &EmptyWorld,
        &mut store,
    );
    store.commit_tick();

    let saved = slice.save().expect("save slice-factions");
    let mut restored_slice = FactionsSlice::new();
    restored_slice.load(saved.clone()).expect("load snapshot");
    let re_saved = restored_slice.save().expect("re-save snapshot");
    assert_eq!(saved, re_saved, "binary save/load must be bit-identical");
    assert_eq!(
        restored_slice.state().npc_tiers[&EntityId::from_u64(777)].tier,
        NpcSimTier::AbstractAsync
    );
}

#[test]
fn kiosk_rejects_mismatched_faceplate_missing_proof_and_duplicate_alive_turnin() {
    use lib_factions_contract::{BountyTurnInRejectReason, BountyTurnInRejectedEvent};

    let mut slice = FactionsSlice::new();
    let mut store = chromaturm_core::InMemoryTypedStore::new();
    struct EmptyWorld;
    impl chromaturm_slice_sdk::WorldQuery for EmptyWorld {
        fn get_voxel(&self, _: VoxelPos) -> u16 {
            0
        }
        fn column_top_y(&self, _: i32, _: i32) -> Option<i32> {
            None
        }
        fn entity_transform(&self, _: EntityId) -> Option<Transform> {
            None
        }
        fn entity_has_tag(&self, _: EntityId, _: &str) -> bool {
            false
        }
        fn entities_with_tag(&self, _: &str) -> Vec<EntityId> {
            Vec::new()
        }
        fn entities_in_radius(&self, _: chromaturm_slice_sdk::Vec3, _: f32) -> Vec<EntityId> {
            Vec::new()
        }
        fn is_reserved(&self, _: EntityId) -> Option<EntityId> {
            None
        }
    }

    let corp = FactionId::new(401);
    let target = EntityId::from_u64(51);
    let hunter = EntityId::from_u64(52);
    let kiosk = EntityId::from_u64(53);

    store.begin_tick();
    slice.on_tick(
        1,
        &[
            chromaturm_slice_sdk::CoreEvent::contract_command(&RegisterFactionCmd {
                faction_id: corp,
                name: "Aegis".into(),
                kind: FactionKind::Megacorp,
                base_id: None,
            }),
            chromaturm_slice_sdk::CoreEvent::contract_command(&RegisterBountyKioskCmd {
                kiosk_id: kiosk,
                label: "Chute".into(),
                pos: VoxelPos::new(10, 5, 2),
                linked_tube_network: Some(1),
                linked_megacorp: Some(corp),
            }),
            chromaturm_slice_sdk::CoreEvent::contract_command(&PostBountyCmd {
                issuer_faction: corp,
                target_pawn: target,
                target_faceplate_id: Some("fp-real".into()),
                amount_credits: 500,
                condition: BountyCondition::Alive,
                reason: "First".into(),
            }),
            chromaturm_slice_sdk::CoreEvent::contract_command(&PostBountyCmd {
                issuer_faction: corp,
                target_pawn: target,
                target_faceplate_id: Some("fp-real".into()),
                amount_credits: 400,
                condition: BountyCondition::Alive,
                reason: "Second".into(),
            }),
        ],
        &EmptyWorld,
        &mut store,
    );
    store.commit_tick();

    // Wrong faceplate -> TargetMismatch; missing faceplate -> MissingProofOrFaceplate.
    let out_rej = slice.on_tick(
        2,
        &[
            chromaturm_slice_sdk::CoreEvent::contract_command(&SubmitBountyAtKioskCmd {
                bounty_id: BountyId::new(1),
                kiosk_id: kiosk,
                claimant_id: hunter,
                target_pawn: target,
                delivered_alive: true,
                scanned_faceplate_id: Some("fp-wrong".into()),
                proof_of_kill_entity: None,
            }),
            chromaturm_slice_sdk::CoreEvent::contract_command(&SubmitBountyAtKioskCmd {
                bounty_id: BountyId::new(1),
                kiosk_id: kiosk,
                claimant_id: hunter,
                target_pawn: target,
                delivered_alive: true,
                scanned_faceplate_id: None,
                proof_of_kill_entity: None,
            }),
        ],
        &EmptyWorld,
        &mut store,
    );
    let rejects: Vec<BountyTurnInRejectedEvent> =
        chromaturm_slice_sdk::decode_contract_events::<BountyTurnInRejectedEvent>(&out_rej.events)
            .into_iter()
            .flatten()
            .collect();
    assert_eq!(rejects.len(), 2);
    assert_eq!(rejects[0].reason, BountyTurnInRejectReason::TargetMismatch);
    assert_eq!(
        rejects[1].reason,
        BountyTurnInRejectReason::MissingProofOrFaceplate
    );

    // Valid alive turn-in succeeds, then duplicate alive turn-in of already-detained pawn is rejected.
    let out_dup = slice.on_tick(
        3,
        &[
            chromaturm_slice_sdk::CoreEvent::contract_command(&SubmitBountyAtKioskCmd {
                bounty_id: BountyId::new(1),
                kiosk_id: kiosk,
                claimant_id: hunter,
                target_pawn: target,
                delivered_alive: true,
                scanned_faceplate_id: Some("fp-real".into()),
                proof_of_kill_entity: None,
            }),
            chromaturm_slice_sdk::CoreEvent::contract_command(&SubmitBountyAtKioskCmd {
                bounty_id: BountyId::new(2),
                kiosk_id: kiosk,
                claimant_id: hunter,
                target_pawn: target,
                delivered_alive: true,
                scanned_faceplate_id: Some("fp-real".into()),
                proof_of_kill_entity: None,
            }),
        ],
        &EmptyWorld,
        &mut store,
    );
    let dup_rejects: Vec<BountyTurnInRejectedEvent> =
        chromaturm_slice_sdk::decode_contract_events::<BountyTurnInRejectedEvent>(&out_dup.events)
            .into_iter()
            .flatten()
            .collect();
    assert_eq!(dup_rejects.len(), 1);
    assert_eq!(dup_rejects[0].bounty_id, BountyId::new(2));
    assert_eq!(
        dup_rejects[0].reason,
        BountyTurnInRejectReason::BountyNotOpen
    );
    assert_eq!(slice.state().rescue_quests.len(), 1);
}

#[test]
fn entity_despawn_cleans_up_kiosks_in_transit_hunters_holding_cells_and_vaults() {
    let mut slice = FactionsSlice::new();
    let mut store = chromaturm_core::InMemoryTypedStore::new();
    struct EmptyWorld;
    impl chromaturm_slice_sdk::WorldQuery for EmptyWorld {
        fn get_voxel(&self, _: VoxelPos) -> u16 {
            0
        }
        fn column_top_y(&self, _: i32, _: i32) -> Option<i32> {
            None
        }
        fn entity_transform(&self, _: EntityId) -> Option<Transform> {
            None
        }
        fn entity_has_tag(&self, _: EntityId, _: &str) -> bool {
            false
        }
        fn entities_with_tag(&self, _: &str) -> Vec<EntityId> {
            Vec::new()
        }
        fn entities_in_radius(&self, _: chromaturm_slice_sdk::Vec3, _: f32) -> Vec<EntityId> {
            Vec::new()
        }
        fn is_reserved(&self, _: EntityId) -> Option<EntityId> {
            None
        }
    }

    let kiosk = EntityId::from_u64(801);
    let hunter = EntityId::from_u64(802);
    let target = EntityId::from_u64(803);

    store.begin_tick();
    slice.on_tick(
        1,
        &[
            chromaturm_slice_sdk::CoreEvent::contract_command(&GenerateMegacorpWorldCmd {
                seed: 123,
                starter_base_pos: VoxelPos::new(10, 5, 2),
                outer_ring_count: 0,
            }),
            chromaturm_slice_sdk::CoreEvent::contract_command(&RegisterBountyKioskCmd {
                kiosk_id: kiosk,
                label: "Chute".into(),
                pos: VoxelPos::new(15, 5, 2),
                linked_tube_network: None,
                linked_megacorp: None,
            }),
        ],
        &EmptyWorld,
        &mut store,
    );
    store.commit_tick();

    let vault = slice.state().vaults.values().next().unwrap().clone();
    let corp = vault.faction_id;
    let boss = vault.boss_entity_id.unwrap();
    let megaguard = vault.megaguard_ids[0];
    let keystick = vault.keystick_item_id.unwrap();

    slice.on_tick(
        2,
        &[
            chromaturm_slice_sdk::CoreEvent::contract_command(&PostBountyCmd {
                issuer_faction: corp,
                target_pawn: target,
                target_faceplate_id: Some("fp-803".into()),
                amount_credits: 500,
                condition: BountyCondition::Alive,
                reason: "Transit test".into(),
            }),
            chromaturm_slice_sdk::CoreEvent::contract_command(&CaptureBountyTargetCmd {
                bounty_id: BountyId::new(1),
                hunter_id: hunter,
                target_pawn: target,
                destination_kiosk: Some(kiosk),
            }),
        ],
        &EmptyWorld,
        &mut store,
    );
    assert!(matches!(
        slice.state().bounties[&BountyId::new(1)].status,
        BountyStatus::InTransit { .. }
    ));

    // Despawn hunter, kiosk, boss, megaguard, and keystick.
    slice.on_tick(
        3,
        &[
            chromaturm_slice_sdk::CoreEvent::EntityDespawned(kiosk),
            chromaturm_slice_sdk::CoreEvent::EntityDespawned(hunter),
            chromaturm_slice_sdk::CoreEvent::EntityDespawned(boss),
            chromaturm_slice_sdk::CoreEvent::EntityDespawned(megaguard),
            chromaturm_slice_sdk::CoreEvent::EntityDespawned(keystick),
        ],
        &EmptyWorld,
        &mut store,
    );

    assert!(!slice.state().kiosks.contains_key(&kiosk));
    assert_eq!(
        slice.state().bounties[&BountyId::new(1)].status,
        BountyStatus::Active,
        "despawning hunter mid-transit must revert bounty to Active"
    );
    let updated_vault = &slice.state().vaults[&vault.base_id];
    assert_eq!(updated_vault.boss_entity_id, None);
    assert_eq!(updated_vault.keystick_item_id, None);
    assert_eq!(updated_vault.keystick_holder, None);
    assert!(!updated_vault.megaguard_ids.contains(&megaguard));
}

#[test]
fn call_reservation_precedes_concurrent_raid_and_is_not_reusable() {
    let (mut sim, ids) = spawn_test_sim();
    let faction_id = FactionId(91);
    let base_id = FactionBaseId(10);
    sim.dispatch_contract_command(&RegisterFactionCmd {
        faction_id,
        name: "Watch".into(),
        kind: FactionKind::Gang,
        base_id: Some(base_id),
    });
    sim.dispatch_contract_command(&PostBountyCmd {
        issuer_faction: faction_id,
        target_pawn: ids[1],
        target_faceplate_id: Some("fp-watch".into()),
        amount_credits: 600,
        condition: BountyCondition::DeadOrAlive,
        reason: "Hostile contact".into(),
    });
    let p = VoxelPos::new(20, 4, 0);
    sim.dispatch_contract_command(&RegisterFactionBaseCmd {
        faction_id,
        base_id,
        bounds: BasePerimeterBounds::new(p, VoxelPos::new(30, 8, 5), p),
        initial_hydration: BaseHydrationState::AbstractDormant,
        garrison_ids: vec![ids[0]],
        supplies: 4,
        morale: 80,
        raid_readiness: 90,
    });
    sim.sim_tick();
    let reserve = lib_intel_contract::ReserveGuard {
        pawn: ids[0],
        ticket: 1,
        base: base_id.0,
    };
    sim.dispatch_contract_command(&TriggerRaidCheckCmd {
        target_pos: p,
        force_dispatch: true,
    });
    sim.dispatch_contract_command(&reserve);
    sim.sim_tick();
    sim.dispatch_contract_command(&reserve);
    sim.sim_tick();
    let summary = sim.store().get(FACTIONS_SUMMARY_KEY).unwrap().unwrap();
    assert!(summary.base(base_id).unwrap().garrison_ids.is_empty());
    assert_eq!(summary.faction(faction_id).unwrap().active_raid_count, 0);
}
