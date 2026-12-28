use super::*;
use crate::{
    CoreCommand, CoreEvent, EventTopic, RawTypedStore, SetVoxelCmd, Simulation, SimulationConfig,
    Slice, SpawnEntityCmd, TickOutput, Transform, TypedKey, TypedStore, VoxelPos, WorldQuery,
};

#[derive(Debug, Default)]
struct DeterministicProbeSlice {
    tick_counter_key: Option<TypedKey<u64>>,
}

impl DeterministicProbeSlice {
    fn new() -> Self {
        Self {
            tick_counter_key: Some(TypedKey::new("slice_probe", 1)),
        }
    }
}

impl Slice for DeterministicProbeSlice {
    fn id(&self) -> &'static str {
        "slice-probe"
    }

    fn subscriptions(&self) -> &[EventTopic] {
        &[EventTopic::TickStarted, EventTopic::EntityLifecycle]
    }

    fn on_tick(
        &mut self,
        tick: u64,
        events: &[CoreEvent],
        _query: &dyn WorldQuery,
        store: &mut dyn RawTypedStore,
    ) -> TickOutput {
        let mut out = TickOutput::new();
        let key = self.tick_counter_key.unwrap();
        let prev = store.get(key).unwrap().unwrap_or(0);
        store.set(key, &(prev + events.len() as u64)).unwrap();

        if tick == 0
            && events
                .iter()
                .any(|e| matches!(e, CoreEvent::TickStarted(_)))
        {
            out.push_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
                element_id: "core:actor_pawn".into(),
                transform: Transform::from_xyz(1.0, 1.0, 1.0),
                mesh: None,
            }));
            out.push_command(CoreCommand::SetVoxel(SetVoxelCmd {
                pos: VoxelPos::new(0, 0, 0),
                material: 1,
            }));
        }
        out
    }
}

#[test]
fn computes_rolling_percentiles_eviction_and_hottest_slice_ordering() {
    let mut tracker = PerfTracker::new(5);

    // Push 6 ticks so tick 0 (a huge cold spike of 99_999 us) rolls out of the 5-tick window.
    let tick_samples = [99_999u64, 100, 200, 300, 400, 500];
    for (i, &dur) in tick_samples.iter().enumerate() {
        let hot_slice_us = if i == 5 { 1_800 } else { 200 };
        tracker.record_tick_with_work(
            i as u64,
            dur,
            RenderDeltaMetrics {
                dirty_chunks: 1,
                spawned: i,
                transforms: 200,
                sparks: 2,
                lights: 2,
                active_entities: 205,
                subpass_count: 1,
            },
            TickWorkCounters {
                events_dispatched: 10 + i as u64,
                commands_applied: 5 + i as u64,
                kv_writes: 2,
                kv_bytes_written: 64,
                render_delta_bytes: 1_000 * (i as u64 + 1),
                wasm_fuel_consumed: 0,
            },
            &[
                ("slice-alpha", 50),
                ("slice-hot", hot_slice_us),
                ("slice-mid", 120),
            ],
        );
    }

    tracker.record_slice_resource_usage("slice-hot", 42_000, 1_048_576);

    let snap = tracker.snapshot();
    assert_eq!(snap.tick, 5);
    assert_eq!(snap.sample_count, 5);
    assert_eq!(snap.window_capacity, 5);
    assert_eq!(snap.last_us, 500);
    assert_eq!(snap.p50_us, 300);
    assert_eq!(snap.p95_us, 500);
    assert_eq!(snap.max_us, 500);
    assert_eq!(snap.active_entities(), 205);
    assert_eq!(snap.delta_counts.subpass_count, 1);

    // Rolling work counters reflect ticks 1..=5 (tick 0 evicted).
    assert_eq!(snap.work.events_dispatched.last, 15);
    assert_eq!(snap.work.events_dispatched.max, 15);
    assert_eq!(snap.work.events_dispatched.mean, 13);
    assert_eq!(snap.work.commands_applied.last, 10);
    assert_eq!(snap.work.commands_applied.max, 10);
    assert_eq!(snap.work.commands_applied.mean, 8);
    assert_eq!(snap.work.kv_writes.mean, 2);
    assert_eq!(snap.work.kv_bytes_written.mean, 64);
    assert_eq!(snap.work.render_delta_bytes.last, 6_000);
    assert_eq!(snap.work.render_delta_bytes.max, 6_000);
    assert_eq!(snap.work.render_delta_bytes.mean, 4_000);

    // Hottest slice first.
    assert_eq!(snap.slices.len(), 3);
    assert_eq!(snap.slices[0].slice_id, "slice-hot");
    assert_eq!(snap.slices[0].last_us, 1_800);
    assert_eq!(snap.slices[0].max_us, 1_800);
    assert_eq!(snap.slices[0].soft_overrun_count, 1);
    assert!(snap.slices[0].soft_warning);
    assert_eq!(snap.slices[0].fuel_used, 42_000);
    assert_eq!(snap.slices[0].memory_bytes, 1_048_576);
    assert_eq!(snap.slices[1].slice_id, "slice-mid");
    assert_eq!(snap.slices[2].slice_id, "slice-alpha");
    assert_eq!(snap.soft_warning_slices(SLICE_SOFT_WARN_US).len(), 1);
}

#[test]
fn check_budget_detects_p95_and_single_tick_spike_violations() {
    let mut tracker = PerfTracker::new(20);
    for tick in 0..20 {
        let dur = if tick == 19 { 45_000 } else { 1_000 };
        tracker.record_tick(
            tick,
            dur,
            RenderDeltaMetrics::default(),
            &[("slice-spike", dur)],
        );
    }
    let snap = tracker.snapshot();

    let strict = PerfBudget {
        max_p95_tick_us: 2_000,
        max_single_tick_us: 10_000,
        slice_soft_warn_us: 1_500,
    };
    let err = snap
        .check_budget(&strict)
        .expect_err("45ms spike must violate 10ms single-tick budget");
    assert!(!err.p95_exceeded);
    assert!(err.max_exceeded);
    assert_eq!(err.hot_slices.len(), 1);
    assert!(err.to_string().contains("slice-spike"));

    let relaxed = PerfBudget {
        max_p95_tick_us: 25_000,
        max_single_tick_us: 50_000,
        slice_soft_warn_us: 1_500,
    };
    assert!(snap.check_budget(&relaxed).is_ok());
}

#[test]
fn deterministic_work_counters_are_identically_repeatable_across_runs() {
    let run_once = || -> (RollingWorkCounters, Vec<TickWorkCounters>) {
        let mut sim = Simulation::new(SimulationConfig::default());
        sim.mount_slice(Box::new(DeterministicProbeSlice::new()))
            .unwrap();
        let mut per_tick = Vec::new();
        for _ in 0..10 {
            let _ = sim.sim_tick();
            per_tick.push(sim.perf_snapshot().work.last_tick());
        }
        (sim.perf_snapshot().work, per_tick)
    };

    let (summary_a, ticks_a) = run_once();
    let (summary_b, ticks_b) = run_once();

    // Exact bit-for-bit equality across independent runs!
    assert_eq!(ticks_a, ticks_b);
    assert_eq!(summary_a, summary_b);

    // Tick 0 spawned an entity + set a voxel (dirty chunk!), triggering Phase 2 EntitySpawned delivery.
    assert_eq!(ticks_a[0].commands_applied, 2);
    assert!(ticks_a[0].events_dispatched >= 2);
    assert_eq!(ticks_a[0].kv_writes, 1);
    assert!(ticks_a[0].kv_bytes_written > 0);
    assert!(ticks_a[0].render_delta_bytes > 65_000);
    assert_eq!(ticks_a[0].wasm_fuel_consumed, 0);

    // Steady-state ticks 1..9 emit zero dirty chunks and zero commands.
    for tick_work in &ticks_a[1..] {
        assert_eq!(tick_work.commands_applied, 0);
        assert_eq!(tick_work.events_dispatched, 1);
        assert_eq!(tick_work.kv_writes, 1);
        assert!(tick_work.render_delta_bytes < 128);
    }
}

#[test]
fn deterministic_work_budget_detects_all_counter_breaches() {
    let mut tracker = PerfTracker::new(8);
    tracker.record_tick_with_work(
        1,
        120,
        RenderDeltaMetrics::default(),
        TickWorkCounters {
            events_dispatched: 500,
            commands_applied: 250,
            kv_writes: 40,
            kv_bytes_written: 8_192,
            render_delta_bytes: 131_072,
            wasm_fuel_consumed: 900_000,
        },
        &[],
    );
    let snap = tracker.snapshot();

    let passing = DeterministicWorkBudget {
        max_events_dispatched: Some(500),
        max_commands_applied: Some(250),
        max_kv_writes: Some(40),
        max_kv_bytes_written: Some(8_192),
        max_render_delta_bytes: Some(131_072),
        max_wasm_fuel_consumed: Some(900_000),
        mean_events_dispatched: Some(500),
        mean_commands_applied: Some(250),
        mean_kv_writes: Some(40),
        mean_kv_bytes_written: Some(8_192),
        mean_render_delta_bytes: Some(131_072),
        mean_wasm_fuel_consumed: Some(900_000),
    };
    assert!(snap.check_work_budget(&passing).is_ok());

    let strict = DeterministicWorkBudget {
        max_events_dispatched: Some(400),
        max_commands_applied: Some(200),
        max_kv_writes: Some(30),
        max_kv_bytes_written: Some(4_096),
        max_render_delta_bytes: Some(65_536),
        max_wasm_fuel_consumed: Some(500_000),
        mean_events_dispatched: Some(400),
        ..DeterministicWorkBudget::default()
    };
    let violation = snap
        .check_work_budget(&strict)
        .expect_err("strict deterministic work budget must fail");
    assert_eq!(violation.breaches.len(), 7);
    let msg = violation.to_string();
    assert!(msg.contains("events_dispatched.max=500"));
    assert!(msg.contains("commands_applied.max=250"));
    assert!(msg.contains("kv_writes.max=40"));
    assert!(msg.contains("kv_bytes_written.max=8192"));
    assert!(msg.contains("render_delta_bytes.max=131072"));
    assert!(msg.contains("wasm_fuel_consumed.max=900000"));
    assert!(msg.contains("events_dispatched.mean=500"));
}
