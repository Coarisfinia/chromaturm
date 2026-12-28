//! Click-through Thin Wrapper session controller (`ShellAppSession`).

use std::fmt;

use chromaturm_core::{
    EntityId, PerfSnapshot, RenderDelta, Simulation, SimulationConfig, SliceManifest, SlicesLock,
    VoxelMaterialId, VoxelPos,
};
use lib_render_desc::{MaterialPalette, VoxelPrefabRegistry};

use crate::catalog::SliceCatalog;
use crate::render_consumer::RenderDeltaConsumer;
use crate::renderer::FrameStats;
use crate::ui::{AppScreen, FloorCutawayControl, HudSnapshot, PerfAnalyzerPanel, SliceModalState};
use crate::window::{ShellWindowConfig, VisualScale};

/// Configuration for launching a [`ShellAppSession`].
#[derive(Debug, Clone, PartialEq)]
pub struct ShellSessionConfig {
    pub simulation: SimulationConfig,
    pub window: ShellWindowConfig,
    /// Initial camera distance in world units (defaults to zoomed-out `TacticalVoxel`).
    pub initial_camera_distance: f32,
}

impl Default for ShellSessionConfig {
    fn default() -> Self {
        Self {
            simulation: SimulationConfig::default(),
            window: ShellWindowConfig::default(),
            initial_camera_distance: 28.0,
        }
    }
}

/// Summary returned by [`UiClick::StepFrames`].
#[derive(Debug, Clone, PartialEq)]
pub struct FrameStepSummary {
    pub frames_stepped: u32,
    pub ticks_executed: u64,
    pub deltas_consumed: Vec<RenderDelta>,
    pub interpolation_alpha: f32,
}

/// Typed clean-shutdown report returned by [`UiClick::Quit`].
#[derive(Debug, Clone, PartialEq)]
pub struct SessionExitReport {
    pub final_screen: AppScreen,
    pub total_ticks: u64,
    pub total_frames: u64,
    pub total_deltas_consumed: u64,
    pub active_slices: Vec<&'static str>,
    pub solid_voxel_count: usize,
    pub renderable_count: usize,
    pub final_cutaway_y: i32,
    pub final_visual_scale: VisualScale,
    pub slices_lock: SlicesLock,
    pub slices_lock_toml: String,
}

/// Typed result emitted for every [`UiClick`] dispatched into [`ShellAppSession`].
#[derive(Debug, Clone, PartialEq)]
pub enum ClickOutcome {
    OpenedSliceModal {
        row_count: usize,
    },
    SliceToggled {
        slice_id: String,
        checked: bool,
    },
    EnclaveStarted {
        mounted_slices: Vec<&'static str>,
        spawned_entities: Vec<EntityId>,
    },
    VoxelBuildQueued {
        pos: VoxelPos,
        material: VoxelMaterialId,
    },
    DispenseQueued {
        dispenser: EntityId,
        recipient: EntityId,
        item_element_id: String,
    },
    CutawayUpdated {
        cutaway_y: i32,
    },
    CameraUpdated {
        distance: f32,
        visual_scale: VisualScale,
    },
    PerfAnalyzerToggled {
        visible: bool,
    },
    CommandQueued,
    FramesStepped(FrameStepSummary),
    Exited(SessionExitReport),
}

/// Error returned when a [`UiClick`] is invalid for the current screen or fails validation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionError {
    InvalidScreen {
        action: &'static str,
        expected: AppScreen,
        actual: AppScreen,
    },
    AlreadyExited,
    UnknownSlice(String),
    SliceMount {
        slice_id: String,
        reason: String,
    },
    Store(String),
    InvalidCameraDistance(String),
    InvalidFrameStep(String),
}

impl fmt::Display for SessionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidScreen {
                action,
                expected,
                actual,
            } => write!(
                f,
                "UI action '{action}' requires screen {expected:?}, but active screen is {actual:?}"
            ),
            Self::AlreadyExited => write!(f, "session has already exited"),
            Self::UnknownSlice(id) => write!(f, "unknown slice '{id}' in Slice Changes Modal"),
            Self::SliceMount { slice_id, reason } => {
                write!(f, "failed to mount slice '{slice_id}': {reason}")
            }
            Self::Store(reason) => write!(f, "typed-store error: {reason}"),
            Self::InvalidCameraDistance(reason) => write!(f, "invalid camera distance: {reason}"),
            Self::InvalidFrameStep(reason) => write!(f, "invalid frame step: {reason}"),
        }
    }
}

impl std::error::Error for SessionError {}

#[derive(Debug, Clone)]
struct CandidateMeta {
    manifest: SliceManifest,
    sha256: String,
}

/// Stateful Thin Wrapper application controller wiring UI clicks, slice approval modal,
/// Thin Core simulation, injected [`SliceCatalog`], and `RenderDeltaConsumer`.
#[derive(Debug)]
pub struct ShellAppSession {
    config: ShellSessionConfig,
    catalog: SliceCatalog,
    screen: AppScreen,
    sim: Simulation,
    consumer: RenderDeltaConsumer,
    cutaway: FloorCutawayControl,
    camera_distance: f32,
    visual_scale: VisualScale,
    perf_analyzer_visible: bool,
    slices_lock: SlicesLock,
    pending_candidates: Vec<CandidateMeta>,
    slice_modal: SliceModalState,
    spawned_entities: Vec<EntityId>,
    total_frames: u64,
    exit_report: Option<SessionExitReport>,
}

impl ShellAppSession {
    /// Launches a new Chromaturm shell session on [`AppScreen::Title`] using an injected [`SliceCatalog`].
    pub fn launch(config: ShellSessionConfig, catalog: SliceCatalog) -> Self {
        let cutaway = FloorCutawayControl::default();
        let visual_scale = config
            .window
            .scale_for_camera_distance(config.initial_camera_distance);
        let sim = Simulation::new(config.simulation);
        let consumer = RenderDeltaConsumer::new(cutaway.active_y);
        let camera_distance = config.initial_camera_distance;

        Self {
            config,
            catalog,
            screen: AppScreen::Title,
            sim,
            consumer,
            cutaway,
            camera_distance,
            visual_scale,
            perf_analyzer_visible: false,
            slices_lock: SlicesLock::new(),
            pending_candidates: Vec::new(),
            slice_modal: SliceModalState::default(),
            spawned_entities: Vec::new(),
            total_frames: 0,
            exit_report: None,
        }
    }

    pub const fn screen(&self) -> AppScreen {
        self.screen
    }

    pub fn catalog(&self) -> &SliceCatalog {
        &self.catalog
    }

    pub fn material_palette(&self) -> &MaterialPalette {
        &self.catalog.materials
    }

    pub fn prefab_registry(&self) -> &VoxelPrefabRegistry {
        &self.catalog.prefabs
    }

    pub fn simulation(&self) -> &Simulation {
        &self.sim
    }

    pub fn render_consumer(&self) -> &RenderDeltaConsumer {
        &self.consumer
    }

    pub fn render_consumer_mut(&mut self) -> &mut RenderDeltaConsumer {
        &mut self.consumer
    }

    pub fn slice_modal(&self) -> &SliceModalState {
        &self.slice_modal
    }

    pub fn slices_lock(&self) -> &SlicesLock {
        &self.slices_lock
    }

    pub fn spawned_entities(&self) -> &[EntityId] {
        &self.spawned_entities
    }

    pub const fn camera_distance(&self) -> f32 {
        self.camera_distance
    }

    pub const fn visual_scale(&self) -> VisualScale {
        self.visual_scale
    }

    pub const fn cutaway(&self) -> FloorCutawayControl {
        self.cutaway
    }

    pub const fn perf_analyzer_visible(&self) -> bool {
        self.perf_analyzer_visible
    }

    /// Returns the Thin Core's latest rolling [`PerfSnapshot`].
    pub fn perf_snapshot(&self) -> PerfSnapshot {
        self.sim.perf_snapshot()
    }

    /// Records frame render & remesh metrics from a renderer backend into `RenderDeltaConsumer`.
    pub fn record_frame_stats(&mut self, stats: FrameStats) {
        self.consumer.record_frame_stats(stats);
    }

    /// Records chunk remesh timing into `RenderDeltaConsumer`.
    pub fn record_remesh_us(&mut self, remesh_us: u64, chunks_remeshed: usize) {
        self.consumer.record_remesh_us(remesh_us, chunks_remeshed);
    }

    pub fn exit_report(&self) -> Option<&SessionExitReport> {
        self.exit_report.as_ref()
    }

    /// Builds an immutable HUD view-model snapshot from `RenderDeltaConsumer` and the catalog's
    /// injected telemetry/weather readers (never touching `Simulation::voxels()`).
    pub fn hud_snapshot(&self) -> HudSnapshot {
        let store = self.sim.store();
        let perf_snapshot = self.sim.perf_snapshot();
        HudSnapshot {
            screen: self.screen,
            sim_tick: self.sim.tick(),
            cutaway: self.cutaway,
            camera_distance: self.camera_distance,
            visual_scale: self.visual_scale,
            active_slices: self.sim.active_slice_ids(),
            solid_voxel_count: self.consumer.solid_voxel_count(),
            renderable_count: self.consumer.renderable_count(),
            weather: self.catalog.read_weather(store),
            telemetry: self.catalog.read_telemetry(store),
            perf_analyzer: PerfAnalyzerPanel::from_snapshot(
                self.perf_analyzer_visible,
                &perf_snapshot,
                self.consumer.render_perf(),
            ),
        }
    }
}

mod handlers;

#[cfg(test)]
mod tests;
