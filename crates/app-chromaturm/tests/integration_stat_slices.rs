//! Headless integration test wiring the real `slice-pawn-stats`, `slice-stat-mood`,
//! and `slice-stat-thirst` slices together inside `Simulation`.

use chromaturm_core::{
    CoreCommand, DispenseItemCmd, ExpressionId, Simulation, SimulationConfig, SpawnEntityCmd,
    Transform, TypedStore,
};
use lib_stat_contract::{SetStatCmd, entity_stat_snapshot_key};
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

    // Tick 1: mood (75.0) and thirst (85.0) registered and published.
    sim.sim_tick();
    let snap = sim
        .store()
        .get(entity_stat_snapshot_key(pawn))
        .unwrap()
        .expect("stat snapshot exists");
    assert_eq!(snap.value("mood"), Some(75.0));
    assert!(snap.value("thirst").is_some());

    // Position mood=40.0, thirst=30.3 so a single tick crosses thirst Low (<= 30.0) ->
    // slice-stat-thirst emits ModifyStatCmd(mood, -10.0) -> mood becomes 30.0 (< 35.0) ->
    // slice-stat-mood sets ExpressionId::Annoyed in the SAME tick!
    sim.dispatch_contract_command(&SetStatCmd {
        entity: pawn,
        stat_id: "mood".into(),
        value: 40.0,
    });
    sim.dispatch_contract_command(&SetStatCmd {
        entity: pawn,
        stat_id: "thirst".into(),
        value: 30.3,
    });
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
    assert!((snap_after.value("thirst").unwrap() - 29.7).abs() < 1e-4);
    assert!((snap_after.value("mood").unwrap() - 30.0).abs() < 1e-4);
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

    // Dispense `slice_stat_thirst:synth_water` -> refills thirst (+45.0).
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
        snap_hydrated.value("thirst").unwrap() > 70.0,
        "synth_water dispense must refill thirst (got {:?})",
        snap_hydrated.value("thirst")
    );

    // Unmount `slice-stat-thirst` -> thirst removed, mood & expression stack stay healthy!
    sim.queue_unmount_slice("slice-stat-thirst");
    sim.sim_tick();
    let snap_no_thirst = sim
        .store()
        .get(entity_stat_snapshot_key(pawn))
        .unwrap()
        .unwrap();
    assert_eq!(snap_no_thirst.value("thirst"), None);
    assert_eq!(snap_no_thirst.value("mood"), Some(30.0));

    // Unmount `slice-stat-mood` -> `"mood"` is removed by `slice-pawn-stats` and expression reverts to Neutral.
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
            .value("mood"),
        None
    );

    // Remount `slice-stat-mood` -> re-registers `"mood"` at default 75.0 and reconciles expression
    // to Neutral (NOT stale pre-unmount Annoyed!).
    sim.queue_mount_slice(Box::new(StatMoodSlice::new()));
    sim.sim_tick();
    sim.sim_tick();
    assert_eq!(
        sim.store()
            .get(entity_stat_snapshot_key(pawn))
            .unwrap()
            .unwrap()
            .value("mood"),
        Some(75.0)
    );
    assert_eq!(
        sim.entities().get(pawn).unwrap().expression,
        ExpressionId::Neutral
    );

    // Live mood updates after remount immediately drive Happy (>= 80) and Annoyed (< 35).
    sim.dispatch_contract_command(&SetStatCmd {
        entity: pawn,
        stat_id: "mood".into(),
        value: 90.0,
    });
    sim.sim_tick();
    assert_eq!(
        sim.entities().get(pawn).unwrap().expression,
        ExpressionId::Happy
    );

    sim.dispatch_contract_command(&SetStatCmd {
        entity: pawn,
        stat_id: "mood".into(),
        value: 20.0,
    });
    sim.sim_tick();
    assert_eq!(
        sim.entities().get(pawn).unwrap().expression,
        ExpressionId::Annoyed
    );
}
