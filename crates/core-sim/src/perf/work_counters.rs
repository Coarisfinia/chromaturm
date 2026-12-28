//! Deterministic, host-independent per-tick work counters and flake-free budget checks.
//!
//! Unlike wall-clock microsecond timings, these counters produce **identical** values on
//! any CPU architecture or shared CI runner for identical simulation inputs, catching
//! O(N²) loops, chatty bus storms, or accidental full-snapshot regressions with zero flakiness.

use std::collections::VecDeque;
use std::error::Error;
use std::fmt;

/// Deterministic, host-independent work counters captured for a single `sim_tick`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TickWorkCounters {
    /// Total bus events delivered to slices during the tick (Phase 1 + Phase 2 sub-passes).
    pub events_dispatched: u64,
    /// Total [`chromaturm_slice_sdk::CoreCommand`]s applied by the Thin Core during the tick.
    pub commands_applied: u64,
    /// Total staged `TypedStore` writes (sets + removes) committed at tick end.
    pub kv_writes: u64,
    /// Total deterministic bytes committed to `TypedStore` at tick end.
    pub kv_bytes_written: u64,
    /// Deterministic estimated serialized byte size of the [`crate::RenderDelta`] emitted in the tick.
    pub render_delta_bytes: u64,
    /// Sum of per-slice Wasmtime fuel consumed in the tick (`0` for native in-process slices).
    pub wasm_fuel_consumed: u64,
}

/// Rolling `last`, `max`, and integer `mean` (`sum / sample_count`) summary for one
/// deterministic work counter over the active rolling window.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WorkCounterStats {
    pub last: u64,
    pub max: u64,
    pub mean: u64,
}

impl WorkCounterStats {
    pub(crate) fn from_samples(
        samples: &VecDeque<TickWorkCounters>,
        f: fn(&TickWorkCounters) -> u64,
    ) -> Self {
        let len = samples.len() as u64;
        if len == 0 {
            return Self::default();
        }
        let last = samples.back().map_or(0, f);
        let mut max = 0u64;
        let mut sum = 0u128;
        for sample in samples {
            let v = f(sample);
            if v > max {
                max = v;
            }
            sum += u128::from(v);
        }
        let mean = u64::try_from(sum / u128::from(len)).unwrap_or(u64::MAX);
        Self { last, max, mean }
    }
}

/// Rolling `last` / `max` / `mean` summary of all deterministic per-tick work counters
/// over the active rolling window (`DEFAULT_PERF_WINDOW_TICKS = 120`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RollingWorkCounters {
    pub events_dispatched: WorkCounterStats,
    pub commands_applied: WorkCounterStats,
    pub kv_writes: WorkCounterStats,
    pub kv_bytes_written: WorkCounterStats,
    pub render_delta_bytes: WorkCounterStats,
    pub wasm_fuel_consumed: WorkCounterStats,
}

impl RollingWorkCounters {
    pub(crate) fn from_samples(samples: &VecDeque<TickWorkCounters>) -> Self {
        Self {
            events_dispatched: WorkCounterStats::from_samples(samples, |s| s.events_dispatched),
            commands_applied: WorkCounterStats::from_samples(samples, |s| s.commands_applied),
            kv_writes: WorkCounterStats::from_samples(samples, |s| s.kv_writes),
            kv_bytes_written: WorkCounterStats::from_samples(samples, |s| s.kv_bytes_written),
            render_delta_bytes: WorkCounterStats::from_samples(samples, |s| s.render_delta_bytes),
            wasm_fuel_consumed: WorkCounterStats::from_samples(samples, |s| s.wasm_fuel_consumed),
        }
    }

    /// Convenience view of the most recent tick's counters.
    pub const fn last_tick(&self) -> TickWorkCounters {
        TickWorkCounters {
            events_dispatched: self.events_dispatched.last,
            commands_applied: self.commands_applied.last,
            kv_writes: self.kv_writes.last,
            kv_bytes_written: self.kv_bytes_written.last,
            render_delta_bytes: self.render_delta_bytes.last,
            wasm_fuel_consumed: self.wasm_fuel_consumed.last,
        }
    }

    /// Convenience view of the rolling maximum for each counter across the window.
    pub const fn max_tick(&self) -> TickWorkCounters {
        TickWorkCounters {
            events_dispatched: self.events_dispatched.max,
            commands_applied: self.commands_applied.max,
            kv_writes: self.kv_writes.max,
            kv_bytes_written: self.kv_bytes_written.max,
            render_delta_bytes: self.render_delta_bytes.max,
            wasm_fuel_consumed: self.wasm_fuel_consumed.max,
        }
    }

    /// Convenience view of the rolling mean for each counter across the window.
    pub const fn mean_tick(&self) -> TickWorkCounters {
        TickWorkCounters {
            events_dispatched: self.events_dispatched.mean,
            commands_applied: self.commands_applied.mean,
            kv_writes: self.kv_writes.mean,
            kv_bytes_written: self.kv_bytes_written.mean,
            render_delta_bytes: self.render_delta_bytes.mean,
            wasm_fuel_consumed: self.wasm_fuel_consumed.mean,
        }
    }
}

/// Flake-free, host-independent work-per-tick budget evaluated by
/// [`crate::PerfSnapshot::check_work_budget`].
///
/// Any field set to `Some(limit)` is enforced against the corresponding rolling window
/// `max` or `mean` statistic. Leave fields `None` when unbounded.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DeterministicWorkBudget {
    pub max_events_dispatched: Option<u64>,
    pub max_commands_applied: Option<u64>,
    pub max_kv_writes: Option<u64>,
    pub max_kv_bytes_written: Option<u64>,
    pub max_render_delta_bytes: Option<u64>,
    pub max_wasm_fuel_consumed: Option<u64>,
    pub mean_events_dispatched: Option<u64>,
    pub mean_commands_applied: Option<u64>,
    pub mean_kv_writes: Option<u64>,
    pub mean_kv_bytes_written: Option<u64>,
    pub mean_render_delta_bytes: Option<u64>,
    pub mean_wasm_fuel_consumed: Option<u64>,
}

/// One individual deterministic counter cap exceeded during [`DeterministicWorkBudget::check`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WorkBudgetBreach {
    pub counter: &'static str,
    pub metric: &'static str,
    pub observed: u64,
    pub limit: u64,
}

impl fmt::Display for WorkBudgetBreach {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}.{}={} (limit {})",
            self.counter, self.metric, self.observed, self.limit
        )
    }
}

/// Detailed diagnostic returned when [`crate::PerfSnapshot::check_work_budget`] detects
/// one or more deterministic work-counter violations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeterministicWorkBudgetViolation {
    pub tick: u64,
    pub sample_count: usize,
    pub work: RollingWorkCounters,
    pub budget: DeterministicWorkBudget,
    pub breaches: Vec<WorkBudgetBreach>,
}

impl fmt::Display for DeterministicWorkBudgetViolation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "deterministic work budget violated at tick {} ({} samples): ",
            self.tick, self.sample_count
        )?;
        for (idx, breach) in self.breaches.iter().enumerate() {
            if idx > 0 {
                write!(f, ", ")?;
            }
            write!(f, "{breach}")?;
        }
        Ok(())
    }
}

impl Error for DeterministicWorkBudgetViolation {}

impl DeterministicWorkBudget {
    /// Checks `work` against all configured `Some(...)` caps in this budget.
    pub fn check(
        &self,
        tick: u64,
        sample_count: usize,
        work: RollingWorkCounters,
    ) -> Result<(), Box<DeterministicWorkBudgetViolation>> {
        let mut breaches = Vec::new();
        let mut check_one =
            |counter: &'static str, metric: &'static str, observed: u64, limit: Option<u64>| {
                if let Some(cap) = limit
                    && observed > cap
                {
                    breaches.push(WorkBudgetBreach {
                        counter,
                        metric,
                        observed,
                        limit: cap,
                    });
                }
            };

        check_one(
            "events_dispatched",
            "max",
            work.events_dispatched.max,
            self.max_events_dispatched,
        );
        check_one(
            "commands_applied",
            "max",
            work.commands_applied.max,
            self.max_commands_applied,
        );
        check_one("kv_writes", "max", work.kv_writes.max, self.max_kv_writes);
        check_one(
            "kv_bytes_written",
            "max",
            work.kv_bytes_written.max,
            self.max_kv_bytes_written,
        );
        check_one(
            "render_delta_bytes",
            "max",
            work.render_delta_bytes.max,
            self.max_render_delta_bytes,
        );
        check_one(
            "wasm_fuel_consumed",
            "max",
            work.wasm_fuel_consumed.max,
            self.max_wasm_fuel_consumed,
        );

        check_one(
            "events_dispatched",
            "mean",
            work.events_dispatched.mean,
            self.mean_events_dispatched,
        );
        check_one(
            "commands_applied",
            "mean",
            work.commands_applied.mean,
            self.mean_commands_applied,
        );
        check_one(
            "kv_writes",
            "mean",
            work.kv_writes.mean,
            self.mean_kv_writes,
        );
        check_one(
            "kv_bytes_written",
            "mean",
            work.kv_bytes_written.mean,
            self.mean_kv_bytes_written,
        );
        check_one(
            "render_delta_bytes",
            "mean",
            work.render_delta_bytes.mean,
            self.mean_render_delta_bytes,
        );
        check_one(
            "wasm_fuel_consumed",
            "mean",
            work.wasm_fuel_consumed.mean,
            self.mean_wasm_fuel_consumed,
        );

        if breaches.is_empty() {
            Ok(())
        } else {
            Err(Box::new(DeterministicWorkBudgetViolation {
                tick,
                sample_count,
                work,
                budget: *self,
                breaches,
            }))
        }
    }
}
