//! Headless integration tests for `slice-pawn-stats` proving:
//! 1. Compile-time strictly typed `StatKey<S>` + `define_stat_tag!` registration of arbitrary stats
//!    (`MOOD`, `THIRST`, 3-stat baseline `BANDWIDTH`/`TEMPO`/`STABILITY`, regenerating `HEALTH`, and custom stats)
//! 2. Same-tick intra-tick cascade (`THIRST` decays -> `StatThresholdCrossed(Low)` ->
//!    thirst plugin penalizes `MOOD` -> mood driver sets `ExpressionId::Annoyed` in 1 tick!)
//! 3. Hash-collision rejection when two different `canonical_name`s map to the same `StatId`
//! 4. Baseline stats + permanent/temporary TTL tradeoff modifiers + automatic cleanup on `SliceUnmounted`
//! 5. Cleanly disabling/unmounting a stat slice stops its decay without harming other slices
//! 6. Lossless `save()`/`load()` round-trip + mid-game hot-mount discovery via `WorldQuery`

use chromaturm_core::{
    ContractTopic, CoreCommand, CoreEvent, EXPRESSION_PRIORITY_BASELINE, EntityId, EventTopic,
    ExpressionId, RawTypedStore, SetExpressionCmd, Simulation, SimulationConfig, Slice,
    SpawnEntityCmd, TickOutput, Transform, TypedStore, WorldQuery, decode_contract_events,
};
use lib_stat_contract::tags::{BANDWIDTH, HEALTH, MOOD, STABILITY, TEMPO, THIRST};
use lib_stat_contract::{
    ApplyStatModifierCmd, ModifyStatCmd, RegisterStatCmd, RemoveStatModifierCmd, SetStatCmd,
    StatChangedEvent, StatDefinition, StatThresholdCrossedEvent, StatThresholdKind,
    UnregisterStatCmd, define_stat_tag, entity_stat_snapshot_key,
};
use slice_pawn_stats::PawnStatsSlice;

define_stat_tag!(struct ChromeHeat = "slice_custom:chrome_heat", const CHROME_HEAT);
define_stat_tag!(struct Focus = "slice_focus:focus", const FOCUS);
define_stat_tag!(struct Armor = "slice_owner_a:armor", const ARMOR);

/// Lightweight in-test mood driver plugin exercising `lib-stat-contract` without cross-slice crate deps.
#[derive(Debug, Default)]
struct TestMoodPlugin {
    registered: bool,
}

impl Slice for TestMoodPlugin {
    fn id(&self) -> &'static str {
        "slice-test-mood"
    }

    fn subscriptions(&self) -> &[EventTopic] {
        &[EventTopic::TickStarted]
    }

    fn contract_subscriptions(&self) -> &[ContractTopic] {
        const SUBS: &[ContractTopic] = &[ContractTopic::of::<StatChangedEvent>()];
        SUBS
    }

    fn on_tick(
        &mut self,
        _tick: u64,
        events: &[CoreEvent],
        _query: &dyn WorldQuery,
        _store: &mut dyn RawTypedStore,
    ) -> TickOutput {
        let mut out = TickOutput::new();
        if !self.registered
            && events
                .iter()
                .any(|e| matches!(e, CoreEvent::TickStarted(_)))
        {
            out.push_contract_command(
                &RegisterStatCmd::for_key(MOOD, "Mood", 0.0, 100.0, 75.0, 0.0, self.id())
                    .with_thresholds(Some(35.0), Some(15.0), Some(80.0))
                    .with_tags(["need"]),
            );
            self.registered = true;
        }
        for ev in decode_contract_events::<StatChangedEvent>(events)
            .into_iter()
            .flatten()
        {
            if ev.is(MOOD) {
                let expr = if ev.new_value >= 80.0 {
                    ExpressionId::Happy
                } else if ev.new_value < 35.0 {
                    ExpressionId::Annoyed
                } else {
                    ExpressionId::Neutral
                };
                out.push_command(CoreCommand::SetExpression(SetExpressionCmd::new(
                    ev.entity,
                    expr,
                    EXPRESSION_PRIORITY_BASELINE,
                    0,
                    self.id(),
                )));
            }
        }
        out
    }
}

/// Lightweight in-test thirst plugin exercising `lib-stat-contract` same-tick cascade.
#[derive(Debug, Default)]
struct TestThirstPlugin {
    registered: bool,
}

impl Slice for TestThirstPlugin {
    fn id(&self) -> &'static str {
        "slice-test-thirst"
    }

    fn subscriptions(&self) -> &[EventTopic] {
        &[EventTopic::TickStarted]
    }

    fn contract_subscriptions(&self) -> &[ContractTopic] {
        const SUBS: &[ContractTopic] = &[ContractTopic::of::<StatThresholdCrossedEvent>()];
        SUBS
    }

    fn on_tick(
        &mut self,
        _tick: u64,
        events: &[CoreEvent],
        _query: &dyn WorldQuery,
        _store: &mut dyn RawTypedStore,
    ) -> TickOutput {
        let mut out = TickOutput::new();
        if !self.registered
            && events
                .iter()
                .any(|e| matches!(e, CoreEvent::TickStarted(_)))
        {
            out.push_contract_command(
                &RegisterStatCmd::for_key(THIRST, "Thirst", 0.0, 100.0, 85.0, 0.6, self.id())
                    .with_thresholds(Some(30.0), Some(10.0), None)
                    .with_tags(["need"]),
            );
            self.registered = true;
        }
        for ev in decode_contract_events::<StatThresholdCrossedEvent>(events)
            .into_iter()
            .flatten()
        {
            if ev.is(THIRST) {
                let delta = match ev.threshold {
                    StatThresholdKind::Low => Some(-10.0),
                    StatThresholdKind::Critical => Some(-20.0),
                    _ => None,
                };
                if let Some(delta) = delta {
                    out.push_contract_command(&ModifyStatCmd::new(ev.entity, MOOD, delta));
                }
            }
        }
        out
    }
}

/// Lightweight in-test stim/cyberware slice applying permanent and temporary modifiers.
#[derive(Debug)]
struct TestStimSlice {
    target_pawn: Option<EntityId>,
    applied: bool,
}

impl TestStimSlice {
    fn new() -> Self {
        Self {
            target_pawn: None,
            applied: false,
        }
    }
}

impl Slice for TestStimSlice {
    fn id(&self) -> &'static str {
        "slice-test-stims"
    }

    fn subscriptions(&self) -> &[EventTopic] {
        &[EventTopic::TickStarted]
    }

    fn on_tick(
        &mut self,
        _tick: u64,
        events: &[CoreEvent],
        query: &dyn WorldQuery,
        _store: &mut dyn RawTypedStore,
    ) -> TickOutput {
        let mut out = TickOutput::new();
        if !self.applied
            && events
                .iter()
                .any(|e| matches!(e, CoreEvent::TickStarted(_)))
        {
            let pawn = self.target_pawn.or_else(|| {
                query
                    .entities_with_tag(chromaturm_core::TAG_ACTOR_PAWN)
                    .into_iter()
                    .next()
            });
            if let Some(entity) = pawn {
                // Permanent +5 STABILITY / -3 BANDWIDTH cyberware tradeoff owned by this slice.
                out.push_contract_command(&ApplyStatModifierCmd::new(
                    entity,
                    STABILITY,
                    "dermal_plating",
                    5.0,
                    None,
                    self.id(),
                ));
                out.push_contract_command(&ApplyStatModifierCmd::new(
                    entity,
                    BANDWIDTH,
                    "dermal_load",
                    -3.0,
                    None,
                    self.id(),
                ));
                // Temporary +4 TEMPO stim modifier lasting 3 ticks.
                out.push_contract_command(&ApplyStatModifierCmd::new(
                    entity,
                    TEMPO,
                    "yayo_reflex",
                    4.0,
                    Some(3),
                    self.id(),
                ));
                self.applied = true;
            }
        }
        out
    }
}

fn spawn_pawn(sim: &mut Simulation) -> EntityId {
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "core:actor_pawn".into(),
        transform: Transform::from_xyz(1.0, 0.0, 1.0),
        mesh: None,
    }));
    sim.sim_tick();
    *sim.entity_ids().last().expect("pawn spawned")
}

#[test]
fn abstract_registration_and_same_tick_cascade() {
    let mut sim = Simulation::new(SimulationConfig::default());
    sim.mount_slice(Box::new(PawnStatsSlice::new())).unwrap();
    sim.mount_slice(Box::new(TestMoodPlugin::default()))
        .unwrap();
    sim.mount_slice(Box::new(TestThirstPlugin::default()))
        .unwrap();

    // Register a custom stat (e.g. cyberware heat) directly via Tier 4 contract command.
    sim.dispatch_contract_command(
        &RegisterStatCmd::for_key(
            CHROME_HEAT,
            "Chrome Heat",
            0.0,
            50.0,
            10.0,
            1.0,
            "slice-custom",
        )
        .with_thresholds(None, None, Some(40.0))
        .with_tags(["thermal"]),
    );

    let pawn = spawn_pawn(&mut sim);
    // Tick 1: stats registered and initialized in Tier 3 snapshot.
    sim.sim_tick();
    let snap = sim
        .store()
        .get(entity_stat_snapshot_key(pawn))
        .unwrap()
        .expect("pawn stat snapshot published");
    assert_eq!(snap.effective(MOOD), Some(75.0));
    assert!(snap.effective(THIRST).is_some());
    assert!(snap.effective(CHROME_HEAT).is_some());

    // Position mood just above Low (40.0) and thirst just above Low (30.4) so next single tick
    // triggers the entire 3-hop intra-tick cascade in 1 tick!
    sim.dispatch_contract_command(&SetStatCmd::new(pawn, MOOD, 40.0));
    sim.dispatch_contract_command(&SetStatCmd::new(pawn, THIRST, 30.4));
    sim.sim_tick();
    assert_eq!(
        sim.entities().get(pawn).unwrap().expression,
        ExpressionId::Neutral
    );

    // SINGLE TICK CASCADE:
    // Phase 1: thirst decays 30.4 -> 29.8 (crosses Low <= 30.0)
    // Phase 2 subpass 0: TestThirstPlugin emits ModifyStatCmd(MOOD, -10.0)
    // Phase 2 subpass 1: PawnStatsSlice updates mood 40.0 -> 30.0 (crosses Low <= 35.0)
    // Phase 2 subpass 2: TestMoodPlugin emits SetExpression(Annoyed)
    // Phase 3: RenderDelta carries ExpressionId::Annoyed in the SAME tick!
    let cascade_delta = sim.sim_tick();
    let snap_after = sim
        .store()
        .get(entity_stat_snapshot_key(pawn))
        .unwrap()
        .unwrap();
    assert!((snap_after.effective(THIRST).unwrap() - 29.8).abs() < 1e-4);
    assert!((snap_after.effective(MOOD).unwrap() - 30.0).abs() < 1e-4);
    assert_eq!(
        sim.entities().get(pawn).unwrap().expression,
        ExpressionId::Annoyed
    );
    assert!(
        cascade_delta
            .expression_updates
            .iter()
            .any(|u| u.entity == pawn && u.expression == ExpressionId::Annoyed),
        "entire thirst -> mood -> Annoyed cascade must resolve in 1 single tick"
    );
}

#[test]
fn stat_id_hash_collision_with_different_canonical_name_is_rejected() {
    let mut sim = Simulation::new(SimulationConfig::default());
    sim.mount_slice(Box::new(PawnStatsSlice::new())).unwrap();

    sim.dispatch_contract_command(&RegisterStatCmd::for_key(
        ARMOR,
        "Armor",
        0.0,
        100.0,
        20.0,
        0.0,
        "slice-owner-a",
    ));
    let pawn = spawn_pawn(&mut sim);
    sim.sim_tick();
    assert_eq!(
        sim.store()
            .get(entity_stat_snapshot_key(pawn))
            .unwrap()
            .unwrap()
            .effective(ARMOR),
        Some(20.0)
    );

    // Synthetic hash collision: same `StatId` as `ARMOR`, even same owner, but different `canonical_name`.
    let colliding = StatDefinition {
        stat_id: ARMOR.id(),
        canonical_name: "slice_owner_a:colliding_stat".into(),
        display_name: "Colliding Stat".into(),
        min_value: 0.0,
        max_value: 100.0,
        default_value: 99.0,
        decay_per_tick: 5.0,
        low_threshold: None,
        critical_threshold: None,
        high_threshold: None,
        owner_slice: "slice-owner-a".into(),
        tags: vec![],
        parent_stat_id: None,
        description: String::new(),
        influences: Vec::new(),
    };
    sim.dispatch_contract_command(&RegisterStatCmd(colliding));
    sim.sim_tick();
    sim.sim_tick();

    // Original definition remains intact (no 5.0/tick decay, value stays 20.0).
    assert_eq!(
        sim.store()
            .get(entity_stat_snapshot_key(pawn))
            .unwrap()
            .unwrap()
            .effective(ARMOR),
        Some(20.0)
    );
}

#[test]
fn baseline_stats_signed_regeneration_ttl_modifiers_and_unmount_cleanup() {
    let mut sim = Simulation::new(SimulationConfig::default());
    sim.mount_slice(Box::new(PawnStatsSlice::new())).unwrap();

    // Register 3-stat baseline (`BANDWIDTH`, `TEMPO`, `STABILITY`, 0..=30 default 15.0, static decay=0.0)
    // and a regenerating `HEALTH` stat (negative decay_per_tick = -2.0 -> regenerates +2.0/tick).
    for cmd in [
        RegisterStatCmd::for_key(
            BANDWIDTH,
            "Bandwidth",
            0.0,
            30.0,
            15.0,
            0.0,
            "slice-stat-baseline",
        )
        .with_tags(["baseline"]),
        RegisterStatCmd::for_key(TEMPO, "Tempo", 0.0, 30.0, 15.0, 0.0, "slice-stat-baseline")
            .with_tags(["baseline"]),
        RegisterStatCmd::for_key(
            STABILITY,
            "Stability",
            0.0,
            30.0,
            15.0,
            0.0,
            "slice-stat-baseline",
        )
        .with_tags(["baseline"]),
        RegisterStatCmd::for_key(HEALTH, "Health", 0.0, 100.0, 80.0, -2.0, "slice-vitals")
            .with_thresholds(Some(25.0), Some(10.0), None)
            .with_tags(["vital"]),
    ] {
        sim.dispatch_contract_command(&cmd);
    }

    let pawn = spawn_pawn(&mut sim);
    // Mount TestStimSlice to apply permanent +5 STABILITY / -3 BANDWIDTH and temporary 3-tick +4 TEMPO.
    sim.mount_slice(Box::new(TestStimSlice::new())).unwrap();
    sim.sim_tick(); // Tick 1: modifiers applied, health regenerates 80 -> 82.

    let snap = sim
        .store()
        .get(entity_stat_snapshot_key(pawn))
        .unwrap()
        .unwrap();
    assert_eq!(snap.base(STABILITY), Some(15.0));
    assert_eq!(snap.effective(STABILITY), Some(20.0));
    assert_eq!(snap.get(STABILITY).unwrap().active_modifier_count, 1);
    assert_eq!(snap.base(BANDWIDTH), Some(15.0));
    assert_eq!(snap.effective(BANDWIDTH), Some(12.0));
    assert_eq!(snap.get(BANDWIDTH).unwrap().active_modifier_count, 1);
    assert_eq!(snap.base(TEMPO), Some(15.0));
    assert_eq!(snap.effective(TEMPO), Some(19.0));
    assert_eq!(snap.get(TEMPO).unwrap().active_modifier_count, 1);
    assert_eq!(snap.effective(HEALTH), Some(82.0));

    // Advance 3 ticks: temporary +4 TEMPO (ttl=3) expires cleanly while permanent +5 STABILITY
    // and -3 BANDWIDTH remain, and health keeps regenerating (+2/tick -> 88.0).
    for _ in 0..3 {
        sim.sim_tick();
    }
    let snap_expired = sim
        .store()
        .get(entity_stat_snapshot_key(pawn))
        .unwrap()
        .unwrap();
    assert_eq!(snap_expired.effective(TEMPO), Some(15.0));
    assert_eq!(snap_expired.get(TEMPO).unwrap().active_modifier_count, 0);
    assert_eq!(snap_expired.effective(STABILITY), Some(20.0));
    assert_eq!(snap_expired.effective(BANDWIDTH), Some(12.0));
    assert_eq!(snap_expired.effective(HEALTH), Some(88.0));

    // Unmount `slice-test-stims`: permanent STABILITY & BANDWIDTH modifiers owned by that slice
    // are stripped automatically!
    sim.queue_unmount_slice("slice-test-stims");
    sim.sim_tick();
    let snap_unmounted = sim
        .store()
        .get(entity_stat_snapshot_key(pawn))
        .unwrap()
        .unwrap();
    assert_eq!(snap_unmounted.effective(STABILITY), Some(15.0));
    assert_eq!(
        snap_unmounted.get(STABILITY).unwrap().active_modifier_count,
        0
    );
    assert_eq!(snap_unmounted.effective(BANDWIDTH), Some(15.0));
    assert_eq!(
        snap_unmounted.get(BANDWIDTH).unwrap().active_modifier_count,
        0
    );

    // Explicit RemoveStatModifierCmd also works for manual removal.
    sim.dispatch_contract_command(&ApplyStatModifierCmd::new(
        pawn,
        STABILITY,
        "exosuit",
        6.0,
        None,
        "slice-gear",
    ));
    sim.sim_tick();
    assert_eq!(
        sim.store()
            .get(entity_stat_snapshot_key(pawn))
            .unwrap()
            .unwrap()
            .effective(STABILITY),
        Some(21.0)
    );
    sim.dispatch_contract_command(&RemoveStatModifierCmd::new(
        pawn,
        STABILITY,
        "exosuit",
        "slice-gear",
    ));
    sim.sim_tick();
    assert_eq!(
        sim.store()
            .get(entity_stat_snapshot_key(pawn))
            .unwrap()
            .unwrap()
            .effective(STABILITY),
        Some(15.0)
    );
}

#[test]
fn ceiling_raising_modifier_enables_thirty_plus_and_clamps_back_on_removal_and_expiry() {
    let mut sim = Simulation::new(SimulationConfig::default());
    sim.mount_slice(Box::new(PawnStatsSlice::new())).unwrap();

    sim.dispatch_contract_command(
        &RegisterStatCmd::for_key(
            BANDWIDTH,
            "Bandwidth",
            0.0,
            30.0,
            15.0,
            0.0,
            "slice-stat-baseline",
        )
        .with_tags(["baseline"]),
    );

    let pawn = spawn_pawn(&mut sim);
    sim.sim_tick();
    assert_eq!(
        sim.store()
            .get(entity_stat_snapshot_key(pawn))
            .unwrap()
            .unwrap()
            .effective(BANDWIDTH),
        Some(15.0)
    );

    // (a) A normal +20.0 buff on a 15.0 baseline (0..=30) clamps at 30.0.
    sim.dispatch_contract_command(&ApplyStatModifierCmd::new(
        pawn,
        BANDWIDTH,
        "neural_overclock",
        20.0,
        None,
        "slice-augments",
    ));
    sim.sim_tick();
    assert_eq!(
        sim.store()
            .get(entity_stat_snapshot_key(pawn))
            .unwrap()
            .unwrap()
            .effective(BANDWIDTH),
        Some(30.0)
    );

    // (b) Adding a ceiling-raising modifier (`max_delta: +10.0, flat_delta: 0.0`) lets the
    // existing 15 + 20 = 35.0 reach 35.0 (30+!), and adding `+5.0` flat_delta pushes it to 40.0.
    sim.dispatch_contract_command(
        &ApplyStatModifierCmd::new(
            pawn,
            BANDWIDTH,
            "blackwall_shunt",
            0.0,
            Some(2),
            "slice-endgame",
        )
        .with_max_delta(10.0),
    );
    sim.sim_tick();
    assert_eq!(
        sim.store()
            .get(entity_stat_snapshot_key(pawn))
            .unwrap()
            .unwrap()
            .effective(BANDWIDTH),
        Some(35.0)
    );

    // Updating the ceiling-raising modifier with `flat_delta: +5.0` reaches 40.0 (clamped at 30 + 10).
    sim.dispatch_contract_command(
        &ApplyStatModifierCmd::new(
            pawn,
            BANDWIDTH,
            "blackwall_shunt",
            5.0,
            Some(2),
            "slice-endgame",
        )
        .with_max_delta(10.0),
    );
    sim.sim_tick();
    assert_eq!(
        sim.store()
            .get(entity_stat_snapshot_key(pawn))
            .unwrap()
            .unwrap()
            .effective(BANDWIDTH),
        Some(40.0)
    );

    // Lossless save()/load() preserves `max_delta` and the 40.0 effective value across reload!
    sim.queue_unmount_slice("slice-pawn-stats");
    sim.sim_tick();
    sim.queue_mount_slice(Box::new(PawnStatsSlice::new()));
    sim.sim_tick(); // TTL ticks 2 -> 1
    assert_eq!(
        sim.store()
            .get(entity_stat_snapshot_key(pawn))
            .unwrap()
            .unwrap()
            .effective(BANDWIDTH),
        Some(40.0)
    );

    // (c) Expiring the ceiling-raising modifier (TTL 1 -> 0) clamps effective value cleanly back to 30.0!
    sim.sim_tick();
    assert_eq!(
        sim.store()
            .get(entity_stat_snapshot_key(pawn))
            .unwrap()
            .unwrap()
            .effective(BANDWIDTH),
        Some(30.0)
    );

    // Also verify explicit removal of a permanent ceiling-raising modifier clamps back to 30.0.
    sim.dispatch_contract_command(
        &ApplyStatModifierCmd::new(pawn, BANDWIDTH, "archon_deck", 5.0, None, "slice-endgame")
            .with_max_delta(10.0),
    );
    sim.sim_tick();
    assert_eq!(
        sim.store()
            .get(entity_stat_snapshot_key(pawn))
            .unwrap()
            .unwrap()
            .effective(BANDWIDTH),
        Some(40.0)
    );
    sim.dispatch_contract_command(&RemoveStatModifierCmd::new(
        pawn,
        BANDWIDTH,
        "archon_deck",
        "slice-endgame",
    ));
    sim.sim_tick();
    assert_eq!(
        sim.store()
            .get(entity_stat_snapshot_key(pawn))
            .unwrap()
            .unwrap()
            .effective(BANDWIDTH),
        Some(30.0)
    );
}

#[test]
fn unmounting_stat_slice_stops_decay_without_harming_ledger_or_other_stats() {
    let mut sim = Simulation::new(SimulationConfig::default());
    sim.mount_slice(Box::new(PawnStatsSlice::new())).unwrap();
    sim.mount_slice(Box::new(TestMoodPlugin::default()))
        .unwrap();
    sim.mount_slice(Box::new(TestThirstPlugin::default()))
        .unwrap();

    let pawn = spawn_pawn(&mut sim);
    sim.sim_tick();
    assert!(
        sim.store()
            .get(entity_stat_snapshot_key(pawn))
            .unwrap()
            .unwrap()
            .effective(THIRST)
            .is_some()
    );

    // Unmount `slice-test-thirst` -> `slice-pawn-stats` removes `THIRST` cleanly,
    // while `MOOD` remains intact and functional!
    sim.queue_unmount_slice("slice-test-thirst");
    sim.sim_tick();
    let snap = sim
        .store()
        .get(entity_stat_snapshot_key(pawn))
        .unwrap()
        .unwrap();
    assert_eq!(snap.effective(THIRST), None);
    assert_eq!(snap.effective(MOOD), Some(75.0));

    // Mood continues responding to commands with zero errors.
    sim.dispatch_contract_command(&ModifyStatCmd::new(pawn, MOOD, 15.0));
    sim.sim_tick();
    let snap2 = sim
        .store()
        .get(entity_stat_snapshot_key(pawn))
        .unwrap()
        .unwrap();
    assert_eq!(snap2.effective(MOOD), Some(90.0));
    assert_eq!(
        sim.entities().get(pawn).unwrap().expression,
        ExpressionId::Happy
    );

    // Explicit UnregisterStatCmd also works cleanly.
    sim.dispatch_contract_command(&UnregisterStatCmd::new(MOOD, "slice-test-mood"));
    sim.sim_tick();
    let snap3 = sim
        .store()
        .get(entity_stat_snapshot_key(pawn))
        .unwrap()
        .unwrap();
    assert_eq!(snap3.effective(MOOD), None);
}

#[test]
fn lossless_save_load_roundtrip_and_midgame_hot_mount_discovery() {
    let mut sim = Simulation::new(SimulationConfig::default());

    // Spawn a pawn BEFORE `slice-pawn-stats` is mounted!
    let pawn = spawn_pawn(&mut sim);

    // Hot-mount `slice-pawn-stats` mid-game -> discovers existing pawn via WorldQuery!
    sim.queue_mount_slice(Box::new(PawnStatsSlice::new()));
    sim.sim_tick();

    sim.dispatch_contract_command(
        &RegisterStatCmd::for_key(FOCUS, "Focus", 0.0, 100.0, 60.0, 0.5, "slice-focus")
            .with_thresholds(Some(20.0), None, None)
            .with_tags(["mental"]),
    );
    sim.dispatch_contract_command(&ApplyStatModifierCmd::new(
        pawn,
        FOCUS,
        "caffeine",
        12.0,
        Some(5),
        "slice-coffee",
    ));
    sim.sim_tick();

    let snap_before = sim
        .store()
        .get(entity_stat_snapshot_key(pawn))
        .unwrap()
        .unwrap();
    assert_eq!(snap_before.base(FOCUS), Some(60.0));
    assert_eq!(snap_before.effective(FOCUS), Some(72.0));
    assert_eq!(snap_before.get(FOCUS).unwrap().active_modifier_count, 1);

    // Unmount & remount `slice-pawn-stats` -> Simulation uses save()/load() dormant snapshot!
    sim.queue_unmount_slice("slice-pawn-stats");
    sim.sim_tick();
    sim.queue_mount_slice(Box::new(PawnStatsSlice::new()));
    sim.sim_tick();

    let snap_after = sim
        .store()
        .get(entity_stat_snapshot_key(pawn))
        .unwrap()
        .unwrap();
    // After 1 tick of remount, focus decayed once (60.0 -> 59.5) and caffeine modifier is preserved (+12 -> 71.5)!
    assert!((snap_after.base(FOCUS).unwrap() - 59.5).abs() < 1e-4);
    assert!((snap_after.effective(FOCUS).unwrap() - 71.5).abs() < 1e-4);
    assert_eq!(snap_after.get(FOCUS).unwrap().active_modifier_count, 1);
}

#[test]
fn cross_slice_modifier_and_stat_ownership_cannot_be_hijacked() {
    let mut sim = Simulation::new(SimulationConfig::default());
    sim.mount_slice(Box::new(PawnStatsSlice::new())).unwrap();

    // Original owner registers `ARMOR`.
    sim.dispatch_contract_command(
        &RegisterStatCmd::for_key(ARMOR, "Armor", 0.0, 100.0, 20.0, 0.0, "slice-owner-a")
            .with_tags(["defense"]),
    );

    let pawn = spawn_pawn(&mut sim);
    sim.sim_tick();

    // Another slice tries to hijack `ARMOR` via RegisterStatCmd -> MUST be rejected!
    sim.dispatch_contract_command(&RegisterStatCmd::for_key(
        ARMOR,
        "Hijacked Armor",
        0.0,
        100.0,
        99.0,
        5.0,
        "slice-hijacker",
    ));
    sim.sim_tick();

    // Unregister from hijacker must be ignored; value stays 20.0 (no hijacked decay).
    sim.dispatch_contract_command(&UnregisterStatCmd::new(ARMOR, "slice-hijacker"));
    sim.sim_tick();
    assert_eq!(
        sim.store()
            .get(entity_stat_snapshot_key(pawn))
            .unwrap()
            .unwrap()
            .effective(ARMOR),
        Some(20.0)
    );

    // Slice A applies modifier `"plate"` (+10.0).
    sim.dispatch_contract_command(&ApplyStatModifierCmd::new(
        pawn,
        ARMOR,
        "plate",
        10.0,
        None,
        "slice-owner-a",
    ));
    sim.sim_tick();
    assert_eq!(
        sim.store()
            .get(entity_stat_snapshot_key(pawn))
            .unwrap()
            .unwrap()
            .effective(ARMOR),
        Some(30.0)
    );

    // Hijacker sends ApplyStatModifierCmd with same `modifier_id` and `ttl_ticks: Some(0)` ->
    // MUST NOT remove Slice A's modifier!
    sim.dispatch_contract_command(&ApplyStatModifierCmd::new(
        pawn,
        ARMOR,
        "plate",
        0.0,
        Some(0),
        "slice-hijacker",
    ));
    sim.sim_tick();
    let snap_after_attempt = sim
        .store()
        .get(entity_stat_snapshot_key(pawn))
        .unwrap()
        .unwrap();
    assert_eq!(snap_after_attempt.effective(ARMOR), Some(30.0));
    assert_eq!(
        snap_after_attempt.get(ARMOR).unwrap().active_modifier_count,
        1
    );

    // Slice B applies its own modifier with the same `modifier_id` `"plate"` (+5.0) ->
    // coexists independently without overwriting Slice A's modifier!
    sim.dispatch_contract_command(&ApplyStatModifierCmd::new(
        pawn,
        ARMOR,
        "plate",
        5.0,
        None,
        "slice-owner-b",
    ));
    sim.sim_tick();
    let snap_both = sim
        .store()
        .get(entity_stat_snapshot_key(pawn))
        .unwrap()
        .unwrap();
    assert_eq!(snap_both.effective(ARMOR), Some(35.0));
    assert_eq!(snap_both.get(ARMOR).unwrap().active_modifier_count, 2);

    // Slice B removing its `"plate"` leaves Slice A's `"plate"` intact (30.0).
    sim.dispatch_contract_command(&RemoveStatModifierCmd::new(
        pawn,
        ARMOR,
        "plate",
        "slice-owner-b",
    ));
    sim.sim_tick();
    let snap_a_only = sim
        .store()
        .get(entity_stat_snapshot_key(pawn))
        .unwrap()
        .unwrap();
    assert_eq!(snap_a_only.effective(ARMOR), Some(30.0));
    assert_eq!(snap_a_only.get(ARMOR).unwrap().active_modifier_count, 1);
}

#[test]
fn vertical_ui_projects_baseline_thirty_plus_accordion_details_and_source_cards() {
    use lib_stat_contract::tags::{BANDWIDTH, HEALTH};
    use lib_ui_contract::{UiDock, UiNode, UiSourceCardKind, UiTone};
    use slice_pawn_stats::ui::{item_id_for_stat, project_pawn_stats_panel};
    use slice_pawn_stats::{StatInstance, StatModifier};
    use std::collections::BTreeMap;

    let pawn = EntityId::new(9, 1);
    let mut defs = BTreeMap::new();
    let bw_def = StatDefinition::for_key(
        BANDWIDTH,
        "Bandwidth",
        0.0,
        30.0,
        15.0,
        0.0,
        "slice-stat-baseline",
    )
    .with_tags(["baseline"])
    .with_description("Cognitive & neural throughput.");
    let tempo_def =
        StatDefinition::for_key(TEMPO, "Tempo", 0.0, 30.0, 15.0, 0.0, "slice-stat-baseline")
            .with_tags(["baseline"])
            .with_description("Physical pace and reflex cadence.")
            .with_influences(["Canned Synth-Coffee: +4 Tempo / -3 Stability"]);
    let stab_def = StatDefinition::for_key(
        STABILITY,
        "Stability",
        0.0,
        30.0,
        15.0,
        0.0,
        "slice-stat-baseline",
    )
    .with_tags(["baseline"])
    .with_description("Mental & somatic resilience.")
    .with_influences(["Dermal Nanomesh: +5 Stability / -3 Bandwidth"]);
    let health_def =
        StatDefinition::for_key(HEALTH, "Health", 0.0, 100.0, 100.0, 0.0, "slice-nanomesh")
            .with_tags(["vital"])
            .with_description("Physical tissue integrity.");
    lib_stat_contract::define_stat_tag!(struct TestNanomeshHp = "slice_nanomesh:active");
    lib_stat_contract::define_stat_tag!(struct TestCaffeinated = "slice_coffee:caffeinated");
    const TEST_NANOMESH_HP: lib_stat_contract::StatKey<TestNanomeshHp> =
        lib_stat_contract::StatKey::new();
    const TEST_CAFFEINATED: lib_stat_contract::StatKey<TestCaffeinated> =
        lib_stat_contract::StatKey::new();

    let nanomesh_def = StatDefinition::for_key(
        TEST_NANOMESH_HP,
        "Nanomesh Active",
        0.0,
        30.0,
        30.0,
        0.0,
        "slice-nanomesh",
    )
    .with_tags(["cyberware", "equipment"])
    .with_description("Sub-dermal carbon-weave implant (30 HP durability).")
    .with_influences(["While active: +5 Stability & +2.5 Health/tick regen"]);
    let caffeine_def = StatDefinition::for_key(
        TEST_CAFFEINATED,
        "Caffeinated",
        0.0,
        100.0,
        0.0,
        1.0,
        "slice-coffee",
    )
    .with_tags(["stimulant"])
    .with_description("Active synth-caffeine rush.");

    defs.insert(BANDWIDTH.id(), bw_def);
    defs.insert(TEMPO.id(), tempo_def.clone());
    defs.insert(STABILITY.id(), stab_def);
    defs.insert(HEALTH.id(), health_def);
    defs.insert(nanomesh_def.stat_id, nanomesh_def.clone());
    defs.insert(caffeine_def.stat_id, caffeine_def.clone());

    let mut bw_mods = BTreeMap::new();
    bw_mods.insert(
        ("slice-nanomesh".into(), "nanomesh_bandwidth_load".into()),
        StatModifier {
            modifier_id: "nanomesh_bandwidth_load".into(),
            flat_delta: -3.0,
            max_delta: 0.0,
            remaining_ticks: None,
            owner_slice: "slice-nanomesh".into(),
        },
    );
    let mut tempo_mods = BTreeMap::new();
    tempo_mods.insert(
        ("slice-coffee".into(), "caffeine_tempo_jolt".into()),
        StatModifier {
            modifier_id: "caffeine_tempo_jolt".into(),
            flat_delta: 4.0,
            max_delta: 0.0,
            remaining_ticks: Some(18),
            owner_slice: "slice-coffee".into(),
        },
    );
    tempo_mods.insert(
        ("slice-stat-baseline".into(), "synaptic_overclock".into()),
        StatModifier {
            modifier_id: "synaptic_overclock".into(),
            flat_delta: 13.0,
            max_delta: 6.0,
            remaining_ticks: None,
            owner_slice: "slice-stat-baseline".into(),
        },
    );
    let mut stab_mods = BTreeMap::new();
    stab_mods.insert(
        ("slice-nanomesh".into(), "nanomesh_stability".into()),
        StatModifier {
            modifier_id: "nanomesh_stability".into(),
            flat_delta: 5.0,
            max_delta: 0.0,
            remaining_ticks: None,
            owner_slice: "slice-nanomesh".into(),
        },
    );
    stab_mods.insert(
        ("slice-coffee".into(), "caffeine_jitter".into()),
        StatModifier {
            modifier_id: "caffeine_jitter".into(),
            flat_delta: -3.0,
            max_delta: 0.0,
            remaining_ticks: Some(18),
            owner_slice: "slice-coffee".into(),
        },
    );

    let mut table = BTreeMap::new();
    table.insert(
        BANDWIDTH.id(),
        StatInstance {
            base_value: 15.0,
            modifiers: bw_mods,
            last_effective: 12.0,
        },
    );
    table.insert(
        TEMPO.id(),
        StatInstance {
            base_value: 15.0,
            modifiers: tempo_mods,
            last_effective: 32.0,
        },
    );
    table.insert(
        STABILITY.id(),
        StatInstance {
            base_value: 15.0,
            modifiers: stab_mods,
            last_effective: 17.0,
        },
    );
    table.insert(
        HEALTH.id(),
        StatInstance {
            base_value: 87.0,
            modifiers: BTreeMap::new(),
            last_effective: 87.0,
        },
    );
    table.insert(
        nanomesh_def.stat_id,
        StatInstance {
            base_value: 30.0,
            modifiers: BTreeMap::new(),
            last_effective: 30.0,
        },
    );
    table.insert(
        caffeine_def.stat_id,
        StatInstance {
            base_value: 58.0,
            modifiers: BTreeMap::new(),
            last_effective: 58.0,
        },
    );

    let cmd = project_pawn_stats_panel(pawn, &defs, &table);
    assert_eq!(cmd.panel.panel_id, "pawn-stats");
    assert_eq!(cmd.panel.owner_slice, "slice-pawn-stats");
    assert_eq!(cmd.panel.dock, UiDock::Right);

    // Boolean flag stats (`Nanomesh Active`) and status-timer stats (`Caffeinated`) MUST NOT
    // appear as duplicate StatRow bars!
    let stat_row_labels: Vec<&str> = cmd
        .panel
        .nodes
        .iter()
        .filter_map(|n| match n {
            UiNode::StatRow { label, .. } => Some(label.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(
        stat_row_labels,
        vec!["Bandwidth", "Tempo", "Stability", "Health"]
    );

    let tempo_row = cmd.panel.nodes.iter().find_map(|n| match n {
        UiNode::StatRow {
            item_id,
            label,
            value,
            net_delta,
            base_max,
            effective_max,
            accent_tag,
            detail,
            ..
        } if label == "Tempo" => Some((
            item_id.clone(),
            *value,
            *net_delta,
            *base_max,
            *effective_max,
            *accent_tag,
            detail.clone(),
        )),
        _ => None,
    });
    let (item_id, val, net_delta, base_max, eff_max, tone, detail) =
        tempo_row.expect("Tempo StatRow present");
    assert_eq!(item_id, item_id_for_stat(&tempo_def));
    assert_eq!(val, 32.0);
    assert_eq!(net_delta, 17.0);
    assert_eq!(base_max, 30.0);
    assert_eq!(eff_max, 36.0);
    assert_eq!(tone, UiTone::Magenta);

    let tempo_detail = detail.expect("inline accordion detail attached to Tempo row");
    assert_eq!(tempo_detail.summary, "Physical pace and reflex cadence.");
    assert!(tempo_detail.ceiling_line.contains("30+"));
    assert_eq!(tempo_detail.modifiers.len(), 2);
    assert_eq!(
        tempo_detail.influences,
        vec!["Canned Synth-Coffee: +4 Tempo / -3 Stability"]
    );

    // Unified CONDITIONS & AUGMENTS source cards: Caffeinated (timed), Nanomesh Active (passive
    // augment with NO 1.0/1 bar), and Synaptic Overclock (30+ overclock).
    let cards: Vec<(&str, &UiSourceCardKind, Vec<&str>)> = cmd
        .panel
        .nodes
        .iter()
        .filter_map(|n| match n {
            UiNode::SourceCard {
                title, kind, chips, ..
            } => Some((
                title.as_str(),
                kind,
                chips.iter().map(|c| c.text.as_str()).collect(),
            )),
            _ => None,
        })
        .collect();
    assert_eq!(cards.len(), 3);
    assert_eq!(cards[0].0, "Caffeinated");
    assert!(matches!(
        cards[0].1,
        UiSourceCardKind::TimedCondition {
            remaining_ticks: 18,
            ..
        }
    ));
    assert_eq!(cards[1].0, "Nanomesh Active");
    assert!(matches!(
        cards[1].1,
        UiSourceCardKind::PassiveAugment {
            badge,
            damaged_hp: None
        } if badge == "AUGMENT"
    ));
    assert!(cards[1].2.contains(&"+2.5/t Health"));
    assert_eq!(cards[2].0, "Synaptic Overclock");
    assert!(matches!(
        cards[2].1,
        UiSourceCardKind::PassiveAugment {
            badge,
            damaged_hp: None
        } if badge == "30+ OVERCLOCK"
    ));

    // When Nanomesh durability is damaged (< 30 HP), the card MUST surface damaged_hp = Some((22, 30))
    // so the HUD renders the HP bar + `22 / 30` numbers!
    table.get_mut(&nanomesh_def.stat_id).unwrap().base_value = 22.0;
    let damaged_cmd = project_pawn_stats_panel(pawn, &defs, &table);
    let damaged_card = damaged_cmd.panel.nodes.iter().find_map(|n| match n {
        UiNode::SourceCard { title, kind, .. } if title == "Nanomesh Active" => Some(kind),
        _ => None,
    });
    assert!(matches!(
        damaged_card,
        Some(UiSourceCardKind::PassiveAugment {
            badge,
            damaged_hp: Some((hp, max_hp)),
        }) if badge == "AUGMENT" && (*hp - 22.0).abs() < 1e-4 && (*max_hp - 30.0).abs() < 1e-4
    ));
}

#[test]
fn pawn_stats_emits_remove_panel_when_all_pawns_despawn_and_reregisters_on_spawn() {
    use chromaturm_slice_sdk::{ContractTopic, SliceError, Snapshot, decode_contract_commands};
    use lib_ui_contract::{RegisterUiPanelCmd, RemoveUiPanelCmd};
    use std::sync::{Arc, Mutex};

    #[derive(Debug, Default)]
    struct UiProbe {
        registered: Arc<Mutex<usize>>,
        removed: Arc<Mutex<usize>>,
    }

    impl Slice for UiProbe {
        fn id(&self) -> &'static str {
            "slice-ui-probe"
        }

        fn subscriptions(&self) -> &[EventTopic] {
            &[]
        }

        fn handled_contract_commands(&self) -> &[ContractTopic] {
            const CMDS: &[ContractTopic] = &[
                ContractTopic::of_command::<RegisterUiPanelCmd>(),
                ContractTopic::of_command::<RemoveUiPanelCmd>(),
            ];
            CMDS
        }

        fn on_tick(
            &mut self,
            _tick: u64,
            events: &[CoreEvent],
            _query: &dyn WorldQuery,
            _store: &mut dyn RawTypedStore,
        ) -> TickOutput {
            let regs = decode_contract_commands::<RegisterUiPanelCmd>(events)
                .into_iter()
                .flatten()
                .count();
            let rems = decode_contract_commands::<RemoveUiPanelCmd>(events)
                .into_iter()
                .flatten()
                .count();
            *self.registered.lock().unwrap() += regs;
            *self.removed.lock().unwrap() += rems;
            TickOutput::new()
        }

        fn save(&self) -> Result<Snapshot, SliceError> {
            Ok(Snapshot::new(1, Vec::new()))
        }

        fn load(&mut self, _snapshot: Snapshot) -> Result<(), SliceError> {
            Ok(())
        }
    }

    let registered = Arc::new(Mutex::new(0usize));
    let removed = Arc::new(Mutex::new(0usize));
    let mut sim = Simulation::new(SimulationConfig::default());
    sim.mount_slice(Box::new(PawnStatsSlice::new())).unwrap();
    sim.mount_slice(Box::new(UiProbe {
        registered: Arc::clone(&registered),
        removed: Arc::clone(&removed),
    }))
    .unwrap();

    sim.dispatch_contract_command(&RegisterStatCmd::for_key(
        TEMPO,
        "Tempo",
        0.0,
        30.0,
        15.0,
        0.0,
        "slice-stat-baseline",
    ));
    let pawn = spawn_pawn(&mut sim);
    sim.sim_tick();
    assert_eq!(*registered.lock().unwrap(), 1);
    assert_eq!(*removed.lock().unwrap(), 0);

    // Despawn the only pawn -> PawnStatsSlice must emit RemoveUiPanelCmd cleanly!
    sim.enqueue_command(CoreCommand::DespawnEntity(pawn));
    sim.sim_tick();
    assert_eq!(*removed.lock().unwrap(), 1);

    // Subsequent empty tick must NOT spam RemoveUiPanelCmd again.
    sim.sim_tick();
    assert_eq!(*removed.lock().unwrap(), 1);

    // Spawning a new pawn re-registers the panel cleanly!
    let _pawn2 = spawn_pawn(&mut sim);
    sim.sim_tick();
    assert_eq!(*registered.lock().unwrap(), 2);
}
