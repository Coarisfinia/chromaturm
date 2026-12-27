//! Headless integration tests for `slice-pawn-stats` proving:
//! 1. Abstract registration of arbitrary stats (`mood`, `thirst`, RPG attributes `str`/`dex`,
//!    regenerating `health` with negative `decay_per_tick`, and custom stats)
//! 2. Same-tick intra-tick cascade (`thirst` decays -> `StatThresholdCrossed(Low)` ->
//!    thirst plugin penalizes `mood` -> mood driver sets `ExpressionId::Annoyed` in 1 tick!)
//! 3. RPG attributes + permanent/temporary TTL modifier expiration + automatic cleanup on `SliceUnmounted`
//! 4. Cleanly disabling/unmounting a stat slice stops its decay without harming other slices
//! 5. Lossless `save()`/`load()` round-trip + mid-game hot-mount discovery via `WorldQuery`

use chromaturm_core::{
    ContractTopic, CoreCommand, CoreEvent, EXPRESSION_PRIORITY_BASELINE, EntityId, EventTopic,
    ExpressionId, RawTypedStore, SetExpressionCmd, Simulation, SimulationConfig, Slice,
    SpawnEntityCmd, TickOutput, Transform, TypedStore, WorldQuery, decode_contract_events,
};
use lib_stat_contract::{
    ApplyStatModifierCmd, ModifyStatCmd, RegisterStatCmd, RemoveStatModifierCmd, SetStatCmd,
    StatChangedEvent, StatDefinition, StatThresholdCrossedEvent, StatThresholdKind,
    UnregisterStatCmd, entity_stat_snapshot_key,
};
use slice_pawn_stats::PawnStatsSlice;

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
            out.push_contract_command(&RegisterStatCmd(StatDefinition {
                stat_id: "mood".into(),
                display_name: "Mood".into(),
                min_value: 0.0,
                max_value: 100.0,
                default_value: 75.0,
                decay_per_tick: 0.0,
                low_threshold: Some(35.0),
                critical_threshold: Some(15.0),
                high_threshold: Some(80.0),
                owner_slice: self.id().into(),
                tags: vec!["need".into()],
            }));
            self.registered = true;
        }
        for ev in decode_contract_events::<StatChangedEvent>(events)
            .into_iter()
            .flatten()
        {
            if ev.stat_id == "mood" {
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
            out.push_contract_command(&RegisterStatCmd(StatDefinition {
                stat_id: "thirst".into(),
                display_name: "Thirst".into(),
                min_value: 0.0,
                max_value: 100.0,
                default_value: 85.0,
                decay_per_tick: 0.6,
                low_threshold: Some(30.0),
                critical_threshold: Some(10.0),
                high_threshold: None,
                owner_slice: self.id().into(),
                tags: vec!["need".into()],
            }));
            self.registered = true;
        }
        for ev in decode_contract_events::<StatThresholdCrossedEvent>(events)
            .into_iter()
            .flatten()
        {
            if ev.stat_id == "thirst" {
                let delta = match ev.threshold {
                    StatThresholdKind::Low => Some(-10.0),
                    StatThresholdKind::Critical => Some(-20.0),
                    _ => None,
                };
                if let Some(delta) = delta {
                    out.push_contract_command(&ModifyStatCmd {
                        entity: ev.entity,
                        stat_id: "mood".into(),
                        delta,
                    });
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
                // Permanent +5 STR cyberware modifier owned by this slice.
                out.push_contract_command(&ApplyStatModifierCmd {
                    entity,
                    stat_id: "str".into(),
                    modifier_id: "gorilla_arms".into(),
                    flat_delta: 5.0,
                    ttl_ticks: None,
                    owner_slice: self.id().into(),
                });
                // Temporary +4 DEX stim modifier lasting 3 ticks.
                out.push_contract_command(&ApplyStatModifierCmd {
                    entity,
                    stat_id: "dex".into(),
                    modifier_id: "yayo_reflex".into(),
                    flat_delta: 4.0,
                    ttl_ticks: Some(3),
                    owner_slice: self.id().into(),
                });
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
    sim.dispatch_contract_command(&RegisterStatCmd(StatDefinition {
        stat_id: "chrome_heat".into(),
        display_name: "Chrome Heat".into(),
        min_value: 0.0,
        max_value: 50.0,
        default_value: 10.0,
        decay_per_tick: 1.0,
        low_threshold: None,
        critical_threshold: None,
        high_threshold: Some(40.0),
        owner_slice: "slice-custom".into(),
        tags: vec!["thermal".into()],
    }));

    let pawn = spawn_pawn(&mut sim);
    // Tick 1: stats registered and initialized in Tier 3 snapshot.
    sim.sim_tick();
    let snap = sim
        .store()
        .get(entity_stat_snapshot_key(pawn))
        .unwrap()
        .expect("pawn stat snapshot published");
    assert_eq!(snap.value("mood"), Some(75.0));
    assert!(snap.value("thirst").is_some());
    assert!(snap.value("chrome_heat").is_some());

    // Position mood just above Low (40.0) and thirst just above Low (30.4) so next single tick
    // triggers the entire 3-hop intra-tick cascade in 1 tick!
    sim.dispatch_contract_command(&SetStatCmd {
        entity: pawn,
        stat_id: "mood".into(),
        value: 40.0,
    });
    sim.dispatch_contract_command(&SetStatCmd {
        entity: pawn,
        stat_id: "thirst".into(),
        value: 30.4,
    });
    sim.sim_tick();
    assert_eq!(
        sim.entities().get(pawn).unwrap().expression,
        ExpressionId::Neutral
    );

    // SINGLE TICK CASCADE:
    // Phase 1: thirst decays 30.4 -> 29.8 (crosses Low <= 30.0)
    // Phase 2 subpass 0: TestThirstPlugin emits ModifyStatCmd(mood, -10.0)
    // Phase 2 subpass 1: PawnStatsSlice updates mood 40.0 -> 30.0 (crosses Low <= 35.0)
    // Phase 2 subpass 2: TestMoodPlugin emits SetExpression(Annoyed)
    // Phase 3: RenderDelta carries ExpressionId::Annoyed in the SAME tick!
    let cascade_delta = sim.sim_tick();
    let snap_after = sim
        .store()
        .get(entity_stat_snapshot_key(pawn))
        .unwrap()
        .unwrap();
    assert!((snap_after.value("thirst").unwrap() - 29.8).abs() < 1e-4);
    assert!((snap_after.value("mood").unwrap() - 30.0).abs() < 1e-4);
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
fn rpg_attributes_signed_regeneration_ttl_modifiers_and_unmount_cleanup() {
    let mut sim = Simulation::new(SimulationConfig::default());
    sim.mount_slice(Box::new(PawnStatsSlice::new())).unwrap();

    // Register RPG attributes (`str`, `dex`, static decay=0.0) and a regenerating `health`
    // stat (negative decay_per_tick = -2.0 -> regenerates +2.0/tick up to max_value).
    for def in [
        StatDefinition {
            stat_id: "str".into(),
            display_name: "Strength".into(),
            min_value: 1.0,
            max_value: 20.0,
            default_value: 10.0,
            decay_per_tick: 0.0,
            low_threshold: None,
            critical_threshold: None,
            high_threshold: None,
            owner_slice: "slice-rpg".into(),
            tags: vec!["attribute".into()],
        },
        StatDefinition {
            stat_id: "dex".into(),
            display_name: "Dexterity".into(),
            min_value: 1.0,
            max_value: 20.0,
            default_value: 10.0,
            decay_per_tick: 0.0,
            low_threshold: None,
            critical_threshold: None,
            high_threshold: None,
            owner_slice: "slice-rpg".into(),
            tags: vec!["attribute".into()],
        },
        StatDefinition {
            stat_id: "health".into(),
            display_name: "Health".into(),
            min_value: 0.0,
            max_value: 100.0,
            default_value: 80.0,
            decay_per_tick: -2.0, // negative rate = natural regeneration
            low_threshold: Some(25.0),
            critical_threshold: Some(10.0),
            high_threshold: None,
            owner_slice: "slice-rpg".into(),
            tags: vec!["vital".into()],
        },
    ] {
        sim.dispatch_contract_command(&RegisterStatCmd(def));
    }

    let pawn = spawn_pawn(&mut sim);
    // Mount TestStimSlice to apply permanent +5 STR and temporary 3-tick +4 DEX.
    sim.mount_slice(Box::new(TestStimSlice::new())).unwrap();
    sim.sim_tick(); // Tick 1: modifiers applied, health regenerates 80 -> 82.

    let snap = sim
        .store()
        .get(entity_stat_snapshot_key(pawn))
        .unwrap()
        .unwrap();
    assert_eq!(snap.base_value("str"), Some(10.0));
    assert_eq!(snap.value("str"), Some(15.0));
    assert_eq!(snap.get("str").unwrap().active_modifier_count, 1);
    assert_eq!(snap.base_value("dex"), Some(10.0));
    assert_eq!(snap.value("dex"), Some(14.0));
    assert_eq!(snap.get("dex").unwrap().active_modifier_count, 1);
    assert_eq!(snap.value("health"), Some(82.0));

    // Advance 3 ticks: temporary +4 DEX (ttl=3) expires cleanly while permanent +5 STR remains,
    // and health keeps regenerating (+2/tick -> 88.0).
    for _ in 0..3 {
        sim.sim_tick();
    }
    let snap_expired = sim
        .store()
        .get(entity_stat_snapshot_key(pawn))
        .unwrap()
        .unwrap();
    assert_eq!(snap_expired.value("dex"), Some(10.0));
    assert_eq!(snap_expired.get("dex").unwrap().active_modifier_count, 0);
    assert_eq!(snap_expired.value("str"), Some(15.0));
    assert_eq!(snap_expired.value("health"), Some(88.0));

    // Unmount `slice-test-stims`: permanent +5 STR modifier owned by that slice is stripped automatically!
    sim.queue_unmount_slice("slice-test-stims");
    sim.sim_tick();
    let snap_unmounted = sim
        .store()
        .get(entity_stat_snapshot_key(pawn))
        .unwrap()
        .unwrap();
    assert_eq!(snap_unmounted.value("str"), Some(10.0));
    assert_eq!(snap_unmounted.get("str").unwrap().active_modifier_count, 0);

    // Explicit RemoveStatModifierCmd also works for manual removal.
    sim.dispatch_contract_command(&ApplyStatModifierCmd {
        entity: pawn,
        stat_id: "str".into(),
        modifier_id: "exosuit".into(),
        flat_delta: 6.0,
        ttl_ticks: None,
        owner_slice: "slice-gear".into(),
    });
    sim.sim_tick();
    assert_eq!(
        sim.store()
            .get(entity_stat_snapshot_key(pawn))
            .unwrap()
            .unwrap()
            .value("str"),
        Some(16.0)
    );
    sim.dispatch_contract_command(&RemoveStatModifierCmd {
        entity: pawn,
        stat_id: "str".into(),
        modifier_id: "exosuit".into(),
        owner_slice: "slice-gear".into(),
    });
    sim.sim_tick();
    assert_eq!(
        sim.store()
            .get(entity_stat_snapshot_key(pawn))
            .unwrap()
            .unwrap()
            .value("str"),
        Some(10.0)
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
            .value("thirst")
            .is_some()
    );

    // Unmount `slice-test-thirst` -> `slice-pawn-stats` removes `thirst` cleanly,
    // while `mood` remains intact and functional!
    sim.queue_unmount_slice("slice-test-thirst");
    sim.sim_tick();
    let snap = sim
        .store()
        .get(entity_stat_snapshot_key(pawn))
        .unwrap()
        .unwrap();
    assert_eq!(snap.value("thirst"), None);
    assert_eq!(snap.value("mood"), Some(75.0));

    // Mood continues responding to commands with zero errors.
    sim.dispatch_contract_command(&ModifyStatCmd {
        entity: pawn,
        stat_id: "mood".into(),
        delta: 15.0,
    });
    sim.sim_tick();
    let snap2 = sim
        .store()
        .get(entity_stat_snapshot_key(pawn))
        .unwrap()
        .unwrap();
    assert_eq!(snap2.value("mood"), Some(90.0));
    assert_eq!(
        sim.entities().get(pawn).unwrap().expression,
        ExpressionId::Happy
    );

    // Explicit UnregisterStatCmd also works cleanly.
    sim.dispatch_contract_command(&UnregisterStatCmd {
        stat_id: "mood".into(),
        owner_slice: "slice-test-mood".into(),
    });
    sim.sim_tick();
    let snap3 = sim
        .store()
        .get(entity_stat_snapshot_key(pawn))
        .unwrap()
        .unwrap();
    assert_eq!(snap3.value("mood"), None);
}

#[test]
fn lossless_save_load_roundtrip_and_midgame_hot_mount_discovery() {
    let mut sim = Simulation::new(SimulationConfig::default());

    // Spawn a pawn BEFORE `slice-pawn-stats` is mounted!
    let pawn = spawn_pawn(&mut sim);

    // Hot-mount `slice-pawn-stats` mid-game -> discovers existing pawn via WorldQuery!
    sim.queue_mount_slice(Box::new(PawnStatsSlice::new()));
    sim.sim_tick();

    sim.dispatch_contract_command(&RegisterStatCmd(StatDefinition {
        stat_id: "focus".into(),
        display_name: "Focus".into(),
        min_value: 0.0,
        max_value: 100.0,
        default_value: 60.0,
        decay_per_tick: 0.5,
        low_threshold: Some(20.0),
        critical_threshold: None,
        high_threshold: None,
        owner_slice: "slice-focus".into(),
        tags: vec!["mental".into()],
    }));
    sim.dispatch_contract_command(&ApplyStatModifierCmd {
        entity: pawn,
        stat_id: "focus".into(),
        modifier_id: "caffeine".into(),
        flat_delta: 12.0,
        ttl_ticks: Some(5),
        owner_slice: "slice-coffee".into(),
    });
    sim.sim_tick();

    let snap_before = sim
        .store()
        .get(entity_stat_snapshot_key(pawn))
        .unwrap()
        .unwrap();
    assert_eq!(snap_before.base_value("focus"), Some(60.0));
    assert_eq!(snap_before.value("focus"), Some(72.0));
    assert_eq!(snap_before.get("focus").unwrap().active_modifier_count, 1);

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
    assert!((snap_after.base_value("focus").unwrap() - 59.5).abs() < 1e-4);
    assert!((snap_after.value("focus").unwrap() - 71.5).abs() < 1e-4);
    assert_eq!(snap_after.get("focus").unwrap().active_modifier_count, 1);
}

#[test]
fn cross_slice_modifier_and_stat_ownership_cannot_be_hijacked() {
    let mut sim = Simulation::new(SimulationConfig::default());
    sim.mount_slice(Box::new(PawnStatsSlice::new())).unwrap();

    // Original owner registers `"armor"`.
    sim.dispatch_contract_command(&RegisterStatCmd(StatDefinition {
        stat_id: "armor".into(),
        display_name: "Armor".into(),
        min_value: 0.0,
        max_value: 100.0,
        default_value: 20.0,
        decay_per_tick: 0.0,
        low_threshold: None,
        critical_threshold: None,
        high_threshold: None,
        owner_slice: "slice-owner-a".into(),
        tags: vec!["defense".into()],
    }));

    let pawn = spawn_pawn(&mut sim);
    sim.sim_tick();

    // Another slice tries to hijack `"armor"` via RegisterStatCmd -> MUST be rejected!
    sim.dispatch_contract_command(&RegisterStatCmd(StatDefinition {
        stat_id: "armor".into(),
        display_name: "Hijacked Armor".into(),
        min_value: 0.0,
        max_value: 100.0,
        default_value: 99.0,
        decay_per_tick: 5.0,
        low_threshold: None,
        critical_threshold: None,
        high_threshold: None,
        owner_slice: "slice-hijacker".into(),
        tags: vec![],
    }));
    sim.sim_tick();

    // Unregister from hijacker must be ignored; value stays 20.0 (no hijacked decay).
    sim.dispatch_contract_command(&UnregisterStatCmd {
        stat_id: "armor".into(),
        owner_slice: "slice-hijacker".into(),
    });
    sim.sim_tick();
    assert_eq!(
        sim.store()
            .get(entity_stat_snapshot_key(pawn))
            .unwrap()
            .unwrap()
            .value("armor"),
        Some(20.0)
    );

    // Slice A applies modifier `"plate"` (+10.0).
    sim.dispatch_contract_command(&ApplyStatModifierCmd {
        entity: pawn,
        stat_id: "armor".into(),
        modifier_id: "plate".into(),
        flat_delta: 10.0,
        ttl_ticks: None,
        owner_slice: "slice-owner-a".into(),
    });
    sim.sim_tick();
    assert_eq!(
        sim.store()
            .get(entity_stat_snapshot_key(pawn))
            .unwrap()
            .unwrap()
            .value("armor"),
        Some(30.0)
    );

    // Hijacker sends ApplyStatModifierCmd with same `modifier_id` and `ttl_ticks: Some(0)` ->
    // MUST NOT remove Slice A's modifier!
    sim.dispatch_contract_command(&ApplyStatModifierCmd {
        entity: pawn,
        stat_id: "armor".into(),
        modifier_id: "plate".into(),
        flat_delta: 0.0,
        ttl_ticks: Some(0),
        owner_slice: "slice-hijacker".into(),
    });
    sim.sim_tick();
    let snap_after_attempt = sim
        .store()
        .get(entity_stat_snapshot_key(pawn))
        .unwrap()
        .unwrap();
    assert_eq!(snap_after_attempt.value("armor"), Some(30.0));
    assert_eq!(
        snap_after_attempt
            .get("armor")
            .unwrap()
            .active_modifier_count,
        1
    );

    // Slice B applies its own modifier with the same `modifier_id` `"plate"` (+5.0) ->
    // coexists independently without overwriting Slice A's modifier!
    sim.dispatch_contract_command(&ApplyStatModifierCmd {
        entity: pawn,
        stat_id: "armor".into(),
        modifier_id: "plate".into(),
        flat_delta: 5.0,
        ttl_ticks: None,
        owner_slice: "slice-owner-b".into(),
    });
    sim.sim_tick();
    let snap_both = sim
        .store()
        .get(entity_stat_snapshot_key(pawn))
        .unwrap()
        .unwrap();
    assert_eq!(snap_both.value("armor"), Some(35.0));
    assert_eq!(snap_both.get("armor").unwrap().active_modifier_count, 2);

    // Slice B removing its `"plate"` leaves Slice A's `"plate"` intact (30.0).
    sim.dispatch_contract_command(&RemoveStatModifierCmd {
        entity: pawn,
        stat_id: "armor".into(),
        modifier_id: "plate".into(),
        owner_slice: "slice-owner-b".into(),
    });
    sim.sim_tick();
    let snap_a_only = sim
        .store()
        .get(entity_stat_snapshot_key(pawn))
        .unwrap()
        .unwrap();
    assert_eq!(snap_a_only.value("armor"), Some(30.0));
    assert_eq!(snap_a_only.get("armor").unwrap().active_modifier_count, 1);
}
