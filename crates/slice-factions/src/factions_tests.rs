use chromaturm_core::{
    CoreCommand, EntityId, Simulation, SimulationConfig, Slice, SpawnEntityCmd, Transform,
    TypedStore, VoxelPos,
};
use lib_factions_contract::{
    AdjustFactionOpinionCmd, BaseHydrationState, BasePerimeterBounds, BreakoutCutFreeCmd,
    BreakoutState, DemoteNpcToAbstractSimCmd, FACTIONS_SUMMARY_KEY, FactionBaseId, FactionId,
    FactionKind, NpcSimTier, PromoteNpcToFullSimCmd, RaidDoctrine, RegisterFactionBaseCmd,
    RegisterFactionCmd, RequestBaseHydrationCmd, TriggerRaidCheckCmd,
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
fn captive_breakout_uses_elbow_blade_and_frees_starter_pawns() {
    let (mut sim, ids) = spawn_test_sim();
    let holder = ids[0];

    let before = sim.store().get(FACTIONS_SUMMARY_KEY).unwrap().unwrap();
    assert_eq!(before.breakout_state, BreakoutState::Captive);
    assert_eq!(before.elbow_blade_durability, 2);
    assert_eq!(before.elbow_blade_max_durability, 2);

    sim.dispatch_contract_command(&BreakoutCutFreeCmd { actor_id: holder });
    sim.sim_tick();

    let after = sim.store().get(FACTIONS_SUMMARY_KEY).unwrap().unwrap();
    assert_eq!(after.breakout_state, BreakoutState::Free);
    assert_eq!(after.elbow_blade_durability, 1);
    assert_eq!(after.elbow_blade_holder, Some(holder));
}

#[test]
fn emergent_reputation_escalates_tier1_nonlethal_to_tier2_lethal_and_depletes_garrison() {
    let (mut sim, ids) = spawn_test_sim();
    let actor = ids[0];
    let gang_id = FactionId::new(101);
    let base_id = FactionBaseId::new(201);
    let thug_a = EntityId::from_u64(5001);
    let thug_b = EntityId::from_u64(5002);
    let thug_c = EntityId::from_u64(5003);

    sim.dispatch_contract_command(&RegisterFactionCmd {
        faction_id: gang_id,
        name: "Rust Vipers".into(),
        kind: FactionKind::Gang,
        initial_opinion: 0,
        base_id: Some(base_id),
    });
    sim.dispatch_contract_command(&RegisterFactionBaseCmd {
        base_id,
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
    sim.sim_tick();

    // 1. Mild negative opinion (-25) -> Tier 1 non-lethal doctrine.
    sim.dispatch_contract_command(&AdjustFactionOpinionCmd {
        faction_id: gang_id,
        delta: -25,
        actor_id: Some(actor),
        reason: "Ambushed sleeping gang thugs".into(),
    });
    sim.dispatch_contract_command(&TriggerRaidCheckCmd {
        target_pos: VoxelPos::new(10, 5, 2),
        force_dispatch: true,
    });
    sim.sim_tick();

    let snap1 = sim.store().get(FACTIONS_SUMMARY_KEY).unwrap().unwrap();
    let f1 = snap1.faction(gang_id).unwrap();
    assert_eq!(f1.opinion, -25);
    assert_eq!(f1.doctrine, RaidDoctrine::NonLethalStunBonkLootCapture);
    assert!(!f1.doctrine.allows_lethal_weapons());
    assert_eq!(f1.active_raid_count, 1);
    let b1 = snap1.base(base_id).unwrap();
    assert_eq!(b1.garrison_ids.len(), 1, "2 raiders physically departed");

    // 2. Severe negative opinion (-35 more -> -60) -> Tier 2 lethal escalation.
    sim.dispatch_contract_command(&AdjustFactionOpinionCmd {
        faction_id: gang_id,
        delta: -35,
        actor_id: Some(actor),
        reason: "Raided gang stash".into(),
    });
    sim.dispatch_contract_command(&TriggerRaidCheckCmd {
        target_pos: VoxelPos::new(10, 5, 2),
        force_dispatch: true,
    });
    sim.sim_tick();

    let snap2 = sim.store().get(FACTIONS_SUMMARY_KEY).unwrap().unwrap();
    let f2 = snap2.faction(gang_id).unwrap();
    assert_eq!(f2.opinion, -60);
    assert_eq!(f2.doctrine, RaidDoctrine::LethalBladesFirearms);
    assert!(f2.doctrine.allows_lethal_weapons());
    assert_eq!(f2.active_raid_count, 2);
    let b2 = snap2.base(base_id).unwrap();
    assert!(b2.garrison_ids.is_empty(), "remaining garrison departed");
}

#[test]
fn peaceful_fallback_ecology_dispatches_when_no_hostile_factions() {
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
fn async_faction_pool_barrier_is_bit_deterministic_and_hydrates_cleanly() {
    let pool_a = AsyncFactionPool::new(4);
    let pool_b = AsyncFactionPool::new(1);
    let batch = std::sync::Arc::new(vec![
        AbstractBaseSnapshot {
            base_id: FactionBaseId::new(3),
            faction_id: FactionId::new(1),
            opinion: -20,
            doctrine: RaidDoctrine::NonLethalStunBonkLootCapture,
            garrison_count: 3,
            supplies: 40,
            morale: 70,
            raid_readiness: 20,
        },
        AbstractBaseSnapshot {
            base_id: FactionBaseId::new(1),
            faction_id: FactionId::new(2),
            opinion: -70,
            doctrine: RaidDoctrine::LethalBladesFirearms,
            garrison_count: 4,
            supplies: 15,
            morale: 60,
            raid_readiness: 30,
        },
    ]);
    pool_a.submit_batch(10, 1, std::sync::Arc::clone(&batch));
    pool_b.submit_batch(10, 1, batch);
    let res_a = pool_a.drain_all_blocking();
    let res_b = pool_b.drain_all_blocking();
    assert_eq!(res_a, res_b);
    assert_eq!(res_a[0].base_id, FactionBaseId::new(1));
    assert_eq!(res_a[1].base_id, FactionBaseId::new(3));

    // Bidirectional NPC boundary crossing + lazy hydration + lossless save/load.
    let (mut sim, _) = spawn_test_sim();
    let fid = FactionId::new(77);
    let bid = FactionBaseId::new(88);
    let npc = EntityId::from_u64(9001);
    sim.dispatch_contract_command(&RegisterFactionCmd {
        faction_id: fid,
        name: "Skybridge Drifters".into(),
        kind: FactionKind::Gang,
        initial_opinion: 0,
        base_id: Some(bid),
    });
    sim.dispatch_contract_command(&RegisterFactionBaseCmd {
        base_id: bid,
        faction_id: fid,
        bounds: BasePerimeterBounds::new(
            VoxelPos::new(50, 4, 0),
            VoxelPos::new(62, 10, 5),
            VoxelPos::new(50, 5, 2),
        ),
        initial_hydration: BaseHydrationState::AbstractDormant,
        garrison_ids: vec![npc],
        supplies: 50,
        morale: 70,
        raid_readiness: 10,
    });
    sim.sim_tick();

    // Promote -> Demote -> Hydrate
    sim.dispatch_contract_command(&PromoteNpcToFullSimCmd {
        entity_id: npc,
        faction_id: Some(fid),
        world_pos: VoxelPos::new(26, 5, 2),
    });
    sim.sim_tick();
    let s1 = sim.store().get(FACTIONS_SUMMARY_KEY).unwrap().unwrap();
    assert_eq!(s1.full_fidelity_npc_count, 1);
    assert_eq!(s1.abstract_npc_count, 0);

    sim.dispatch_contract_command(&DemoteNpcToAbstractSimCmd {
        entity_id: npc,
        base_id: bid,
    });
    sim.sim_tick();
    let s2 = sim.store().get(FACTIONS_SUMMARY_KEY).unwrap().unwrap();
    assert_eq!(s2.full_fidelity_npc_count, 0);
    assert_eq!(s2.abstract_npc_count, 1);

    sim.dispatch_contract_command(&RequestBaseHydrationCmd {
        base_id: bid,
        target_state: BaseHydrationState::FullyHydrated,
    });
    sim.sim_tick();
    let s3 = sim.store().get(FACTIONS_SUMMARY_KEY).unwrap().unwrap();
    assert_eq!(
        s3.base(bid).unwrap().hydration_state,
        BaseHydrationState::FullyHydrated
    );
    assert_eq!(s3.full_fidelity_npc_count, 1);

    // Lossless binary save/load round-trip.
    let save = sim.capture_save_snapshot();
    let blob = save
        .slice_snapshots
        .get("slice-factions")
        .expect("slice-factions snapshot")
        .clone();
    let mut restored = FactionsSlice::new();
    restored.load(blob.clone()).expect("reload slice-factions");
    assert_eq!(restored.save().expect("re-save"), blob);
    assert_eq!(
        restored.state().npc_tiers.get(&npc).unwrap().tier,
        NpcSimTier::FullFidelity
    );
}

#[test]
fn entity_despawn_prunes_npc_tiers_garrisons_and_captives() {
    let (mut sim, ids) = spawn_test_sim();
    let victim = ids[0];
    let fid = FactionId::new(301);
    let bid = FactionBaseId::new(401);

    sim.dispatch_contract_command(&RegisterFactionCmd {
        faction_id: fid,
        name: "Neon Hounds".into(),
        kind: FactionKind::Gang,
        initial_opinion: -10,
        base_id: Some(bid),
    });
    sim.dispatch_contract_command(&RegisterFactionBaseCmd {
        base_id: bid,
        faction_id: fid,
        bounds: BasePerimeterBounds::new(
            VoxelPos::new(40, 4, 0),
            VoxelPos::new(50, 10, 5),
            VoxelPos::new(40, 5, 2),
        ),
        initial_hydration: BaseHydrationState::AbstractDormant,
        garrison_ids: vec![victim, victim], // duplicate should be deduplicated
        supplies: 50,
        morale: 70,
        raid_readiness: 20,
    });
    sim.sim_tick();

    let before = sim.store().get(FACTIONS_SUMMARY_KEY).unwrap().unwrap();
    assert_eq!(before.base(bid).unwrap().garrison_ids.len(), 1);
    assert_eq!(before.abstract_npc_count, 1);

    sim.enqueue_command(CoreCommand::DespawnEntity(victim));
    sim.sim_tick();

    let after = sim.store().get(FACTIONS_SUMMARY_KEY).unwrap().unwrap();
    assert!(after.base(bid).unwrap().garrison_ids.is_empty());
    assert_eq!(after.abstract_npc_count, 0);
    assert_eq!(after.full_fidelity_npc_count, 0);
    assert_ne!(after.elbow_blade_holder, Some(victim));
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
        initial_opinion: -60,
        base_id: Some(base_id),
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
