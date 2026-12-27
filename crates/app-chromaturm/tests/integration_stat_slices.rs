//! Headless integration tests wiring the real `slice-pawn-stats`, `slice-stat-mood`,
//! `slice-stat-thirst`, `slice-nanomesh`, and `slice-coffee` slices together inside `Simulation`.

use chromaturm_core::{
    CoreCommand, DispenseItemCmd, ExpressionId, Simulation, SimulationConfig, SpawnEntityCmd,
    Transform, TypedStore,
};
use lib_stat_contract::tags::{DEX, HEALTH, MOOD, THIRST};
use lib_stat_contract::{RegisterStatCmd, SetStatCmd, StatDefinition, entity_stat_snapshot_key};
use slice_coffee::{ASSET_CANNED_COFFEE, CAFFEINATED, ELEMENT_CANNED_COFFEE, build_coffee_slice};
use slice_nanomesh::{NANOMESH_ACTIVE, build_nanomesh_slice};
use slice_pawn_stats::PawnStatsSlice;
use slice_stat_mood::StatMoodSlice;
use slice_stat_thirst::{ELEMENT_SYNTH_WATER, StatThirstSlice};

#[test]
fn real_pawn_stats_mood_and_thirst_slices_compose_in_same_tick_and_refill_on_drink() {
    let mut sim = Simulation::new(SimulationConfig::default());
    sim.mount_slice(Box::new(PawnStatsSlice::new())).unwrap();
    sim.mount_slice(Box::new(StatMoodSlice::new())).unwrap();
    sim.mount_slice(Box::new(StatThirstSlice::default()))
        .unwrap();

    // Spawn a pawn and a dispenser.
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "core:actor_pawn".into(),
        transform: Transform::from_xyz(2.0, 0.0, 2.0),
        mesh: None,
    }));
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "core:prop_static".into(),
        transform: Transform::from_xyz(3.0, 0.0, 2.0),
        mesh: None,
    }));
    sim.sim_tick();
    let ids = sim.entity_ids();
    let pawn = ids[0];
    let dispenser = ids[1];

    // Tick 1: MOOD (75.0) and THIRST (85.0) registered and published.
    sim.sim_tick();
    let snap = sim
        .store()
        .get(entity_stat_snapshot_key(pawn))
        .unwrap()
        .expect("stat snapshot exists");
    assert_eq!(snap.effective(MOOD), Some(75.0));
    assert!(snap.effective(THIRST).is_some());

    // Position MOOD=40.0, THIRST=30.3 so a single tick crosses THIRST Low (<= 30.0) ->
    // slice-stat-thirst emits ModifyStatCmd(MOOD, -10.0) -> MOOD becomes 30.0 (< 35.0) ->
    // slice-stat-mood sets ExpressionId::Annoyed in the SAME tick!
    sim.dispatch_contract_command(&SetStatCmd::new(pawn, MOOD, 40.0));
    sim.dispatch_contract_command(&SetStatCmd::new(pawn, THIRST, 30.3));
    sim.sim_tick();
    assert_eq!(
        sim.entities().get(pawn).unwrap().expression,
        ExpressionId::Neutral
    );

    let delta = sim.sim_tick();
    let snap_after = sim
        .store()
        .get(entity_stat_snapshot_key(pawn))
        .unwrap()
        .unwrap();
    assert!((snap_after.effective(THIRST).unwrap() - 29.7).abs() < 1e-4);
    assert!((snap_after.effective(MOOD).unwrap() - 30.0).abs() < 1e-4);
    assert_eq!(
        sim.entities().get(pawn).unwrap().expression,
        ExpressionId::Annoyed
    );
    assert!(
        delta
            .expression_updates
            .iter()
            .any(|u| u.entity == pawn && u.expression == ExpressionId::Annoyed)
    );

    // Dispense `slice_stat_thirst:synth_water` -> refills THIRST (+45.0).
    sim.enqueue_command(CoreCommand::DispenseItem(DispenseItemCmd {
        dispenser,
        recipient: pawn,
        item_element_id: ELEMENT_SYNTH_WATER.into(),
    }));
    sim.sim_tick();
    let snap_hydrated = sim
        .store()
        .get(entity_stat_snapshot_key(pawn))
        .unwrap()
        .unwrap();
    assert!(
        snap_hydrated.effective(THIRST).unwrap() > 70.0,
        "synth_water dispense must refill thirst (got {:?})",
        snap_hydrated.effective(THIRST)
    );

    // Unmount `slice-stat-thirst` -> THIRST removed, MOOD & expression stack stay healthy!
    sim.queue_unmount_slice("slice-stat-thirst");
    sim.sim_tick();
    let snap_no_thirst = sim
        .store()
        .get(entity_stat_snapshot_key(pawn))
        .unwrap()
        .unwrap();
    assert_eq!(snap_no_thirst.effective(THIRST), None);
    assert_eq!(snap_no_thirst.effective(MOOD), Some(30.0));

    // Unmount `slice-stat-mood` -> MOOD is removed by `slice-pawn-stats` and expression reverts to Neutral.
    sim.queue_unmount_slice("slice-stat-mood");
    sim.sim_tick();
    assert_eq!(
        sim.entities().get(pawn).unwrap().expression,
        ExpressionId::Neutral
    );
    assert_eq!(
        sim.store()
            .get(entity_stat_snapshot_key(pawn))
            .unwrap()
            .unwrap()
            .effective(MOOD),
        None
    );

    // Remount `slice-stat-mood` -> re-registers MOOD at default 75.0 and reconciles expression
    // to Neutral (NOT stale pre-unmount Annoyed!).
    sim.queue_mount_slice(Box::new(StatMoodSlice::new()));
    sim.sim_tick();
    sim.sim_tick();
    assert_eq!(
        sim.store()
            .get(entity_stat_snapshot_key(pawn))
            .unwrap()
            .unwrap()
            .effective(MOOD),
        Some(75.0)
    );
    assert_eq!(
        sim.entities().get(pawn).unwrap().expression,
        ExpressionId::Neutral
    );

    // Live mood updates after remount immediately drive Happy (>= 80) and Annoyed (< 35).
    sim.dispatch_contract_command(&SetStatCmd::new(pawn, MOOD, 90.0));
    sim.sim_tick();
    assert_eq!(
        sim.entities().get(pawn).unwrap().expression,
        ExpressionId::Happy
    );

    sim.dispatch_contract_command(&SetStatCmd::new(pawn, MOOD, 20.0));
    sim.sim_tick();
    assert_eq!(
        sim.entities().get(pawn).unwrap().expression,
        ExpressionId::Annoyed
    );
}

#[test]
fn slice_nanomesh_regenerates_health_boosts_dex_and_cleans_up_on_unmount() {
    let mut sim = Simulation::new(SimulationConfig::default());
    sim.mount_slice(Box::new(PawnStatsSlice::new())).unwrap();
    // Register DEX under an independent owner so we can verify modifier cleanup on unmount!
    sim.dispatch_contract_command(&RegisterStatCmd::for_key(
        DEX,
        "Dexterity",
        1.0,
        20.0,
        10.0,
        0.0,
        "slice-rpg-base",
    ));
    sim.mount_slice(Box::new(build_nanomesh_slice())).unwrap();

    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "core:actor_pawn".into(),
        transform: Transform::from_xyz(1.0, 0.0, 1.0),
        mesh: None,
    }));
    sim.sim_tick();
    let pawn = sim.entity_ids()[0];

    // Tick 1: slice-nanomesh registers HEALTH (100.0) & NANOMESH_ACTIVE (0.0).
    sim.sim_tick();
    let snap = sim
        .store()
        .get(entity_stat_snapshot_key(pawn))
        .unwrap()
        .unwrap();
    assert_eq!(snap.effective(HEALTH), Some(100.0));
    assert_eq!(snap.effective(NANOMESH_ACTIVE), Some(0.0));
    assert_eq!(snap.effective(DEX), Some(10.0));

    // Reject hash collision against HEALTH even if same owner.
    sim.dispatch_contract_command(&RegisterStatCmd(StatDefinition {
        stat_id: HEALTH.id(),
        canonical_name: "slice_nanomesh:colliding_health".into(),
        display_name: "Bad Health".into(),
        min_value: 0.0,
        max_value: 100.0,
        default_value: 1.0,
        decay_per_tick: 10.0,
        low_threshold: None,
        critical_threshold: None,
        high_threshold: None,
        owner_slice: "slice-nanomesh".into(),
        tags: vec![],
    }));

    // Damage pawn to 80.0 and activate nanomesh (1.0).
    sim.dispatch_contract_command(&SetStatCmd::new(pawn, HEALTH, 80.0));
    sim.dispatch_contract_command(&SetStatCmd::new(pawn, NANOMESH_ACTIVE, 1.0));
    sim.sim_tick();

    // Next tick: nanomesh detects NANOMESH_ACTIVE >= 1.0 -> +2.5 HEALTH regen & +2.0 DEX modifier!
    sim.sim_tick();
    let snap_regen1 = sim
        .store()
        .get(entity_stat_snapshot_key(pawn))
        .unwrap()
        .unwrap();
    assert!((snap_regen1.effective(HEALTH).unwrap() - 82.5).abs() < 1e-4);
    assert!((snap_regen1.effective(DEX).unwrap() - 12.0).abs() < 1e-4);

    // One more tick: regenerates +2.5 again (85.0) and maintains DEX=12.0.
    sim.sim_tick();
    let snap_regen2 = sim
        .store()
        .get(entity_stat_snapshot_key(pawn))
        .unwrap()
        .unwrap();
    assert!((snap_regen2.effective(HEALTH).unwrap() - 85.0).abs() < 1e-4);
    assert!((snap_regen2.effective(DEX).unwrap() - 12.0).abs() < 1e-4);

    // Unmount `slice-nanomesh`: removes HEALTH, NANOMESH_ACTIVE, and strips +2.0 DEX modifier!
    sim.queue_unmount_slice("slice-nanomesh");
    sim.sim_tick();
    let snap_unmounted = sim
        .store()
        .get(entity_stat_snapshot_key(pawn))
        .unwrap()
        .unwrap();
    assert_eq!(snap_unmounted.effective(HEALTH), None);
    assert_eq!(snap_unmounted.effective(NANOMESH_ACTIVE), None);
    assert_eq!(snap_unmounted.effective(DEX), Some(10.0));
    assert_eq!(snap_unmounted.get(DEX).unwrap().active_modifier_count, 0);
}

#[test]
fn slice_coffee_vending_dispense_spikes_caffeine_boosts_dex_mood_expression_and_decays() {
    let coffee_slice = build_coffee_slice();
    assert_eq!(
        coffee_slice.entry_specs()[0].asset_path.as_deref(),
        Some(ASSET_CANNED_COFFEE)
    );

    let mut sim = Simulation::new(SimulationConfig::default());
    sim.mount_slice(Box::new(PawnStatsSlice::new())).unwrap();
    sim.mount_slice(Box::new(StatMoodSlice::new())).unwrap();
    sim.mount_slice(Box::new(coffee_slice)).unwrap();

    // Spawn pawn and vending machine.
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "core:actor_pawn".into(),
        transform: Transform::from_xyz(2.0, 0.0, 2.0),
        mesh: None,
    }));
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "core:prop_static".into(),
        transform: Transform::from_xyz(3.0, 0.0, 2.0),
        mesh: None,
    }));
    sim.sim_tick();
    let pawn = sim.entity_ids()[0];
    let dispenser = sim.entity_ids()[1];

    // Tick 1: stats registered (CAFFEINATED=0, DEX=10, MOOD=75).
    sim.sim_tick();
    let snap0 = sim
        .store()
        .get(entity_stat_snapshot_key(pawn))
        .unwrap()
        .unwrap();
    assert_eq!(snap0.effective(CAFFEINATED), Some(0.0));
    assert_eq!(snap0.effective(DEX), Some(10.0));
    assert_eq!(snap0.effective(MOOD), Some(75.0));

    // Vending machine dispenses `slice_coffee:canned_coffee` to the pawn!
    sim.enqueue_command(CoreCommand::DispenseItem(DispenseItemCmd {
        dispenser,
        recipient: pawn,
        item_element_id: ELEMENT_CANNED_COFFEE.into(),
    }));
    let delta = sim.sim_tick();

    let snap_buzz = sim
        .store()
        .get(entity_stat_snapshot_key(pawn))
        .unwrap()
        .unwrap();
    assert!((snap_buzz.effective(CAFFEINATED).unwrap() - 60.0).abs() < 1e-4);
    assert!((snap_buzz.effective(DEX).unwrap() - 12.0).abs() < 1e-4);
    assert!((snap_buzz.effective(MOOD).unwrap() - 87.0).abs() < 1e-4);
    assert_eq!(
        sim.entities().get(pawn).unwrap().expression,
        ExpressionId::Caffeinated
    );
    assert!(
        delta
            .expression_updates
            .iter()
            .any(|u| u.entity == pawn && u.expression == ExpressionId::Caffeinated)
    );

    // Advance 5 ticks -> CAFFEINATED decays 1.0/tick (60.0 -> 55.0), TTL modifiers still active.
    for _ in 0..5 {
        sim.sim_tick();
    }
    let snap_decay = sim
        .store()
        .get(entity_stat_snapshot_key(pawn))
        .unwrap()
        .unwrap();
    assert!((snap_decay.effective(CAFFEINATED).unwrap() - 55.0).abs() < 1e-4);
    assert!((snap_decay.effective(DEX).unwrap() - 12.0).abs() < 1e-4);
    assert!((snap_decay.effective(MOOD).unwrap() - 87.0).abs() < 1e-4);

    // Advance 15 more ticks (20 total) -> TTL modifiers expire cleanly, CAFFEINATED decays to 40.0.
    for _ in 0..15 {
        sim.sim_tick();
    }
    let snap_post_ttl = sim
        .store()
        .get(entity_stat_snapshot_key(pawn))
        .unwrap()
        .unwrap();
    assert!((snap_post_ttl.effective(CAFFEINATED).unwrap() - 40.0).abs() < 1e-4);
    assert!((snap_post_ttl.effective(DEX).unwrap() - 10.0).abs() < 1e-4);
    assert!((snap_post_ttl.effective(MOOD).unwrap() - 75.0).abs() < 1e-4);

    // Unmount `slice-coffee` -> CAFFEINATED removed cleanly while MOOD stays healthy.
    sim.queue_unmount_slice("slice-coffee");
    sim.sim_tick();
    let snap_unmounted = sim
        .store()
        .get(entity_stat_snapshot_key(pawn))
        .unwrap()
        .unwrap();
    assert_eq!(snap_unmounted.effective(CAFFEINATED), None);
    assert_eq!(snap_unmounted.effective(MOOD), Some(75.0));
}
