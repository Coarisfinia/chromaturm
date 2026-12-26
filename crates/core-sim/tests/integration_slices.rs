//! Headless integration tests validating Thin Core v2 architecture:
//! - Bounded intra-tick reactive sub-passes (1-tick causal chains + depth-3 overflow queueing)
//! - Read-only `WorldQuery` & atomic TTL resource reservations (`TryReserve` / `ReleaseReservation`)
//! - Per-namespace `TypedStore` write isolation, double-buffered reads & v1->v2 schema migration
//! - Prioritized TTL expression stack (mount-order independent)
//! - Atomic tick-barrier mounting, fallback chains, and non-destructive tombstoning

use std::sync::{Arc, Mutex};

use chromaturm_core::{
    CodecError, ContractTopic, CoreCommand, CoreEvent, CorePrimitive, DispenseItemCmd,
    EXPRESSION_PRIORITY_ACUTE, EXPRESSION_PRIORITY_BASELINE, ElementRegistration, EntityId,
    EventTopic, ExpressionId, FallbackChain, ModifyNeedCmd, NeedKind, RawTypedStore,
    ReleaseReservationCmd, SchemaTyped, SetExpressionCmd, SetVoxelCmd, Simulation,
    SimulationConfig, Slice, SliceError, SparkEffectEvent, SpawnEntityCmd, StoreError,
    TAG_ACTOR_PAWN, TickOutput, Transform, TryReserveCmd, TypedKey, TypedStore, Vec3, VoxelPos,
    WorldQuery, decode_contract_commands,
};

const MALFUNCTION_COUNT_KEY: TypedKey<u32> = TypedKey::new("slice_test_reactor", 1);
const RECORDED_MOOD_KEY: TypedKey<f32> = TypedKey::new("slice_test_needs", 1);

/// Test slice A: on Tick 0 spawns vender & runner; on Tick 1 dispenses an item.
#[derive(Debug)]
struct DispenserSlice {
    dispenser_id: Option<EntityId>,
    pawn_id: Option<EntityId>,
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
            )
            .with_tag(TAG_ACTOR_PAWN),
        ]
    }

    fn on_tick(
        &mut self,
        tick: u64,
        events: &[CoreEvent],
        _query: &dyn WorldQuery,
        _store: &mut dyn RawTypedStore,
    ) -> TickOutput {
        let mut out = TickOutput::new();
        let mut saw_tick_started = false;

        for event in events {
            match event {
                CoreEvent::TickStarted(_) => saw_tick_started = true,
                CoreEvent::EntitySpawned(spawned) => {
                    if spawned.element_id == "slice_test_dispenser:vender" {
                        self.dispenser_id = Some(spawned.entity);
                    } else if spawned.element_id == "slice_test_dispenser:runner" {
                        self.pawn_id = Some(spawned.entity);
                    }
                }
                _ => {}
            }
        }

        if !saw_tick_started {
            return out;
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

/// Test slice B: subscribes to `ItemDispensed` and reacts in the SAME tick with
/// `DispatchContract(ModifyNeedCmd)`, `EmitSpark`, `SetExpression(Annoyed, priority=80, ttl=2)`.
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
        _query: &dyn WorldQuery,
        store: &mut dyn RawTypedStore,
    ) -> TickOutput {
        let mut out = TickOutput::new();
        for event in events {
            if let CoreEvent::ItemDispensed(dispensed) = event {
                let count = store.get(MALFUNCTION_COUNT_KEY).unwrap().unwrap_or(0) + 1;
                store.set(MALFUNCTION_COUNT_KEY, &count).unwrap();

                out.push_contract_command(&ModifyNeedCmd {
                    entity: dispensed.recipient,
                    need: NeedKind::Mood,
                    delta: -20.0,
                });
                out.push_command(CoreCommand::EmitSpark(SparkEffectEvent {
                    position: dispensed.position,
                    intensity: 1.0,
                }));
                out.push_command(CoreCommand::SetExpression(SetExpressionCmd::new(
                    dispensed.recipient,
                    ExpressionId::Annoyed,
                    EXPRESSION_PRIORITY_ACUTE,
                    2,
                    self.id(),
                )));
            }
        }
        out
    }
}

/// Test slice C: handles `ModifyNeedCmd` and sets a persistent low-priority `Happy` baseline.
#[derive(Debug)]
struct MiniNeedsSlice {
    mood: f32,
}

impl Default for MiniNeedsSlice {
    fn default() -> Self {
        Self { mood: 100.0 }
    }
}

impl Slice for MiniNeedsSlice {
    fn id(&self) -> &'static str {
        "slice-test-needs"
    }

    fn subscriptions(&self) -> &[EventTopic] {
        &[EventTopic::TickStarted]
    }

    fn handled_contract_commands(&self) -> &[ContractTopic] {
        const COMMANDS: &[ContractTopic] = &[ContractTopic::of_command::<ModifyNeedCmd>()];
        COMMANDS
    }

    fn on_tick(
        &mut self,
        _tick: u64,
        events: &[CoreEvent],
        query: &dyn WorldQuery,
        store: &mut dyn RawTypedStore,
    ) -> TickOutput {
        let mut out = TickOutput::new();
        for cmd in decode_contract_commands::<ModifyNeedCmd>(events)
            .into_iter()
            .flatten()
        {
            if cmd.need == NeedKind::Mood {
                self.mood = (self.mood + cmd.delta).clamp(0.0, 100.0);
                store.set(RECORDED_MOOD_KEY, &self.mood).unwrap();
            }
        }
        if events
            .iter()
            .any(|e| matches!(e, CoreEvent::TickStarted(_)))
        {
            for pawn in query.entities_with_tag(TAG_ACTOR_PAWN) {
                out.push_command(CoreCommand::SetExpression(SetExpressionCmd::new(
                    pawn,
                    ExpressionId::Happy,
                    EXPRESSION_PRIORITY_BASELINE,
                    0,
                    self.id(),
                )));
            }
        }
        out
    }
}

#[test]
fn intra_tick_subpasses_settle_dispense_to_reactor_to_needs_to_expression_in_one_tick() {
    let mut sim = Simulation::new(SimulationConfig::default());
    // Mount Needs AFTER Reactor to also verify prioritized expression stack is mount-order independent!
    sim.mount_slice(Box::new(DispenserSlice::new())).unwrap();
    sim.mount_slice(Box::new(ReactorSlice)).unwrap();
    sim.mount_slice(Box::new(MiniNeedsSlice::default()))
        .unwrap();

    // Tick 0: DispenserSlice spawns vender & runner (and receives EntitySpawned within Tick 0!).
    let delta0 = sim.sim_tick();
    assert_eq!(delta0.tick, 0);
    assert_eq!(delta0.spawned_renderables.len(), 2);

    // Tick 1: DispenserSlice issues DispenseItem -> Phase 2 sub-pass 1 ReactorSlice emits spark,
    // Annoyed (priority 80, ttl=2), and ModifyNeedCmd(-20) -> Phase 2 sub-pass 2 MiniNeedsSlice
    // updates mood to 80.0 -> Phase 3 resolves expression to Annoyed — ALL IN TICK 1!
    let delta1 = sim.sim_tick();
    assert_eq!(delta1.tick, 1);
    assert_eq!(delta1.spark_effects.len(), 1);
    assert_eq!(delta1.spark_effects[0].position, Vec3::new(4.0, 0.0, 2.0));
    assert_eq!(delta1.expression_updates.len(), 1);
    assert_eq!(
        delta1.expression_updates[0].expression,
        ExpressionId::Annoyed
    );

    let runner = sim
        .entities()
        .iter()
        .find(|e| e.element_id == "slice_test_dispenser:runner")
        .expect("runner entity exists");
    assert_eq!(runner.expression, ExpressionId::Annoyed);
    assert_eq!(sim.store().get(MALFUNCTION_COUNT_KEY).unwrap(), Some(1));
    assert_eq!(sim.store().get(RECORDED_MOOD_KEY).unwrap(), Some(80.0));

    // Tick 2: Annoyed burst (ttl=2: active ticks 1 & 2) still overrides MiniNeedsSlice's Happy baseline.
    let delta2 = sim.sim_tick();
    assert!(delta2.expression_updates.is_empty());
    assert_eq!(
        sim.entities()
            .iter()
            .find(|e| e.element_id == "slice_test_dispenser:runner")
            .unwrap()
            .expression,
        ExpressionId::Annoyed
    );

    // Tick 3: TTL expired -> automatically reverts cleanly to MiniNeedsSlice's baseline Happy!
    let delta3 = sim.sim_tick();
    assert_eq!(delta3.expression_updates.len(), 1);
    assert_eq!(delta3.expression_updates[0].expression, ExpressionId::Happy);
    assert_eq!(
        sim.entities()
            .iter()
            .find(|e| e.element_id == "slice_test_dispenser:runner")
            .unwrap()
            .expression,
        ExpressionId::Happy
    );
}

#[derive(Debug)]
struct ReservationSpySlice {
    events: Arc<Mutex<Vec<CoreEvent>>>,
}

impl Slice for ReservationSpySlice {
    fn id(&self) -> &'static str {
        "slice-test-reservation-spy"
    }

    fn subscriptions(&self) -> &[EventTopic] {
        &[EventTopic::Reservation]
    }

    fn on_tick(
        &mut self,
        _tick: u64,
        events: &[CoreEvent],
        _query: &dyn WorldQuery,
        _store: &mut dyn RawTypedStore,
    ) -> TickOutput {
        self.events.lock().unwrap().extend(events.iter().cloned());
        TickOutput::new()
    }
}

#[test]
fn atomic_resource_reservations_enforce_exclusivity_ttl_expiry_and_release() {
    let mut sim = Simulation::new(SimulationConfig::default());
    let spy_events = Arc::new(Mutex::new(Vec::new()));
    sim.mount_slice(Box::new(ReservationSpySlice {
        events: Arc::clone(&spy_events),
    }))
    .unwrap();

    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "core:prop_static".into(),
        transform: Transform::from_xyz(2.0, 0.0, 2.0),
        mesh: None,
    }));
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "core:actor_pawn".into(),
        transform: Transform::from_xyz(1.0, 0.0, 2.0),
        mesh: None,
    }));
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "core:actor_pawn".into(),
        transform: Transform::from_xyz(3.0, 0.0, 2.0),
        mesh: None,
    }));
    sim.sim_tick(); // tick 0

    let ids = sim.entity_ids();
    let target = ids[0];
    let claimant_a = ids[1];
    let claimant_b = ids[2];

    // Verify WorldQuery spatial & tag queries work on Simulation directly.
    assert!(sim.entity_has_tag(claimant_a, TAG_ACTOR_PAWN));
    assert_eq!(
        sim.entities_with_tag(TAG_ACTOR_PAWN),
        vec![claimant_a, claimant_b]
    );
    assert_eq!(
        sim.entities_in_radius(Vec3::new(2.0, 0.0, 2.0), 1.1),
        vec![target, claimant_a, claimant_b]
    );
    assert_eq!(sim.is_reserved(target), None);

    // Tick 1: both claimant_a and claimant_b try to reserve target atomically; claimant_a wins,
    // claimant_b is denied!
    sim.enqueue_command(CoreCommand::TryReserve(TryReserveCmd {
        target,
        claimant: claimant_a,
        ttl_ticks: 2, // active across tick 1 and tick 2, expires at start of tick 3
    }));
    sim.enqueue_command(CoreCommand::TryReserve(TryReserveCmd {
        target,
        claimant: claimant_b,
        ttl_ticks: 2,
    }));
    sim.sim_tick(); // tick 1
    assert_eq!(sim.is_reserved(target), Some(claimant_a));
    {
        let evs = spy_events.lock().unwrap();
        assert!(evs.iter().any(|e| matches!(
            e,
            CoreEvent::ReservationGranted(g) if g.target == target && g.claimant == claimant_a && g.expires_at_tick == 3
        )));
        assert!(evs.iter().any(|e| matches!(
            e,
            CoreEvent::ReservationDenied(d) if d.target == target && d.claimant == claimant_b && d.current_holder == claimant_a
        )));
    }

    // Tick 2: claimant_b cannot release claimant_a's active reservation, and a contending
    // TryReserve during tick 2 is still rejected because expires_at_tick (3) > current_tick (2).
    spy_events.lock().unwrap().clear();
    sim.enqueue_command(CoreCommand::ReleaseReservation(ReleaseReservationCmd {
        target,
        claimant: claimant_b,
    }));
    sim.enqueue_command(CoreCommand::TryReserve(TryReserveCmd {
        target,
        claimant: claimant_b,
        ttl_ticks: 2,
    }));
    sim.sim_tick(); // tick 2
    assert!(spy_events.lock().unwrap().iter().any(|e| matches!(
        e,
        CoreEvent::ReservationDenied(d) if d.target == target && d.claimant == claimant_b && d.current_holder == claimant_a
    )));
    // Now that tick 2 has completed (upcoming tick == 3 == expires_at_tick), lease is due to expire.
    assert_eq!(sim.is_reserved(target), None);

    // Tick 3: lease expired automatically at tick start -> claimant_b can now reserve target!
    spy_events.lock().unwrap().clear();
    sim.enqueue_command(CoreCommand::TryReserve(TryReserveCmd {
        target,
        claimant: claimant_b,
        ttl_ticks: 5,
    }));
    sim.sim_tick(); // tick 3
    assert_eq!(sim.is_reserved(target), Some(claimant_b));
    assert!(spy_events.lock().unwrap().iter().any(|e| matches!(
        e,
        CoreEvent::ReservationGranted(g) if g.target == target && g.claimant == claimant_b
    )));

    // Tick 4: explicit release by claimant_b clears the lease immediately.
    spy_events.lock().unwrap().clear();
    sim.enqueue_command(CoreCommand::ReleaseReservation(ReleaseReservationCmd {
        target,
        claimant: claimant_b,
    }));
    sim.sim_tick(); // tick 4
    assert_eq!(sim.is_reserved(target), None);
    assert!(spy_events.lock().unwrap().iter().any(|e| matches!(
        e,
        CoreEvent::ReservationReleased(r) if r.target == target && r.claimant == claimant_b
    )));
}

#[derive(Debug)]
struct IsolationAndDoubleBufferSlice {
    id: &'static str,
    own_key: TypedKey<u32>,
    peer_key: TypedKey<u32>,
    observed_peer_values: Arc<Mutex<Vec<Option<u32>>>>,
    foreign_write_results: Arc<Mutex<Vec<Result<(), StoreError>>>>,
}

impl Slice for IsolationAndDoubleBufferSlice {
    fn id(&self) -> &'static str {
        self.id
    }

    fn subscriptions(&self) -> &[EventTopic] {
        &[EventTopic::TickStarted]
    }

    fn on_tick(
        &mut self,
        tick: u64,
        events: &[CoreEvent],
        _query: &dyn WorldQuery,
        store: &mut dyn RawTypedStore,
    ) -> TickOutput {
        if !events
            .iter()
            .any(|e| matches!(e, CoreEvent::TickStarted(_)))
        {
            return TickOutput::new();
        }
        // Write own key (allowed).
        store.set(self.own_key, &((tick as u32) + 1)).unwrap();
        // Attempt to write peer's namespace (must fail with PermissionDenied!).
        let err = store.set(self.peer_key, &999);
        self.foreign_write_results.lock().unwrap().push(err);
        // Read peer's key (must see frozen start-of-tick snapshot, NOT peer's mid-tick write!).
        let peer_val = store.get(self.peer_key).unwrap();
        self.observed_peer_values.lock().unwrap().push(peer_val);
        TickOutput::new()
    }
}

#[test]
fn typed_store_enforces_namespace_isolation_and_double_buffered_tick_reads_across_slices() {
    let mut sim = Simulation::new(SimulationConfig::default());
    let key_a = TypedKey::<u32>::new("slice_alpha", 1);
    let key_b = TypedKey::<u32>::new("slice_beta", 1);

    let obs_a = Arc::new(Mutex::new(Vec::new()));
    let obs_b = Arc::new(Mutex::new(Vec::new()));
    let err_a = Arc::new(Mutex::new(Vec::new()));
    let err_b = Arc::new(Mutex::new(Vec::new()));

    sim.mount_slice(Box::new(IsolationAndDoubleBufferSlice {
        id: "slice-alpha",
        own_key: key_a,
        peer_key: key_b,
        observed_peer_values: Arc::clone(&obs_a),
        foreign_write_results: Arc::clone(&err_a),
    }))
    .unwrap();
    sim.mount_slice(Box::new(IsolationAndDoubleBufferSlice {
        id: "slice-beta",
        own_key: key_b,
        peer_key: key_a,
        observed_peer_values: Arc::clone(&obs_b),
        foreign_write_results: Arc::clone(&err_b),
    }))
    .unwrap();

    // Tick 0: alpha writes 1, beta runs AFTER alpha but MUST still read `None` (frozen snapshot)!
    sim.sim_tick();
    assert_eq!(*obs_a.lock().unwrap(), vec![None]);
    assert_eq!(*obs_b.lock().unwrap(), vec![None]);
    assert_eq!(
        *err_a.lock().unwrap(),
        vec![Err(StoreError::PermissionDenied)]
    );
    assert_eq!(
        *err_b.lock().unwrap(),
        vec![Err(StoreError::PermissionDenied)]
    );
    assert_eq!(sim.store().get(key_a).unwrap(), Some(1));
    assert_eq!(sim.store().get(key_b).unwrap(), Some(1));

    // Tick 1: both slices see committed value `Some(1)` symmetrically (no load-order leakage!).
    sim.sim_tick();
    assert_eq!(*obs_a.lock().unwrap(), vec![None, Some(1)]);
    assert_eq!(*obs_b.lock().unwrap(), vec![None, Some(1)]);
    assert_eq!(sim.store().get(key_a).unwrap(), Some(2));
    assert_eq!(sim.store().get(key_b).unwrap(), Some(2));
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct SaveV1(u32);
impl SchemaTyped for SaveV1 {
    const SCHEMA_NAME: &'static str = "chromaturm:slice_mig/state:v1";
    fn encode(&self) -> Vec<u8> {
        self.0.to_le_bytes().to_vec()
    }
    fn decode(bytes: &[u8]) -> Result<Self, CodecError> {
        if bytes.len() != 4 {
            return Err(CodecError::UnexpectedEof);
        }
        Ok(Self(u32::from_le_bytes(bytes.try_into().unwrap())))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct SaveV2(u64);
impl SchemaTyped for SaveV2 {
    const SCHEMA_NAME: &'static str = "chromaturm:slice_mig/state:v2";
    fn encode(&self) -> Vec<u8> {
        self.0.to_le_bytes().to_vec()
    }
    fn decode(bytes: &[u8]) -> Result<Self, CodecError> {
        if bytes.len() != 8 {
            return Err(CodecError::UnexpectedEof);
        }
        Ok(Self(u64::from_le_bytes(bytes.try_into().unwrap())))
    }
}

#[derive(Debug)]
struct MigratingSliceV2;
impl Slice for MigratingSliceV2 {
    fn id(&self) -> &'static str {
        "slice-mig"
    }
    fn subscriptions(&self) -> &[EventTopic] {
        &[]
    }
    fn on_load(&mut self, store: &mut dyn RawTypedStore) -> Result<(), SliceError> {
        // Foreign namespace migration must be denied.
        assert_eq!(
            store.remove_any_schema("slice_other", 1),
            Err(StoreError::PermissionDenied)
        );
        // Own namespace v1 -> v2 migration succeeds cleanly!
        let migrated = store
            .migrate::<SaveV1, SaveV2, _>("slice_mig", 1, |old| SaveV2(u64::from(old.0) * 10))
            .map_err(|e| SliceError::new(e.to_string()))?;
        assert!(migrated);
        Ok(())
    }
    fn on_tick(
        &mut self,
        _tick: u64,
        _events: &[CoreEvent],
        _query: &dyn WorldQuery,
        _store: &mut dyn RawTypedStore,
    ) -> TickOutput {
        TickOutput::new()
    }
}

#[test]
fn slice_on_load_can_migrate_own_v1_typed_store_key_to_v2() {
    let mut sim = Simulation::new(SimulationConfig::default());
    sim.store_mut()
        .set(TypedKey::<SaveV1>::new("slice_mig", 1), &SaveV1(42))
        .unwrap();

    sim.mount_slice(Box::new(MigratingSliceV2)).unwrap();
    assert_eq!(
        sim.store()
            .get(TypedKey::<SaveV2>::new("slice_mig", 1))
            .unwrap(),
        Some(SaveV2(420))
    );
}

#[derive(Debug)]
struct ChainBounceSlice {
    seen_ticks: Arc<Mutex<Vec<u64>>>,
    remaining_bounces: usize,
}

impl Slice for ChainBounceSlice {
    fn id(&self) -> &'static str {
        "slice-chain-bounce"
    }
    fn subscriptions(&self) -> &[EventTopic] {
        &[EventTopic::VoxelChanged]
    }
    fn on_tick(
        &mut self,
        tick: u64,
        events: &[CoreEvent],
        _query: &dyn WorldQuery,
        _store: &mut dyn RawTypedStore,
    ) -> TickOutput {
        let mut out = TickOutput::new();
        for ev in events {
            if let CoreEvent::VoxelChanged(changed) = ev {
                self.seen_ticks.lock().unwrap().push(tick);
                if self.remaining_bounces > 0 {
                    self.remaining_bounces -= 1;
                    out.push_command(CoreCommand::SetVoxel(SetVoxelCmd {
                        pos: VoxelPos::new(changed.pos.x + 1, 0, 0),
                        material: 1,
                    }));
                }
            }
        }
        out
    }
}

#[test]
fn reactive_subpass_overflow_beyond_max_depth_queues_cleanly_for_next_tick() {
    let mut sim = Simulation::new(SimulationConfig::default());
    let seen_ticks = Arc::new(Mutex::new(Vec::new()));
    sim.mount_slice(Box::new(ChainBounceSlice {
        seen_ticks: Arc::clone(&seen_ticks),
        remaining_bounces: 4, // Generates 5 total VoxelChanged events (depth 1, 2, 3 on tick 0 + overflow on tick 1)
    }))
    .unwrap();

    sim.enqueue_command(CoreCommand::SetVoxel(SetVoxelCmd {
        pos: VoxelPos::new(0, 0, 0),
        material: 1,
    }));

    sim.sim_tick(); // tick 0: executes sub-passes 1, 2, 3 -> 3 reactions on tick 0, 4th queues for tick 1
    assert_eq!(*seen_ticks.lock().unwrap(), vec![0, 0, 0]);

    sim.sim_tick(); // tick 1: drains overflow + final bounce on tick 1
    assert_eq!(*seen_ticks.lock().unwrap(), vec![0, 0, 0, 1, 1]);
}

#[test]
fn unmounting_and_remounting_slice_preserves_tombstones_until_restored() {
    let mut sim = Simulation::new(SimulationConfig::default());
    sim.mount_slice(Box::new(DispenserSlice::new())).unwrap();

    sim.sim_tick();
    assert_eq!(sim.entities().len(), 2);

    let warnings = sim.preview_slice_removal("slice-test-dispenser");
    assert_eq!(warnings.len(), 2);

    sim.queue_unmount_slice("slice-test-dispenser");
    sim.sim_tick();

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
