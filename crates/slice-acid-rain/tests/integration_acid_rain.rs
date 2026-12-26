//! Integration tests verifying `slice-acid-rain` inside `chromaturm_core::Simulation`:
//! - `manifest.toml` parsing & risk-tiered confirmation default (`default_checked = true`)
//! - Deterministic weather cycle transitions & Tier 3 `TypedStore` persistence + schema safety
//! - Exposed vs. overhead-voxel-sheltered pawn & dispenser reactions
//! - Graceful unmount fallback + non-destructive tombstone restoration mid-simulation

use std::fs;
use std::path::PathBuf;

use chromaturm_core::{
    CoreCommand, CorePrimitive, ExpressionId, MoveEntityCmd, NeedKind, SetVoxelCmd, Simulation,
    SimulationConfig, Slice, SliceChangeKind, SliceManifest, SpawnEntityCmd, StoreError,
    ToggleDefault, Transform, TypedKey, TypedStore, Vec3, VoxelPos, assess_slice_change,
};
use slice_acid_rain::{
    AcidRainConfig, AcidRainSlice, ELEMENT_ACID_PUDDLE, ELEMENT_RAIN_COLLECTOR, WEATHER_STATE_KEY,
    WeatherPhase,
};

#[test]
fn manifest_parses_and_defaults_to_safe_checked_on() {
    let manifest_path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("manifest.toml");
    let raw = fs::read_to_string(&manifest_path)
        .unwrap_or_else(|e| panic!("failed to read {}: {e}", manifest_path.display()));
    let manifest = SliceManifest::parse_toml(&raw).expect("manifest.toml must parse cleanly");

    assert_eq!(manifest.id, "slice-acid-rain");
    assert!(manifest.elevated_capabilities().is_empty());
    assert_eq!(manifest.elements.len(), 2);

    // Every registered element terminates at a guaranteed CorePrimitive floor.
    for elem in &manifest.elements {
        assert_eq!(elem.fallbacks.floor(), CorePrimitive::PropStatic);
    }

    // Manifest element IDs stay in lockstep with `Slice::registered_elements()`.
    let slice_elements: Vec<String> = AcidRainSlice::default()
        .registered_elements()
        .into_iter()
        .map(|e| e.element_id)
        .collect();
    let manifest_elements: Vec<String> = manifest.elements.iter().map(|e| e.id.clone()).collect();
    assert_eq!(manifest_elements, slice_elements);

    // Risk-tiered confirmation default for zero extra permissions: ON (pre-checked).
    let risk = assess_slice_change(&manifest, "sha256-acid-rain-v1", None);
    assert_eq!(risk.change_kind, SliceChangeKind::NewZeroExtraPermissions);
    assert_eq!(risk.toggle_default, ToggleDefault::On);
    assert!(risk.toggle_default.initial_checked());
}

#[test]
fn weather_cycle_persists_to_typed_store_and_enforces_schema_hash() {
    let mut sim = Simulation::new(SimulationConfig::default());
    let cfg = AcidRainConfig {
        seed: 0xC0FF_EE01,
        clear_ticks: 2,
        drizzle_ticks: 2,
        downpour_ticks: 2,
        phase_jitter_ticks: 0,
        exposed_mood_penalty: 3.0,
        spark_interval_ticks: 1,
    };
    sim.mount_slice(Box::new(AcidRainSlice::new(cfg))).unwrap();

    // `on_load` seeds initial WeatherState into Tier 3 TypedStore immediately.
    let initial = sim
        .store()
        .get(WEATHER_STATE_KEY)
        .unwrap()
        .expect("initial weather state stored on mount");
    assert_eq!(initial.phase, WeatherPhase::Clear);
    assert_eq!(initial.ticks_in_phase, 0);

    let expected = [
        (WeatherPhase::Clear, 1, 0),
        (WeatherPhase::Clear, 2, 0),
        (WeatherPhase::NeonDrizzle, 1, 0),
        (WeatherPhase::NeonDrizzle, 2, 0),
        (WeatherPhase::AcidDownpour, 1, 0),
        (WeatherPhase::AcidDownpour, 2, 0),
        (WeatherPhase::Clear, 1, 1),
    ];

    for (expected_phase, expected_ticks_in_phase, expected_cycles) in expected {
        sim.sim_tick();
        let state = sim.store().get(WEATHER_STATE_KEY).unwrap().unwrap();
        assert_eq!(state.phase, expected_phase);
        assert_eq!(state.ticks_in_phase, expected_ticks_in_phase);
        assert_eq!(state.cycle_count, expected_cycles);
    }

    // Reading the same (namespace, id) with a mismatched Rust type fails with SchemaMismatch.
    const WRONG_TYPE_KEY: TypedKey<u64> = TypedKey::new("slice_acid_rain", 1);
    assert!(matches!(
        sim.store().get(WRONG_TYPE_KEY),
        Err(StoreError::SchemaMismatch { .. })
    ));
}

#[test]
fn exposed_vs_sheltered_pawns_and_dispensers_react_through_simulation() {
    let mut sim = Simulation::new(SimulationConfig::default());
    let cfg = AcidRainConfig {
        seed: 0x1337_5000,
        clear_ticks: 1,
        drizzle_ticks: 1,
        downpour_ticks: 6,
        phase_jitter_ticks: 0,
        exposed_mood_penalty: 5.0,
        spark_interval_ticks: 2,
    };
    sim.mount_slice(Box::new(AcidRainSlice::new(cfg))).unwrap();

    // Spawn 2 pawns (exposed vs sheltered) and 2 electronics (exposed vs sheltered),
    // plus build solid roof voxels directly above the sheltered entities (y' = 3 > 0).
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "slice_movement:runner_pawn".into(),
        transform: Transform::from_xyz(1.0, 0.0, 1.0),
        mesh: None,
    }));
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "slice_movement:runner_pawn".into(),
        transform: Transform::from_xyz(5.0, 0.0, 5.0),
        mesh: None,
    }));
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "slice_faulty_vending:synth_noodle_vender".into(),
        transform: Transform::from_xyz(2.0, 0.0, 1.0),
        mesh: None,
    }));
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "slice_cyber:electronic_terminal".into(),
        transform: Transform::from_xyz(6.0, 0.0, 5.0),
        mesh: None,
    }));
    sim.enqueue_command(CoreCommand::SetVoxel(SetVoxelCmd {
        pos: VoxelPos::new(5, 3, 5),
        material: 1,
    }));
    sim.enqueue_command(CoreCommand::SetVoxel(SetVoxelCmd {
        pos: VoxelPos::new(6, 3, 5),
        material: 1,
    }));

    // Tick 0 (Clear): applies external commands and queues EntitySpawned / VoxelChanged for Tick 1.
    let d0 = sim.sim_tick();
    assert_eq!(d0.spawned_renderables.len(), 4);
    assert!(d0.spark_effects.is_empty());

    let ids = sim.entity_ids();
    let exposed_pawn = ids[0];
    let sheltered_pawn = ids[1];
    let exposed_vender = ids[2];
    let sheltered_terminal = ids[3];

    // Tick 1 (NeonDrizzle): slice ingests EntitySpawned + VoxelChanged; still no acid damage.
    let d1 = sim.sim_tick();
    assert!(d1.spark_effects.is_empty());
    assert!(d1.expression_updates.is_empty());

    // Tick 2 (AcidDownpour tick 0): exposed pawn loses Mood & turns Annoyed; exposed vender sparks.
    let d2 = sim.sim_tick();
    assert_eq!(
        sim.store().get(WEATHER_STATE_KEY).unwrap().unwrap().phase,
        WeatherPhase::AcidDownpour
    );
    assert_eq!(d2.spark_effects.len(), 1);
    assert_eq!(d2.spark_effects[0].position, Vec3::new(2.0, 0.0, 1.0));
    assert_eq!(d2.expression_updates.len(), 1);
    assert_eq!(d2.expression_updates[0].entity, exposed_pawn);
    assert_eq!(d2.expression_updates[0].expression, ExpressionId::Annoyed);

    let exposed_rec = sim.entities().get(exposed_pawn).unwrap();
    assert_eq!(exposed_rec.needs.get(&NeedKind::Mood), Some(&95.0));
    assert_eq!(exposed_rec.expression, ExpressionId::Annoyed);

    let sheltered_rec = sim.entities().get(sheltered_pawn).unwrap();
    assert_eq!(sheltered_rec.needs.get(&NeedKind::Mood), None);
    assert_eq!(sheltered_rec.expression, ExpressionId::Neutral);

    // Ensure exposed_vender & sheltered_terminal remain alive and untouched as entities.
    assert!(sim.entities().is_alive(exposed_vender));
    assert!(sim.entities().is_alive(sheltered_terminal));

    // Tick 3 (AcidDownpour tick 1): demolish the roof above sheltered_pawn and move exposed_pawn
    // under the remaining roof at (6, 0, 5) — queued events arrive on Tick 4.
    sim.enqueue_command(CoreCommand::SetVoxel(SetVoxelCmd {
        pos: VoxelPos::new(5, 3, 5),
        material: 0,
    }));
    sim.enqueue_command(CoreCommand::MoveEntity(MoveEntityCmd {
        entity: exposed_pawn,
        transform: Transform::from_xyz(6.0, 0.0, 5.0),
    }));
    let d3 = sim.sim_tick();
    assert!(d3.spark_effects.is_empty()); // spark cadence = 2
    assert_eq!(
        sim.entities()
            .get(exposed_pawn)
            .unwrap()
            .needs
            .get(&NeedKind::Mood),
        Some(&90.0)
    );

    // Tick 4 (AcidDownpour tick 2): shelter roles have swapped!
    // - `exposed_pawn` is now sheltered under (6, 3, 5) -> Mood stays at 90.0.
    // - `sheltered_pawn` lost its roof -> Mood drops to 95.0 and expression becomes Annoyed.
    let d4 = sim.sim_tick();
    assert_eq!(d4.spark_effects.len(), 1);
    assert_eq!(d4.spark_effects[0].position, Vec3::new(2.0, 0.0, 1.0));
    assert_eq!(
        sim.entities()
            .get(exposed_pawn)
            .unwrap()
            .needs
            .get(&NeedKind::Mood),
        Some(&90.0)
    );
    let newly_exposed = sim.entities().get(sheltered_pawn).unwrap();
    assert_eq!(newly_exposed.needs.get(&NeedKind::Mood), Some(&95.0));
    assert_eq!(newly_exposed.expression, ExpressionId::Annoyed);
}

#[test]
fn unmount_fallback_and_tombstone_restoration_mid_simulation() {
    let mut sim = Simulation::new(SimulationConfig::default());
    let cfg = AcidRainConfig {
        seed: 0x7777,
        clear_ticks: 2,
        drizzle_ticks: 2,
        downpour_ticks: 4,
        phase_jitter_ticks: 0,
        exposed_mood_penalty: 5.0,
        spark_interval_ticks: 1,
    };
    sim.mount_slice(Box::new(AcidRainSlice::new(cfg))).unwrap();

    // Spawn both slice-acid-rain elements plus a pawn and a roof voxel.
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: ELEMENT_RAIN_COLLECTOR.into(),
        transform: Transform::from_xyz(3.0, 0.0, 3.0),
        mesh: None,
    }));
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: ELEMENT_ACID_PUDDLE.into(),
        transform: Transform::from_xyz(4.0, 0.0, 3.0),
        mesh: None,
    }));
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "slice_movement:runner_pawn".into(),
        transform: Transform::from_xyz(8.0, 0.0, 8.0),
        mesh: None,
    }));
    sim.enqueue_command(CoreCommand::SetVoxel(SetVoxelCmd {
        pos: VoxelPos::new(8, 3, 8),
        material: 1,
    }));

    // Advance 3 ticks so weather reaches NeonDrizzle (ticks_in_phase = 1) and slice tracks entities/roof.
    for _ in 0..3 {
        sim.sim_tick();
    }
    let state_before_unmount = sim.store().get(WEATHER_STATE_KEY).unwrap().unwrap();
    assert_eq!(state_before_unmount.phase, WeatherPhase::NeonDrizzle);
    assert_eq!(state_before_unmount.ticks_in_phase, 1);

    // Removal preview warns that both slice-acid-rain elements fall back to core:prop_static.
    let warnings = sim.preview_slice_removal("slice-acid-rain");
    assert_eq!(warnings.len(), 2);
    assert!(
        warnings
            .iter()
            .all(|w| w.resolved_fallback == CorePrimitive::PropStatic.canonical_id())
    );

    // Unmount slice-acid-rain atomically at the next tick barrier.
    sim.queue_unmount_slice("slice-acid-rain");
    sim.sim_tick();
    assert!(!sim.active_slice_ids().contains(&"slice-acid-rain"));

    let collector = sim
        .entities()
        .iter()
        .find(|e| e.element_id == ELEMENT_RAIN_COLLECTOR)
        .expect("rain_collector stays alive");
    assert_eq!(
        collector.active_element_id,
        CorePrimitive::PropStatic.canonical_id()
    );
    let collector_tombstone = collector
        .tombstone
        .as_ref()
        .expect("tombstone preserved on unmount");
    assert_eq!(collector_tombstone.owner_slice_id, "slice-acid-rain");
    assert_eq!(
        collector_tombstone.original_element_id,
        ELEMENT_RAIN_COLLECTOR
    );

    let puddle = sim
        .entities()
        .iter()
        .find(|e| e.element_id == ELEMENT_ACID_PUDDLE)
        .expect("acid_puddle stays alive");
    assert_eq!(
        puddle.active_element_id,
        CorePrimitive::PropStatic.canonical_id()
    );
    assert!(puddle.tombstone.is_some());

    // Remount a fresh slice instance at the next tick barrier:
    // 1) Tombstones restore cleanly to their original element IDs.
    // 2) Dormant snapshot restores weather state (resuming NeonDrizzle tick 2 -> AcidDownpour)
    //    AND tracked voxel roof so the sheltered pawn at (8, 0, 8) stays protected!
    sim.queue_mount_slice(Box::new(AcidRainSlice::new(cfg)));
    sim.sim_tick(); // NeonDrizzle tick 2
    let resumed_state = sim.store().get(WEATHER_STATE_KEY).unwrap().unwrap();
    assert_eq!(resumed_state.phase, WeatherPhase::NeonDrizzle);
    assert_eq!(resumed_state.ticks_in_phase, 2);

    let collector_restored = sim
        .entities()
        .iter()
        .find(|e| e.element_id == ELEMENT_RAIN_COLLECTOR)
        .unwrap();
    assert_eq!(collector_restored.active_element_id, ELEMENT_RAIN_COLLECTOR);
    assert!(collector_restored.tombstone.is_none());

    let puddle_restored = sim
        .entities()
        .iter()
        .find(|e| e.element_id == ELEMENT_ACID_PUDDLE)
        .unwrap();
    assert_eq!(puddle_restored.active_element_id, ELEMENT_ACID_PUDDLE);
    assert!(puddle_restored.tombstone.is_none());

    // Next tick enters AcidDownpour; sheltered pawn remains protected thanks to restored voxel cover.
    sim.sim_tick();
    assert_eq!(
        sim.store().get(WEATHER_STATE_KEY).unwrap().unwrap().phase,
        WeatherPhase::AcidDownpour
    );
    let sheltered_pawn = sim
        .entities()
        .iter()
        .find(|e| e.element_id == "slice_movement:runner_pawn")
        .unwrap();
    assert_eq!(sheltered_pawn.needs.get(&NeedKind::Mood), None);
    assert_eq!(sheltered_pawn.expression, ExpressionId::Neutral);
}
