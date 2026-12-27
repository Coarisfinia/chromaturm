//! Click-through Thin Wrapper session controller (`ShellAppSession`).
//!
//! Drives the exact user-facing screen flow (`Title` -> `SliceChangesModal` ->
//! `InGameHud` -> `Exited`) using strictly typed [`UiClick`] actions and a
//! dependency-injected [`SliceCatalog`]. Every gameplay action flows through the
//! Thin Core (`Simulation`), Central Event Bus, Tier 3 `TypedStore`, and typed
//! `RenderDelta` stream — zero backdoor mutations and zero `slice-*` imports.

use std::collections::BTreeSet;
use std::fmt;

use chromaturm_core::{
    Capability, CoreCommand, DispenseItemCmd, EntityId, LockedSliceEntry, PerfSnapshot,
    RenderDelta, SetVoxelCmd, Simulation, SimulationConfig, SliceManifest, SlicesLock,
    VoxelMaterialId, VoxelPos, assess_slice_change,
};
use lib_render_desc::{MaterialPalette, VoxelPrefabRegistry};

use crate::catalog::SliceCatalog;
use crate::render_consumer::RenderDeltaConsumer;
use crate::renderer::FrameStats;
use crate::ui::{
    AppScreen, FloorCutawayControl, HudSnapshot, PerfAnalyzerPanel, SliceModalRow, SliceModalState,
    UiClick,
};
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

    /// Processes a single user click / UI control interaction.
    pub fn click(&mut self, action: UiClick) -> Result<ClickOutcome, SessionError> {
        match action {
            UiClick::StartNewEnclave => self.handle_start_new_enclave(),
            UiClick::ToggleSlice { slice_id } => self.handle_toggle_slice(slice_id),
            UiClick::ConfirmSliceModal => self.handle_confirm_slice_modal(),
            UiClick::BuildVoxel { pos, material } => self.handle_build_voxel(pos, material),
            UiClick::DispenseItem {
                dispenser,
                recipient,
                item_element_id,
            } => self.handle_dispense_item(dispenser, recipient, item_element_id),
            UiClick::SetCutawayFloor(y) => self.handle_set_cutaway_floor(y),
            UiClick::SetCameraDistance(distance) => self.handle_set_camera_distance(distance),
            UiClick::TogglePerfAnalyzer => self.handle_toggle_perf_analyzer(),
            UiClick::DispatchCommand(cmd) => self.handle_dispatch_command(cmd),
            UiClick::StepFrames { frames, dt_seconds } => {
                self.handle_step_frames(frames, dt_seconds)
            }
            UiClick::Quit => self.handle_quit(),
        }
    }

    fn require_screen(
        &self,
        action: &'static str,
        expected: AppScreen,
    ) -> Result<(), SessionError> {
        if self.screen == expected {
            Ok(())
        } else {
            Err(SessionError::InvalidScreen {
                action,
                expected,
                actual: self.screen,
            })
        }
    }

    fn handle_start_new_enclave(&mut self) -> Result<ClickOutcome, SessionError> {
        self.require_screen("StartNewEnclave", AppScreen::Title)?;

        let candidates: Vec<CandidateMeta> = self
            .catalog
            .entries
            .iter()
            .map(|entry| CandidateMeta {
                manifest: entry.manifest.clone(),
                sha256: entry.sha256.clone(),
            })
            .collect();

        let rows: Vec<SliceModalRow> = candidates
            .iter()
            .map(|candidate| {
                let prior = self.slices_lock.get(&candidate.manifest.id);
                let assessment = assess_slice_change(&candidate.manifest, &candidate.sha256, prior);
                SliceModalRow::from_assessment(&assessment)
            })
            .collect();

        let row_count = rows.len();
        self.pending_candidates = candidates;
        self.slice_modal = SliceModalState::new(rows);
        self.screen = AppScreen::SliceChangesModal;

        Ok(ClickOutcome::OpenedSliceModal { row_count })
    }

    fn handle_toggle_slice(&mut self, slice_id: String) -> Result<ClickOutcome, SessionError> {
        self.require_screen("ToggleSlice", AppScreen::SliceChangesModal)?;
        let Some(checked) = self.slice_modal.toggle(&slice_id) else {
            return Err(SessionError::UnknownSlice(slice_id));
        };
        Ok(ClickOutcome::SliceToggled { slice_id, checked })
    }

    fn handle_confirm_slice_modal(&mut self) -> Result<ClickOutcome, SessionError> {
        self.require_screen("ConfirmSliceModal", AppScreen::SliceChangesModal)?;

        let candidates = std::mem::take(&mut self.pending_candidates);
        for candidate in &candidates {
            let enabled = self
                .slice_modal
                .row(&candidate.manifest.id)
                .is_some_and(|row| row.checked);

            let approved_capabilities: BTreeSet<Capability> = if enabled {
                candidate.manifest.capabilities.iter().cloned().collect()
            } else {
                self.slices_lock
                    .get(&candidate.manifest.id)
                    .map(|prior| prior.approved_capabilities.clone())
                    .unwrap_or_default()
            };

            self.slices_lock.upsert(LockedSliceEntry {
                id: candidate.manifest.id.clone(),
                version: candidate.manifest.version.clone(),
                sha256: candidate.sha256.clone(),
                enabled,
                approved_capabilities,
            });

            if enabled && let Some(slice) = self.catalog.instantiate(&candidate.manifest.id) {
                self.sim
                    .mount_slice(slice)
                    .map_err(|err| SessionError::SliceMount {
                        slice_id: candidate.manifest.id.clone(),
                        reason: err.to_string(),
                    })?;
            }
        }

        // Seed initial actors provided by the catalog strictly via typed CoreCommands.
        for spawn_cmd in &self.catalog.initial_spawns {
            self.sim
                .enqueue_command(CoreCommand::SpawnEntity(spawn_cmd.clone()));
        }

        // Initial spawn tick populates entities and publishes initial RenderDelta packets.
        let spawn_delta = self.sim.sim_tick();
        let spawned_entities: Vec<EntityId> = spawn_delta
            .spawned_renderables
            .iter()
            .map(|r| r.entity)
            .collect();
        self.consumer.consume(spawn_delta);
        self.spawned_entities = spawned_entities.clone();
        self.screen = AppScreen::InGameHud;

        Ok(ClickOutcome::EnclaveStarted {
            mounted_slices: self.sim.active_slice_ids(),
            spawned_entities,
        })
    }

    fn handle_build_voxel(
        &mut self,
        pos: VoxelPos,
        material: VoxelMaterialId,
    ) -> Result<ClickOutcome, SessionError> {
        self.require_screen("BuildVoxel", AppScreen::InGameHud)?;
        let cmd = if let Some(ref builder) = self.catalog.build_voxel_command {
            builder(pos, material)
        } else {
            CoreCommand::SetVoxel(SetVoxelCmd { pos, material })
        };
        self.sim.enqueue_command(cmd);
        Ok(ClickOutcome::VoxelBuildQueued { pos, material })
    }

    fn handle_dispense_item(
        &mut self,
        dispenser: EntityId,
        recipient: EntityId,
        item_element_id: String,
    ) -> Result<ClickOutcome, SessionError> {
        self.require_screen("DispenseItem", AppScreen::InGameHud)?;
        self.sim
            .enqueue_command(CoreCommand::DispenseItem(DispenseItemCmd {
                dispenser,
                recipient,
                item_element_id: item_element_id.clone(),
            }));
        Ok(ClickOutcome::DispenseQueued {
            dispenser,
            recipient,
            item_element_id,
        })
    }

    fn handle_set_cutaway_floor(&mut self, y: i32) -> Result<ClickOutcome, SessionError> {
        self.require_screen("SetCutawayFloor", AppScreen::InGameHud)?;
        let active_y = self.cutaway.set_active_y(y);
        self.consumer.set_cutaway_y(active_y);
        Ok(ClickOutcome::CutawayUpdated {
            cutaway_y: active_y,
        })
    }

    fn handle_set_camera_distance(&mut self, distance: f32) -> Result<ClickOutcome, SessionError> {
        self.require_screen("SetCameraDistance", AppScreen::InGameHud)?;
        if !distance.is_finite() || distance <= 0.0 {
            return Err(SessionError::InvalidCameraDistance(format!(
                "distance must be finite and positive, got {distance}"
            )));
        }
        self.camera_distance = distance;
        self.visual_scale = self.config.window.scale_for_camera_distance(distance);
        Ok(ClickOutcome::CameraUpdated {
            distance,
            visual_scale: self.visual_scale,
        })
    }

    fn handle_toggle_perf_analyzer(&mut self) -> Result<ClickOutcome, SessionError> {
        self.require_screen("TogglePerfAnalyzer", AppScreen::InGameHud)?;
        self.perf_analyzer_visible = !self.perf_analyzer_visible;
        Ok(ClickOutcome::PerfAnalyzerToggled {
            visible: self.perf_analyzer_visible,
        })
    }

    fn handle_dispatch_command(&mut self, cmd: CoreCommand) -> Result<ClickOutcome, SessionError> {
        self.require_screen("DispatchCommand", AppScreen::InGameHud)?;
        self.sim.enqueue_command(cmd);
        Ok(ClickOutcome::CommandQueued)
    }

    fn handle_step_frames(
        &mut self,
        frames: u32,
        dt_seconds: f64,
    ) -> Result<ClickOutcome, SessionError> {
        self.require_screen("StepFrames", AppScreen::InGameHud)?;
        if !dt_seconds.is_finite() || dt_seconds < 0.0 {
            return Err(SessionError::InvalidFrameStep(format!(
                "dt_seconds must be finite and non-negative, got {dt_seconds}"
            )));
        }

        let mut deltas_consumed = Vec::new();
        let mut ticks_executed = 0u64;

        for _ in 0..frames {
            self.total_frames += 1;
            let deltas = self.sim.advance(dt_seconds);
            for delta in deltas {
                ticks_executed += 1;
                deltas_consumed.push(delta.clone());
                self.consumer.consume(delta);
            }
        }

        Ok(ClickOutcome::FramesStepped(FrameStepSummary {
            frames_stepped: frames,
            ticks_executed,
            deltas_consumed,
            interpolation_alpha: self.sim.interpolation_alpha(),
        }))
    }

    fn handle_quit(&mut self) -> Result<ClickOutcome, SessionError> {
        if self.screen == AppScreen::Exited {
            return Err(SessionError::AlreadyExited);
        }

        self.screen = AppScreen::Exited;
        let slices_lock = self.slices_lock.clone();
        let slices_lock_toml = slices_lock.to_toml_string();
        let report = SessionExitReport {
            final_screen: self.screen,
            total_ticks: self.sim.tick(),
            total_frames: self.total_frames,
            total_deltas_consumed: self.consumer.total_deltas_consumed(),
            active_slices: self.sim.active_slice_ids(),
            solid_voxel_count: self.consumer.solid_voxel_count(),
            renderable_count: self.consumer.renderable_count(),
            final_cutaway_y: self.consumer.cutaway_y(),
            final_visual_scale: self.visual_scale,
            slices_lock,
            slices_lock_toml,
        };
        self.exit_report = Some(report.clone());
        Ok(ClickOutcome::Exited(report))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_invalid_screen_transitions_and_bad_inputs() {
        let mut session =
            ShellAppSession::launch(ShellSessionConfig::default(), SliceCatalog::new());
        assert_eq!(session.screen(), AppScreen::Title);

        assert!(matches!(
            session.click(UiClick::ConfirmSliceModal),
            Err(SessionError::InvalidScreen {
                expected: AppScreen::SliceChangesModal,
                actual: AppScreen::Title,
                ..
            })
        ));
        assert!(matches!(
            session.click(UiClick::SetCutawayFloor(4)),
            Err(SessionError::InvalidScreen {
                expected: AppScreen::InGameHud,
                actual: AppScreen::Title,
                ..
            })
        ));

        session.click(UiClick::Quit).unwrap();
        assert_eq!(session.screen(), AppScreen::Exited);
        assert_eq!(
            session.click(UiClick::Quit),
            Err(SessionError::AlreadyExited)
        );
    }

    #[test]
    fn toggle_perf_analyzer_and_render_perf_flow_into_hud_snapshot() {
        let mut session =
            ShellAppSession::launch(ShellSessionConfig::default(), SliceCatalog::new());
        session.click(UiClick::StartNewEnclave).unwrap();
        session.click(UiClick::ConfirmSliceModal).unwrap();

        assert!(!session.perf_analyzer_visible());
        assert!(!session.hud_snapshot().perf_analyzer.visible);

        let on = session.click(UiClick::TogglePerfAnalyzer).unwrap();
        assert_eq!(on, ClickOutcome::PerfAnalyzerToggled { visible: true });
        assert!(session.perf_analyzer_visible());

        session.record_remesh_us(720, 2);
        session.record_frame_stats(FrameStats {
            triangles_submitted: 1_234,
            dynamic_entities: 12,
            active_lights: 8,
            remesh_us: 720,
            render_us: 2_400,
            ..FrameStats::default()
        });

        let hud = session.hud_snapshot();
        assert!(hud.perf_analyzer.visible);
        assert_eq!(hud.perf_analyzer.render_perf.last_remesh_us, 720);
        assert_eq!(hud.perf_analyzer.render_perf.last_render_us, 2_400);
        assert_eq!(hud.perf_analyzer.render_perf.total_chunks_remeshed, 2);
        assert_eq!(
            hud.perf_analyzer.render_perf.last_triangles_submitted,
            1_234
        );

        let off = session.click(UiClick::TogglePerfAnalyzer).unwrap();
        assert_eq!(off, ClickOutcome::PerfAnalyzerToggled { visible: false });
        assert!(!session.hud_snapshot().perf_analyzer.visible);
    }
}
