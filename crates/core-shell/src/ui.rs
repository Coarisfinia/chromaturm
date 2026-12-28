//! Step 2 `egui` UI overlay seam (Screens, Typed Click Actions, Floor Cutaway controls,
//! and Slice Changes & Permissions Modal).
//!
//! Slice-agnostic view-models driven exclusively by [`chromaturm_core`] and
//! [`lib_render_desc`] descriptors — zero concrete `slice-*` imports.

use std::collections::BTreeMap;

use chromaturm_core::{
    CoreCommand, EntityId, PerfSnapshot, RenderDeltaMetrics, RiskAssessment, RollingWorkCounters,
    SLICE_SOFT_WARN_US, SliceChangeKind, SlicePerfMetrics, VoxelMaterialId, VoxelPos,
};
use lib_render_desc::WeatherVisualState;

use crate::render_consumer::RenderPerfMetrics;
use crate::window::VisualScale;

/// User-facing screens of Chromaturm's Thin Wrapper UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppScreen {
    /// Initial launch title screen.
    Title,
    /// Risk-tiered Slice Changes & Permissions confirmation modal (Architecture Section 7.B).
    SliceChangesModal,
    /// Active gameplay HUD with build tools, dispenser triggers, cutaway slider, and zoom controls.
    InGameHud,
    /// Clean shutdown state after clicking Quit.
    Exited,
}

/// Strictly typed user clicks and HUD interactions dispatched into [`crate::app_session::ShellAppSession`].
#[derive(Debug, Clone, PartialEq)]
pub enum UiClick {
    /// Click **Start New Enclave** on the Title screen.
    StartNewEnclave,
    /// Toggle a slice checkbox inside the Slice Changes Modal.
    ToggleSlice { slice_id: String },
    /// Click **OK** in the Slice Changes Modal to persist `SlicesLock` and mount approved slices.
    ConfirmSliceModal,
    /// Click to designate a voxel build via the catalog's injected build handler (or `SetVoxel` fallback).
    BuildVoxel {
        pos: VoxelPos,
        material: VoxelMaterialId,
    },
    /// Click to dispense an item from a dispenser entity to a recipient via `CoreCommand::DispenseItem`.
    DispenseItem {
        dispenser: EntityId,
        recipient: EntityId,
        item_element_id: String,
    },
    /// Adjust the HUD Floor Cutaway slider (updates `RenderDeltaConsumer::cutaway_y` with zero CPU remeshing).
    SetCutawayFloor(i32),
    /// Adjust camera zoom distance (switches `VisualScale` between `TacticalVoxel` and `OpticalPbr`).
    SetCameraDistance(f32),
    /// Toggle the in-game Perf Analyzer HUD panel (Milestone 4a).
    TogglePerfAnalyzer,
    /// Dispatch an arbitrary typed [`CoreCommand`] (e.g., entity spawn or Tier 4 contract command)
    /// into the Thin Core event bus.
    DispatchCommand(CoreCommand),
    /// Advance `frames` render frames of duration `dt_seconds` through the fixed-timestep simulation and `RenderDeltaConsumer`.
    StepFrames { frames: u32, dt_seconds: f64 },
    /// Click **Quit** for clean session shutdown.
    Quit,
}

/// Immutable view-model for one row in the `egui` Slice Changes Modal (Architecture Section 7.B).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SliceModalRow {
    pub slice_id: String,
    pub change_kind: SliceChangeKind,
    pub checked: bool,
    pub badge: Option<&'static str>,
    pub added_capabilities: Vec<String>,
}

impl SliceModalRow {
    pub fn from_assessment(assessment: &RiskAssessment) -> Self {
        Self {
            slice_id: assessment.slice_id.clone(),
            change_kind: assessment.change_kind,
            checked: assessment.toggle_default.initial_checked(),
            badge: assessment.badge,
            added_capabilities: assessment
                .permission_diff
                .added
                .iter()
                .map(|c| c.to_canonical_string())
                .collect(),
        }
    }
}

/// View-model for the Slice Changes & Permissions confirmation modal.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SliceModalState {
    pub rows: Vec<SliceModalRow>,
}

impl SliceModalState {
    pub fn new(rows: Vec<SliceModalRow>) -> Self {
        Self { rows }
    }

    pub fn row(&self, slice_id: &str) -> Option<&SliceModalRow> {
        self.rows.iter().find(|r| r.slice_id == slice_id)
    }

    /// Toggles the checkbox for `slice_id`, returning its new `checked` state if found.
    pub fn toggle(&mut self, slice_id: &str) -> Option<bool> {
        let row = self.rows.iter_mut().find(|r| r.slice_id == slice_id)?;
        row.checked = !row.checked;
        Some(row.checked)
    }

    /// Returns slice IDs currently checked ON in deterministic modal display order.
    pub fn checked_slice_ids(&self) -> Vec<&str> {
        self.rows
            .iter()
            .filter(|r| r.checked)
            .map(|r| r.slice_id.as_str())
            .collect()
    }
}

/// Floor cutaway HUD control driving the `cutaway_y` shader uniform (zero CPU remeshing).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FloorCutawayControl {
    pub min_y: i32,
    pub max_y: i32,
    pub active_y: i32,
}

impl FloorCutawayControl {
    /// Clamps `y` into `[min_y, max_y]`, updates `active_y`, and returns the active floor level.
    pub fn set_active_y(&mut self, y: i32) -> i32 {
        self.active_y = y.clamp(self.min_y, self.max_y);
        self.active_y
    }
}

impl Default for FloorCutawayControl {
    fn default() -> Self {
        Self {
            min_y: 0,
            max_y: 64,
            active_y: 16,
        }
    }
}

/// Generic slice-supplied HUD telemetry counters and gauges read via an injected catalog provider.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct HudTelemetry {
    pub counters: BTreeMap<String, u64>,
    pub gauges: BTreeMap<String, f32>,
}

impl HudTelemetry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_counter(&mut self, key: impl Into<String>, value: u64) {
        self.counters.insert(key.into(), value);
    }

    pub fn set_gauge(&mut self, key: impl Into<String>, value: f32) {
        self.gauges.insert(key.into(), value);
    }

    pub fn counter(&self, key: &str) -> Option<u64> {
        self.counters.get(key).copied()
    }

    pub fn gauge(&self, key: &str) -> Option<f32> {
        self.gauges.get(key).copied()
    }
}

/// One per-slice timing & resource row inside [`PerfAnalyzerPanel`], sorted hottest-first.
#[derive(Debug, Clone, PartialEq)]
pub struct PerfAnalyzerSliceRow {
    pub slice_id: String,
    pub last_us: u64,
    pub p95_us: u64,
    pub max_us: u64,
    pub last_ms: f64,
    pub p95_ms: f64,
    pub max_ms: f64,
    pub soft_overrun_count: u64,
    pub soft_warning: bool,
    pub fuel_used: u64,
    pub memory_bytes: u64,
}

impl From<&SlicePerfMetrics> for PerfAnalyzerSliceRow {
    fn from(m: &SlicePerfMetrics) -> Self {
        Self {
            slice_id: m.slice_id.clone(),
            last_us: m.last_us,
            p95_us: m.p95_us,
            max_us: m.max_us,
            last_ms: m.last_us as f64 / 1_000.0,
            p95_ms: m.p95_us as f64 / 1_000.0,
            max_ms: m.max_us as f64 / 1_000.0,
            soft_overrun_count: m.soft_overrun_count,
            soft_warning: m.soft_warning,
            fuel_used: m.fuel_used,
            memory_bytes: m.memory_bytes,
        }
    }
}

/// View-model for the toggleable In-Game Perf Analyzer HUD panel (Architecture Milestone 4a).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PerfAnalyzerPanel {
    pub visible: bool,
    pub tick: u64,
    pub sample_count: usize,
    pub last_tick_us: u64,
    pub p50_tick_us: u64,
    pub p95_tick_us: u64,
    pub max_tick_us: u64,
    pub last_tick_ms: f64,
    pub p50_tick_ms: f64,
    pub p95_tick_ms: f64,
    pub max_tick_ms: f64,
    pub active_entities: usize,
    pub delta_counts: RenderDeltaMetrics,
    /// Host-independent deterministic per-tick work counters (`last` / `max` / `mean`).
    pub work: RollingWorkCounters,
    pub render_perf: RenderPerfMetrics,
    /// Per-slice execution timing rows sorted hottest-first.
    pub slices: Vec<PerfAnalyzerSliceRow>,
    /// Human-readable warnings for slices exceeding the `1.5 ms` soft warning budget.
    pub soft_overrun_warnings: Vec<String>,
}

impl PerfAnalyzerPanel {
    /// Projects a Thin Core [`PerfSnapshot`] and Shell [`RenderPerfMetrics`] into a HUD panel model.
    pub fn from_snapshot(
        visible: bool,
        snapshot: &PerfSnapshot,
        render_perf: RenderPerfMetrics,
    ) -> Self {
        let slices: Vec<PerfAnalyzerSliceRow> = snapshot
            .slices
            .iter()
            .map(PerfAnalyzerSliceRow::from)
            .collect();
        let soft_warn_ms = SLICE_SOFT_WARN_US as f64 / 1_000.0;
        let soft_overrun_warnings: Vec<String> = slices
            .iter()
            .filter(|row| row.soft_warning || row.soft_overrun_count > 0)
            .map(|row| {
                format!(
                    "{}: p95={:.2}ms max={:.2}ms ({} overruns > {:.2}ms)",
                    row.slice_id, row.p95_ms, row.max_ms, row.soft_overrun_count, soft_warn_ms
                )
            })
            .collect();

        Self {
            visible,
            tick: snapshot.tick,
            sample_count: snapshot.sample_count,
            last_tick_us: snapshot.last_us,
            p50_tick_us: snapshot.p50_us,
            p95_tick_us: snapshot.p95_us,
            max_tick_us: snapshot.max_us,
            last_tick_ms: snapshot.last_us as f64 / 1_000.0,
            p50_tick_ms: snapshot.p50_us as f64 / 1_000.0,
            p95_tick_ms: snapshot.p95_us as f64 / 1_000.0,
            max_tick_ms: snapshot.max_us as f64 / 1_000.0,
            active_entities: snapshot.active_entities(),
            delta_counts: snapshot.delta_counts,
            work: snapshot.work,
            render_perf,
            slices,
            soft_overrun_warnings,
        }
    }
}

/// Immutable UI HUD snapshot read by the Thin Wrapper without mutating Core state.
#[derive(Debug, Clone, PartialEq)]
pub struct HudSnapshot {
    pub screen: AppScreen,
    pub sim_tick: u64,
    pub cutaway: FloorCutawayControl,
    pub camera_distance: f32,
    pub visual_scale: VisualScale,
    pub active_slices: Vec<&'static str>,
    pub solid_voxel_count: usize,
    pub renderable_count: usize,
    pub weather: Option<WeatherVisualState>,
    pub telemetry: HudTelemetry,
    pub perf_analyzer: PerfAnalyzerPanel,
}

#[cfg(test)]
mod tests {
    use chromaturm_core::{
        PerfSnapshot, RenderDeltaMetrics, RollingWorkCounters, SLICE_SOFT_WARN_US,
        SlicePerfMetrics, WorkCounterStats,
    };

    use super::*;

    #[test]
    fn perf_analyzer_panel_projects_hottest_slices_and_soft_overrun_warnings() {
        let snap = PerfSnapshot {
            tick: 42,
            sample_count: 20,
            window_capacity: 120,
            last_us: 3_200,
            p50_us: 2_100,
            p95_us: 3_400,
            max_us: 4_500,
            delta_counts: RenderDeltaMetrics {
                dirty_chunks: 2,
                spawned: 0,
                transforms: 205,
                sparks: 1,
                lights: 1,
                active_entities: 210,
                subpass_count: 1,
            },
            work: RollingWorkCounters {
                events_dispatched: WorkCounterStats {
                    last: 420,
                    max: 500,
                    mean: 410,
                },
                commands_applied: WorkCounterStats {
                    last: 210,
                    max: 240,
                    mean: 205,
                },
                kv_writes: WorkCounterStats {
                    last: 215,
                    max: 230,
                    mean: 212,
                },
                kv_bytes_written: WorkCounterStats {
                    last: 12_800,
                    max: 14_000,
                    mean: 12_400,
                },
                render_delta_bytes: WorkCounterStats {
                    last: 18_500,
                    max: 149_000,
                    mean: 22_000,
                },
                wasm_fuel_consumed: WorkCounterStats {
                    last: 165_000,
                    max: 180_000,
                    mean: 160_000,
                },
            },
            slices: vec![
                SlicePerfMetrics {
                    slice_id: "slice-needs".into(),
                    last_us: 1_850,
                    p95_us: 1_900,
                    max_us: 2_100,
                    soft_overrun_count: 3,
                    soft_warning: true,
                    fuel_used: 120_000,
                    memory_bytes: 2_097_152,
                },
                SlicePerfMetrics {
                    slice_id: "slice-movement".into(),
                    last_us: 420,
                    p95_us: 500,
                    max_us: 650,
                    soft_overrun_count: 0,
                    soft_warning: false,
                    fuel_used: 45_000,
                    memory_bytes: 1_048_576,
                },
            ],
        };
        let render_perf = RenderPerfMetrics {
            last_remesh_us: 850,
            last_render_us: 4_100,
            last_dirty_chunks: 2,
            total_chunks_remeshed: 4,
            last_triangles_submitted: 28_000,
            last_dynamic_entities: 210,
            last_active_lights: 64,
        };

        let panel = PerfAnalyzerPanel::from_snapshot(true, &snap, render_perf);
        assert!(panel.visible);
        assert_eq!(panel.tick, 42);
        assert_eq!(panel.active_entities, 210);
        assert!((panel.p50_tick_ms - 2.1).abs() < 1e-6);
        assert!((panel.p95_tick_ms - 3.4).abs() < 1e-6);
        assert!((panel.max_tick_ms - 4.5).abs() < 1e-6);
        assert_eq!(panel.render_perf, render_perf);
        assert_eq!(panel.work, snap.work);
        assert_eq!(panel.work.events_dispatched.max, 500);
        assert_eq!(panel.work.render_delta_bytes.last, 18_500);
        assert_eq!(panel.slices.len(), 2);
        assert_eq!(panel.slices[0].slice_id, "slice-needs");
        assert!(panel.slices[0].soft_warning);
        assert_eq!(panel.slices[0].fuel_used, 120_000);
        assert_eq!(panel.soft_overrun_warnings.len(), 1);
        assert!(panel.soft_overrun_warnings[0].contains("slice-needs"));
        assert!(
            panel.soft_overrun_warnings[0]
                .contains(&format!("{:.2}ms", SLICE_SOFT_WARN_US as f64 / 1_000.0))
        );
    }
}
