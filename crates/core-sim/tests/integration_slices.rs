//! Headless integration tests validating Thin Core + uniform slice event exchange,
//! atomic tick-barrier mounting, fallback chains, tombstoning, and `TypedStore` safety.

use chromaturm_core::{
    CoreCommand, CoreEvent, CorePrimitive, DispenseItemCmd, ElementRegistration, EventTopic,
    ExpressionChangedEvent, ExpressionId, FallbackChain, ModifyNeedCmd, NeedKind, RawTypedStore,
    Simulation, SimulationConfig, Slice, SparkEffectEvent, SpawnEntityCmd, TickOutput, Transform,
    TypedKey, TypedStore, Vec3,
};

const MALFUNCTION_COUNT_KEY: TypedKey<u32> = TypedKey::new("test_reactor", 1);

/// Test slice A: on Tick 1, dispenses a synth-noodle item from dispenser -> pawn.
#[derive(Debug)]
struct DispenserSlice {
    dispenser_id: Option<chromaturm_core::EntityId>,
    pawn_id: Option<chromaturm_core::EntityId>,
    dispensed: bool,
}

impl DispenserSlice {
    fn new() -> Self {
        Self {
            dispenser_id: None,
            pawn_id: None,
            dispensed: false,
        }
    }
}

impl Slice for DispenserSlice {
    fn id(&self) -> &'static str {
        "slice-test-dispenser"
    }

    fn subscriptions(&self) -> &[EventTopic] {
        &[EventTopic::TickStarted, EventTopic::EntityLifecycle]
    }

    fn registered_elements(&self) -> Vec<ElementRegistration> {
        vec![
            ElementRegistration::new(
                "slice_test_dispenser:vender",
                FallbackChain::builder()
                    .prefer_tag("tag:food_dispenser")
                    .floor(CorePrimitive::PropStatic),
            )
            .with_tag("food_dispenser"),
            ElementRegistration::new(
                "slice_test_dispenser:runner",
                FallbackChain::builder().floor(CorePrimitive::ActorPawn),
            ),
        ]
    }

    fn on_tick(
        &mut self,
        tick: u64,
        events: &[CoreEvent],
        _store: &mut dyn RawTypedStore,
    ) -> TickOutput {
        let mut out = TickOutput::new();

        for event in events {
            if let CoreEvent::EntitySpawned(spawned) = event {
                if spawned.element_id == "slice_test_dispenser:vender" {
                    self.dispenser_id = Some(spawned.entity);
                } else if spawned.element_id == "slice_test_dispenser:runner" {
                    self.pawn_id = Some(spawned.entity);
                }
            }
        }

        if tick == 0 {
            out.push_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
                element_id: "slice_test_dispenser:vender".into(),
                transform: Transform::from_xyz(4.0, 0.0, 2.0),
                mesh: None,
            }));
            out.push_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
                element_id: "slice_test_dispenser:runner".into(),
                transform: Transform::from_xyz(4.0, 0.0, 3.0),
                mesh: None,
            }));
        } else if !self.dispensed
            && let (Some(dispenser), Some(recipient)) = (self.dispenser_id, self.pawn_id)
        {
            self.dispensed = true;
            out.push_command(CoreCommand::DispenseItem(DispenseItemCmd {
                dispenser,
                recipient,
                item_element_id: "slice_test_dispenser:synth_noodles".into(),
            }));
        }

        out
    }
}

/// Test slice B: subscribes to `ItemDispensed` and reacts across ticks with
/// `ModifyNeed`, `EmitSpark`, `SetExpression`, and a `TypedStore` counter update.
#[derive(Debug, Default)]
struct ReactorSlice;

impl Slice for ReactorSlice {
    fn id(&self) -> &'static str {
        "slice-test-reactor"
    }

    fn subscriptions(&self) -> &[EventTopic] {
        &[EventTopic::ItemDispensed]
    }

    fn on_tick(
        &mut self,
        _tick: u64,
        events: &[CoreEvent],
        store: &mut dyn RawTypedStore,
    ) -> TickOutput {
        let mut out = TickOutput::new();
        for event in events {
            if let CoreEvent::ItemDispensed(dispensed) = event {
                let count = store.get(MALFUNCTION_COUNT_KEY).unwrap().unwrap_or(0) + 1;
                store.set(MALFUNCTION_COUNT_KEY, &count).unwrap();

                out.push_command(CoreCommand::ModifyNeed(ModifyNeedCmd {
                    entity: dispensed.recipient,
                    need: NeedKind::Mood,
                    delta: -20.0,
                }));
                out.push_command(CoreCommand::EmitSpark(SparkEffectEvent {
                    position: dispensed.position,
                    intensity: 1.0,
                }));
                out.push_command(CoreCommand::SetExpression(ExpressionChangedEvent {
                    entity: dispensed.recipient,
                    expression: ExpressionId::Annoyed,
                }));
            }
        }
        out
    }
}

#[test]
fn two_slices_exchange_typed_events_across_ticks() {
    let mut sim = Simulation::new(SimulationConfig::default());
    sim.mount_slice(Box::new(DispenserSlice::new())).unwrap();
    sim.mount_slice(Box::new(ReactorSlice)).unwrap();

    // Tick 0: DispenserSlice spawns vender & runner entities.
    let delta0 = sim.sim_tick();
    assert_eq!(delta0.tick, 0);
    assert_eq!(delta0.spawned_renderables.len(), 2);

    // Tick 1: DispenserSlice receives EntitySpawned events and issues DispenseItem.
    let delta1 = sim.sim_tick();
    assert_eq!(delta1.tick, 1);
    assert!(delta1.spark_effects.is_empty());

    // Tick 2: ReactorSlice receives ItemDispensed, reduces Mood by 20, emits spark + Annoyed face.
    let delta2 = sim.sim_tick();
    assert_eq!(delta2.tick, 2);
    assert_eq!(delta2.spark_effects.len(), 1);
    assert_eq!(delta2.spark_effects[0].position, Vec3::new(4.0, 0.0, 2.0));
    assert_eq!(delta2.expression_updates.len(), 1);
    assert_eq!(
        delta2.expression_updates[0].expression,
        ExpressionId::Annoyed
    );

    // Verify Core entity table and Tier 3 TypedStore state.
    let runner = sim
        .entities()
        .iter()
        .find(|e| e.element_id == "slice_test_dispenser:runner")
        .expect("runner entity exists");
    assert_eq!(runner.expression, ExpressionId::Annoyed);
    assert_eq!(runner.needs.get(&NeedKind::Mood), Some(&80.0));
    assert_eq!(sim.store().get(MALFUNCTION_COUNT_KEY).unwrap(), Some(1));
}

#[test]
fn unmounting_and_remounting_slice_preserves_tombstones_until_restored() {
    let mut sim = Simulation::new(SimulationConfig::default());
    sim.mount_slice(Box::new(DispenserSlice::new())).unwrap();

    // Tick 0 spawns the entities owned by slice-test-dispenser.
    sim.sim_tick();
    assert_eq!(sim.entities().len(), 2);

    // Preview removal warns about both elements falling back to Core Primitive Floor.
    let warnings = sim.preview_slice_removal("slice-test-dispenser");
    assert_eq!(warnings.len(), 2);

    // Queue unmount at tick barrier.
    sim.queue_unmount_slice("slice-test-dispenser");
    sim.sim_tick();

    // Entities remain alive with non-destructive tombstones projected onto Core Primitive Floor.
    let vender = sim
        .entities()
        .iter()
        .find(|e| e.element_id == "slice_test_dispenser:vender")
        .unwrap();
    assert_eq!(vender.active_element_id, "core:prop_static");
    assert!(vender.tombstone.is_some());

    let runner = sim
        .entities()
        .iter()
        .find(|e| e.element_id == "slice_test_dispenser:runner")
        .unwrap();
    assert_eq!(runner.active_element_id, "core:actor_pawn");
    assert!(runner.tombstone.is_some());

    // Remount slice at next tick barrier -> tombstones clear and original elements return intact!
    sim.queue_mount_slice(Box::new(DispenserSlice::new()));
    sim.sim_tick();

    let vender_restored = sim
        .entities()
        .iter()
        .find(|e| e.element_id == "slice_test_dispenser:vender")
        .unwrap();
    assert_eq!(
        vender_restored.active_element_id,
        "slice_test_dispenser:vender"
    );
    assert!(vender_restored.tombstone.is_none());
}
