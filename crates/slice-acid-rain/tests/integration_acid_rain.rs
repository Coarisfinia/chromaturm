//! Integration tests verifying `slice-acid-rain` inside `chromaturm_core::Simulation`:
//! - `manifest.toml` parsing & risk-tiered confirmation default (`default_checked = true`)
//! - Deterministic weather cycle transitions & Tier 3 `TypedStore` persistence + schema safety
//! - Exposed vs. overhead-voxel-sheltered pawn & powered-electronic reactions via `WorldQuery`
//! - Mid-game hot-mount regression test: immediately detects pre-existing roofs, pawns, electronics
//! - Graceful unmount fallback + non-destructive tombstone restoration mid-simulation

use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use chromaturm_core::{
    ContractTopic, CoreCommand, CoreEvent, CorePrimitive, ElementRegistration, EventTopic,
    ExpressionId, FallbackChain, ModifyNeedCmd, MoveEntityCmd, NeedKind, RawTypedStore,
    SetVoxelCmd, Simulation, SimulationConfig, Slice, SliceChangeKind, SliceManifest,
    SpawnEntityCmd, StoreError, TAG_ACTOR_PAWN, TAG_POWERED_ELECTRONIC, TickOutput, ToggleDefault,
    Transform, TypedKey, TypedStore, Vec3, VoxelPos, WorldQuery, assess_slice_change,
    decode_contract_commands,
};
use slice_acid_rain::{
    AcidRainConfig, AcidRainSlice, ELEMENT_ACID_PUDDLE, ELEMENT_RAIN_COLLECTOR, WEATHER_STATE_KEY,
    WeatherPhase,
};

/// Minimal test fixture slice registering typed `actor_pawn` and `powered_electronic` elements
/// and recording incoming `ModifyNeedCmd` contract commands without depending on peer `slice-*` crates.
#[derive(Debug)]
struct TagFixtureAndNeedSpySlice {
    recorded_needs: Arc<Mutex<Vec<ModifyNeedCmd>>>,
}

impl TagFixtureAndNeedSpySlice {
    fn new(recorded_needs: Arc<Mutex<Vec<ModifyNeedCmd>>>) -> Self {
        Self { recorded_needs }
    }
}

impl Slice for TagFixtureAndNeedSpySlice {
    fn id(&self) -> &'static str {
        "slice-test-fixture"
    }

    fn subscriptions(&self) -> &[EventTopic] {
        &[]
    }

    fn handled_contract_commands(&self) -> &[ContractTopic] {
        const COMMANDS: &[ContractTopic] = &[ContractTopic::of_command::<ModifyNeedCmd>()];
        COMMANDS
    }

    fn registered_elements(&self) -> Vec<ElementRegistration> {
        vec![
            ElementRegistration::new(
                "slice_test_fixture:runner_pawn",
                FallbackChain::builder().floor(CorePrimitive::ActorPawn),
            )
            .with_tag(TAG_ACTOR_PAWN),
            ElementRegistration::new(
                "slice_test_fixture:vending_kiosk",
                FallbackChain::builder().floor(CorePrimitive::PropStatic),
            )
            .with_tag(TAG_POWERED_ELECTRONIC),
            ElementRegistration::new(
                "slice_test_fixture:rooftop_terminal",
                FallbackChain::builder().floor(CorePrimitive::PropStatic),
            )
            .with_tag(TAG_POWERED_ELECTRONIC),
        ]
    }

    fn on_tick(
        &mut self,
        _tick: u64,
        events: &[CoreEvent],
        _query: &dyn WorldQuery,
        _store: &mut dyn RawTypedStore,
    ) -> TickOutput {
        for cmd in decode_contract_commands::<ModifyNeedCmd>(events)
            .into_iter()
            .flatten()
        {
            self.recorded_needs.lock().unwrap().push(cmd);
        }
        TickOutput::new()
    }
}

#[test]
fn manifest_parses_and_defaults_to_safe_checked_on() {
    let manifest_path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("manifest.toml");
    let raw = fs::read_to_string(&manifest_path)
        .unwrap_or_else(|e| panic!("failed to read {}: {e}", manifest_path.display()));
    let manifest = SliceManifest::parse_toml(&raw).expect("manifest.toml must parse cleanly");

    assert_eq!(manifest.id, "slice-acid-rain");
    assert!(manifest.elevated_capabilities().is_empty());
    assert_eq!(manifest.elements.len(), 2);

    for elem in &manifest.elements {
        assert_eq!(elem.fallbacks.floor(), CorePrimitive::PropStatic);
    }

    let slice_elements: Vec<String> = AcidRainSlice::default()
        .registered_elements()
        .into_iter()
        .map(|e| e.element_id)
        .collect();
    let manifest_elements: Vec<String> = manifest.elements.iter().map(|e| e.id.clone()).collect();
    assert_eq!(manifest_elements, slice_elements);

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

    const WRONG_TYPE_KEY: TypedKey<u64> = TypedKey::new("slice_acid_rain", 1);
    assert!(matches!(
        sim.store().get(WRONG_TYPE_KEY),
        Err(StoreError::SchemaMismatch { .. })
    ));
}

#[test]
fn exposed_vs_sheltered_pawns_and_electronics_react_via_world_query() {
    let mut sim = Simulation::new(SimulationConfig::default());
    let recorded_needs = Arc::new(Mutex::new(Vec::new()));
    sim.mount_slice(Box::new(TagFixtureAndNeedSpySlice::new(Arc::clone(
        &recorded_needs,
    ))))
    .unwrap();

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

    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "slice_test_fixture:runner_pawn".into(),
        transform: Transform::from_xyz(1.0, 0.0, 1.0),
        mesh: None,
    }));
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "slice_test_fixture:runner_pawn".into(),
        transform: Transform::from_xyz(5.0, 0.0, 5.0),
        mesh: None,
    }));
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "slice_test_fixture:vending_kiosk".into(),
        transform: Transform::from_xyz(2.0, 0.0, 1.0),
        mesh: None,
    }));
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "slice_test_fixture:rooftop_terminal".into(),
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

    // Tick 0 (Clear) & Tick 1 (NeonDrizzle).
    let d0 = sim.sim_tick();
    assert_eq!(d0.spawned_renderables.len(), 4);
    assert!(d0.spark_effects.is_empty());

    let ids = sim.entity_ids();
    let exposed_pawn = ids[0];
    let sheltered_pawn = ids[1];
    let exposed_vender = ids[2];
    let sheltered_terminal = ids[3];

    let d1 = sim.sim_tick();
    assert!(d1.spark_effects.is_empty());
    assert!(d1.expression_updates.is_empty());

    // Tick 2 (AcidDownpour tick 0): exposed pawn gets Mood -5 & Annoyed; exposed vender sparks.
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

    {
        let needs = recorded_needs.lock().unwrap();
        assert_eq!(needs.len(), 1);
        assert_eq!(needs[0].entity, exposed_pawn);
        assert_eq!(needs[0].need, NeedKind::Mood);
        assert_eq!(needs[0].delta, -5.0);
    }

    assert_eq!(
        sim.entities().get(exposed_pawn).unwrap().expression,
        ExpressionId::Annoyed
    );
    assert_eq!(
        sim.entities().get(sheltered_pawn).unwrap().expression,
        ExpressionId::Neutral
    );
    assert!(sim.entities().is_alive(exposed_vender));
    assert!(sim.entities().is_alive(sheltered_terminal));

    // Tick 3 (AcidDownpour tick 1): demolish roof above sheltered_pawn and move exposed_pawn under (6,3,5).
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

    // Tick 4 (AcidDownpour tick 2): shelter roles have swapped immediately via live WorldQuery!
    recorded_needs.lock().unwrap().clear();
    let d4 = sim.sim_tick();
    assert_eq!(d4.spark_effects.len(), 1);
    assert_eq!(d4.spark_effects[0].position, Vec3::new(2.0, 0.0, 1.0));
    {
        let needs = recorded_needs.lock().unwrap();
        assert_eq!(needs.len(), 1);
        assert_eq!(
            needs[0].entity, sheltered_pawn,
            "newly exposed pawn takes mood hit; newly sheltered pawn takes none"
        );
    }
    assert_eq!(
        sim.entities().get(sheltered_pawn).unwrap().expression,
        ExpressionId::Annoyed
    );
}

#[test]
fn mid_game_hot_mount_immediately_detects_preexisting_roofs_pawns_and_electronics() {
    let mut sim = Simulation::new(SimulationConfig::default());
    let recorded_needs = Arc::new(Mutex::new(Vec::new()));
    sim.mount_slice(Box::new(TagFixtureAndNeedSpySlice::new(Arc::clone(
        &recorded_needs,
    ))))
    .unwrap();

    // Build world & spawn entities BEFORE `slice-acid-rain` is even mounted!
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "slice_test_fixture:runner_pawn".into(),
        transform: Transform::from_xyz(1.0, 0.0, 1.0),
        mesh: None,
    }));
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "slice_test_fixture:runner_pawn".into(),
        transform: Transform::from_xyz(8.0, 0.0, 8.0),
        mesh: None,
    }));
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "slice_test_fixture:vending_kiosk".into(),
        transform: Transform::from_xyz(2.0, 0.0, 1.0),
        mesh: None,
    }));
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "slice_test_fixture:rooftop_terminal".into(),
        transform: Transform::from_xyz(9.0, 0.0, 8.0),
        mesh: None,
    }));
    // Pre-existing solid roofs over (8, *, 8) and (9, *, 8).
    sim.enqueue_command(CoreCommand::SetVoxel(SetVoxelCmd {
        pos: VoxelPos::new(8, 4, 8),
        material: 1,
    }));
    sim.enqueue_command(CoreCommand::SetVoxel(SetVoxelCmd {
        pos: VoxelPos::new(9, 4, 8),
        material: 1,
    }));

    // Run 3 ticks completely without `slice-acid-rain` mounted so all spawn/voxel events are long gone!
    for _ in 0..3 {
        sim.sim_tick();
    }

    let ids = sim.entity_ids();
    let exposed_pawn = ids[0];
    let sheltered_pawn = ids[1];

    // NOW hot-mount `slice-acid-rain` mid-game at the tick barrier!
    let cfg = AcidRainConfig {
        seed: 0xBEEF_2077,
        clear_ticks: 1,
        drizzle_ticks: 1,
        downpour_ticks: 4,
        phase_jitter_ticks: 0,
        exposed_mood_penalty: 7.5,
        spark_interval_ticks: 1,
    };
    sim.queue_mount_slice(Box::new(AcidRainSlice::new(cfg)));

    sim.sim_tick(); // Clear (mounted at barrier)
    sim.sim_tick(); // NeonDrizzle
    let downpour_delta = sim.sim_tick(); // AcidDownpour tick 0

    // Immediately detects pre-existing exposed pawn & exposed vending kiosk while protecting
    // pre-existing sheltered pawn & sheltered terminal under pre-existing roofs!
    assert_eq!(downpour_delta.spark_effects.len(), 1);
    assert_eq!(
        downpour_delta.spark_effects[0].position,
        Vec3::new(2.0, 0.0, 1.0)
    );
    assert_eq!(
        sim.entities().get(exposed_pawn).unwrap().expression,
        ExpressionId::Annoyed
    );
    assert_eq!(
        sim.entities().get(sheltered_pawn).unwrap().expression,
        ExpressionId::Neutral
    );

    let needs = recorded_needs.lock().unwrap();
    assert_eq!(needs.len(), 1);
    assert_eq!(needs[0].entity, exposed_pawn);
    assert_eq!(needs[0].delta, -7.5);
}

#[test]
fn unmount_fallback_and_tombstone_restoration_mid_simulation() {
    let mut sim = Simulation::new(SimulationConfig::default());
    let recorded_needs = Arc::new(Mutex::new(Vec::new()));
    sim.mount_slice(Box::new(TagFixtureAndNeedSpySlice::new(Arc::clone(
        &recorded_needs,
    ))))
    .unwrap();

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
        element_id: "slice_test_fixture:runner_pawn".into(),
        transform: Transform::from_xyz(8.0, 0.0, 8.0),
        mesh: None,
    }));
    sim.enqueue_command(CoreCommand::SetVoxel(SetVoxelCmd {
        pos: VoxelPos::new(8, 3, 8),
        material: 1,
    }));

    for _ in 0..3 {
        sim.sim_tick();
    }
    let state_before_unmount = sim.store().get(WEATHER_STATE_KEY).unwrap().unwrap();
    assert_eq!(state_before_unmount.phase, WeatherPhase::NeonDrizzle);
    assert_eq!(state_before_unmount.ticks_in_phase, 1);

    let warnings = sim.preview_slice_removal("slice-acid-rain");
    assert_eq!(warnings.len(), 2);
    assert!(
        warnings
            .iter()
            .all(|w| w.resolved_fallback == CorePrimitive::PropStatic.canonical_id())
    );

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
    assert!(collector.tombstone.is_some());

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

    // Remount a fresh slice instance at the next tick barrier.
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

    // Next tick enters AcidDownpour; sheltered pawn remains protected via WorldQuery.
    sim.sim_tick();
    assert_eq!(
        sim.store().get(WEATHER_STATE_KEY).unwrap().unwrap().phase,
        WeatherPhase::AcidDownpour
    );
    let sheltered_pawn = sim
        .entities()
        .iter()
        .find(|e| e.element_id == "slice_test_fixture:runner_pawn")
        .unwrap();
    assert!(recorded_needs.lock().unwrap().is_empty());
    assert_eq!(sheltered_pawn.expression, ExpressionId::Neutral);
}
