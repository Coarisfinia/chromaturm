//! Rolling per-tick performance telemetry, per-slice execution timing, and spike-guard
//! budget checks (Architecture Milestone 4a & Section 7.A).
//!
//! Zero external dependencies and zero `unsafe` code (`unsafe_code = "forbid"`).

use std::collections::{BTreeMap, VecDeque};
use std::error::Error;
use std::fmt;

/// Default rolling window length in simulation ticks (6 seconds at 20 Hz).
pub const DEFAULT_PERF_WINDOW_TICKS: usize = 120;

/// Per-slice soft warning threshold in microseconds (`1.5 ms` per Architecture Section 7.A).
pub const SLICE_SOFT_WARN_US: u64 = 1_500;

/// Default hard p95 tick duration budget in microseconds (`20 ms` for a 20 Hz / 50 ms sim tick).
pub const DEFAULT_MAX_P95_TICK_US: u64 = 20_000;

/// Default hard single-tick spike budget in microseconds (`50 ms` = one full 20 Hz tick).
pub const DEFAULT_MAX_SINGLE_TICK_US: u64 = 50_000;

/// Typed `RenderDelta` volume & world-size telemetry captured for the most recent tick.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RenderDeltaMetrics {
    pub dirty_chunks: usize,
    pub spawned: usize,
    pub transforms: usize,
    pub sparks: usize,
    pub lights: usize,
    pub active_entities: usize,
    pub subpass_count: usize,
}

/// Rolling execution timing and resource telemetry for one active vertical slice.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SlicePerfMetrics {
    pub slice_id: String,
    pub last_us: u64,
    pub p95_us: u64,
    pub max_us: u64,
    /// Cumulative ticks in which this slice exceeded [`SLICE_SOFT_WARN_US`] (`1.5 ms`).
    pub soft_overrun_count: u64,
    /// `true` when this slice's latest or rolling p95 execution exceeded [`SLICE_SOFT_WARN_US`].
    pub soft_warning: bool,
    /// Latest Wasmtime fuel consumed by this slice (0 for in-process native dev slices).
    pub fuel_used: u64,
    /// Latest linear memory footprint in bytes (0 for in-process native dev slices).
    pub memory_bytes: u64,
}

/// Performance spike-guard budget evaluated by [`PerfSnapshot::check_budget`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PerfBudget {
    /// Maximum allowed rolling p95 `sim_tick` duration in microseconds.
    pub max_p95_tick_us: u64,
    /// Maximum allowed single `sim_tick` spike in microseconds within the rolling window.
    pub max_single_tick_us: u64,
    /// Per-slice soft warning threshold in microseconds (defaults to `1_500 us` / `1.5 ms`).
    pub slice_soft_warn_us: u64,
}

impl Default for PerfBudget {
    fn default() -> Self {
        Self {
            max_p95_tick_us: DEFAULT_MAX_P95_TICK_US,
            max_single_tick_us: DEFAULT_MAX_SINGLE_TICK_US,
            slice_soft_warn_us: SLICE_SOFT_WARN_US,
        }
    }
}

/// Detailed diagnostic returned when [`PerfSnapshot::check_budget`] detects a tick-time spike.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PerfBudgetViolation {
    pub tick: u64,
    pub sample_count: usize,
    pub p50_us: u64,
    pub p95_us: u64,
    pub max_us: u64,
    pub budget: PerfBudget,
    pub p95_exceeded: bool,
    pub max_exceeded: bool,
    /// Slices whose rolling p95 or latest tick exceeded `budget.slice_soft_warn_us`: `(slice_id, p95_us, max_us)`.
    pub hot_slices: Vec<(String, u64, u64)>,
}

impl fmt::Display for PerfBudgetViolation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "perf budget violated at tick {} ({} samples): p50={}us, p95={}us (limit {}us), max={}us (limit {}us)",
            self.tick,
            self.sample_count,
            self.p50_us,
            self.p95_us,
            self.budget.max_p95_tick_us,
            self.max_us,
            self.budget.max_single_tick_us,
        )?;
        if !self.hot_slices.is_empty() {
            write!(
                f,
                "; slices exceeding {}us soft warn: ",
                self.budget.slice_soft_warn_us
            )?;
            for (idx, (id, p95, max)) in self.hot_slices.iter().enumerate() {
                if idx > 0 {
                    write!(f, ", ")?;
                }
                write!(f, "{id}(p95={p95}us,max={max}us)")?;
            }
        }
        Ok(())
    }
}

impl Error for PerfBudgetViolation {}

/// Immutable rolling performance telemetry snapshot emitted by [`crate::Simulation::perf_snapshot`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PerfSnapshot {
    /// Most recently completed simulation tick index.
    pub tick: u64,
    /// Number of ticks currently represented in the rolling window (`0..=window_capacity`).
    pub sample_count: usize,
    /// Maximum number of ticks retained in the rolling window.
    pub window_capacity: usize,
    /// Most recent `sim_tick` duration in microseconds.
    pub last_us: u64,
    /// Rolling median (p50) `sim_tick` duration in microseconds.
    pub p50_us: u64,
    /// Rolling 95th-percentile (p95) `sim_tick` duration in microseconds.
    pub p95_us: u64,
    /// Rolling maximum single `sim_tick` duration in microseconds.
    pub max_us: u64,
    /// Most recent tick's `RenderDelta` counts, active entities, and reactive sub-pass count.
    pub delta_counts: RenderDeltaMetrics,
    /// Per-slice timing metrics sorted hottest-first (by `p95_us`, then `max_us`, then `last_us`).
    pub slices: Vec<SlicePerfMetrics>,
}

impl PerfSnapshot {
    /// Validates rolling p95 and max single-tick durations against `budget`.
    pub fn check_budget(&self, budget: &PerfBudget) -> Result<(), PerfBudgetViolation> {
        let p95_exceeded = self.p95_us > budget.max_p95_tick_us;
        let max_exceeded = self.max_us > budget.max_single_tick_us;
        if !p95_exceeded && !max_exceeded {
            return Ok(());
        }

        let hot_slices = self
            .slices
            .iter()
            .filter(|s| {
                s.p95_us > budget.slice_soft_warn_us || s.last_us > budget.slice_soft_warn_us
            })
            .map(|s| (s.slice_id.clone(), s.p95_us, s.max_us))
            .collect();

        Err(PerfBudgetViolation {
            tick: self.tick,
            sample_count: self.sample_count,
            p50_us: self.p50_us,
            p95_us: self.p95_us,
            max_us: self.max_us,
            budget: *budget,
            p95_exceeded,
            max_exceeded,
            hot_slices,
        })
    }

    /// Returns the hottest slice (highest rolling p95/max duration), if any slices have run.
    pub fn hottest_slice(&self) -> Option<&SlicePerfMetrics> {
        self.slices.first()
    }

    /// Returns all slices currently triggering a soft overrun warning against `threshold_us`.
    pub fn soft_warning_slices(&self, threshold_us: u64) -> Vec<&SlicePerfMetrics> {
        self.slices
            .iter()
            .filter(|s| {
                s.last_us > threshold_us || s.p95_us > threshold_us || s.soft_overrun_count > 0
            })
            .collect()
    }

    /// Convenience accessor for the active live entity count recorded on the latest tick.
    pub const fn active_entities(&self) -> usize {
        self.delta_counts.active_entities
    }
}

#[derive(Debug, Clone, Default)]
struct SliceTimingWindow {
    durations_us: VecDeque<u64>,
    soft_overrun_count: u64,
    fuel_used: u64,
    memory_bytes: u64,
}

impl SliceTimingWindow {
    fn push(&mut self, duration_us: u64, window_capacity: usize, soft_warn_us: u64) {
        if self.durations_us.len() >= window_capacity {
            self.durations_us.pop_front();
        }
        self.durations_us.push_back(duration_us);
        if duration_us > soft_warn_us {
            self.soft_overrun_count = self.soft_overrun_count.saturating_add(1);
        }
    }

    fn metrics(&self, slice_id: &str, soft_warn_us: u64) -> SlicePerfMetrics {
        let last_us = self.durations_us.back().copied().unwrap_or(0);
        let p95_us = percentile_us(&self.durations_us, 95, 100);
        let max_us = self.durations_us.iter().copied().max().unwrap_or(0);
        SlicePerfMetrics {
            slice_id: slice_id.to_string(),
            last_us,
            p95_us,
            max_us,
            soft_overrun_count: self.soft_overrun_count,
            soft_warning: last_us > soft_warn_us || p95_us > soft_warn_us,
            fuel_used: self.fuel_used,
            memory_bytes: self.memory_bytes,
        }
    }
}

/// Rolling fixed-window performance tracker owned by [`crate::Simulation`].
#[derive(Debug, Clone)]
pub struct PerfTracker {
    window_capacity: usize,
    soft_warn_us: u64,
    last_tick: u64,
    tick_durations_us: VecDeque<u64>,
    last_delta: RenderDeltaMetrics,
    slices: BTreeMap<String, SliceTimingWindow>,
}

impl Default for PerfTracker {
    fn default() -> Self {
        Self::new(DEFAULT_PERF_WINDOW_TICKS)
    }
}

impl PerfTracker {
    /// Creates a new rolling tracker retaining up to `window_capacity` ticks (clamped to `>= 1`).
    pub fn new(window_capacity: usize) -> Self {
        let cap = window_capacity.max(1);
        Self {
            window_capacity: cap,
            soft_warn_us: SLICE_SOFT_WARN_US,
            last_tick: 0,
            tick_durations_us: VecDeque::with_capacity(cap),
            last_delta: RenderDeltaMetrics::default(),
            slices: BTreeMap::new(),
        }
    }

    pub const fn window_capacity(&self) -> usize {
        self.window_capacity
    }

    /// Clears rolling tick and slice samples while preserving tracked slice registrations.
    pub fn reset(&mut self) {
        self.tick_durations_us.clear();
        self.last_delta = RenderDeltaMetrics::default();
        for win in self.slices.values_mut() {
            win.durations_us.clear();
            win.soft_overrun_count = 0;
        }
    }

    /// Drops rolling telemetry for an unmounted slice so snapshots reflect active slices.
    pub fn remove_slice(&mut self, slice_id: &str) {
        self.slices.remove(slice_id);
    }

    /// Updates reported Wasmtime fuel and linear memory footprint for `slice_id`.
    pub fn record_slice_resource_usage(
        &mut self,
        slice_id: &str,
        fuel_used: u64,
        memory_bytes: u64,
    ) {
        let entry = self
            .slices
            .entry(slice_id.to_string())
            .or_insert_with(|| SliceTimingWindow {
                durations_us: VecDeque::with_capacity(self.window_capacity),
                ..SliceTimingWindow::default()
            });
        entry.fuel_used = fuel_used;
        entry.memory_bytes = memory_bytes;
    }

    /// Records one completed simulation tick's duration, delta counts, and per-slice timings.
    pub fn record_tick(
        &mut self,
        tick: u64,
        total_tick_us: u64,
        delta_counts: RenderDeltaMetrics,
        slice_durations_us: &[(&str, u64)],
    ) {
        self.last_tick = tick;
        if self.tick_durations_us.len() >= self.window_capacity {
            self.tick_durations_us.pop_front();
        }
        self.tick_durations_us.push_back(total_tick_us);
        self.last_delta = delta_counts;

        for &(slice_id, duration_us) in slice_durations_us {
            let entry =
                self.slices
                    .entry(slice_id.to_string())
                    .or_insert_with(|| SliceTimingWindow {
                        durations_us: VecDeque::with_capacity(self.window_capacity),
                        ..SliceTimingWindow::default()
                    });
            entry.push(duration_us, self.window_capacity, self.soft_warn_us);
        }
    }

    /// Computes an immutable [`PerfSnapshot`] with percentiles and slices sorted hottest-first.
    pub fn snapshot(&self) -> PerfSnapshot {
        let last_us = self.tick_durations_us.back().copied().unwrap_or(0);
        let p50_us = percentile_us(&self.tick_durations_us, 50, 100);
        let p95_us = percentile_us(&self.tick_durations_us, 95, 100);
        let max_us = self.tick_durations_us.iter().copied().max().unwrap_or(0);

        let mut slices: Vec<SlicePerfMetrics> = self
            .slices
            .iter()
            .map(|(id, win)| win.metrics(id, self.soft_warn_us))
            .collect();
        slices.sort_by(|a, b| {
            b.p95_us
                .cmp(&a.p95_us)
                .then_with(|| b.max_us.cmp(&a.max_us))
                .then_with(|| b.last_us.cmp(&a.last_us))
                .then_with(|| a.slice_id.cmp(&b.slice_id))
        });

        PerfSnapshot {
            tick: self.last_tick,
            sample_count: self.tick_durations_us.len(),
            window_capacity: self.window_capacity,
            last_us,
            p50_us,
            p95_us,
            max_us,
            delta_counts: self.last_delta,
            slices,
        }
    }
}

/// Deterministic nearest-rank percentile over a rolling sample deque.
fn percentile_us(samples: &VecDeque<u64>, numerator: usize, denominator: usize) -> u64 {
    let len = samples.len();
    if len == 0 {
        return 0;
    }
    let mut sorted: Vec<u64> = samples.iter().copied().collect();
    sorted.sort_unstable();
    let rank = (len * numerator).div_ceil(denominator);
    let idx = rank.saturating_sub(1).min(len - 1);
    sorted[idx]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn computes_rolling_percentiles_eviction_and_hottest_slice_ordering() {
        let mut tracker = PerfTracker::new(5);

        // Push 6 ticks so tick 0 (a huge cold spike of 99_999 us) rolls out of the 5-tick window.
        let tick_samples = [99_999u64, 100, 200, 300, 400, 500];
        for (i, &dur) in tick_samples.iter().enumerate() {
            let hot_slice_us = if i == 5 { 1_800 } else { 200 };
            tracker.record_tick(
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

        // Tight budget fails on max_single_tick_us and p95_us (for 20 samples, 95th = index 18 -> 1000us, max = 45000us).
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

        // Generous budget passes cleanly.
        let relaxed = PerfBudget {
            max_p95_tick_us: 25_000,
            max_single_tick_us: 50_000,
            slice_soft_warn_us: 1_500,
        };
        assert!(snap.check_budget(&relaxed).is_ok());
    }
}
