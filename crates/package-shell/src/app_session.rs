//! Click-through Thin Wrapper session controller (`ShellAppSession`).
//!
//! Drives the exact user-facing screen flow (`Title` -> `SliceChangesModal` ->
//! `InGameHud` -> `Exited`) using strictly typed [`UiClick`] actions. Every
//! gameplay action flows through the Thin Core (`Simulation`), Central Event Bus,
//! Tier 3 `TypedStore`, and typed `RenderDelta` stream — zero backdoor mutations.

use std::collections::BTreeSet;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

use chromaturm_core::{
    Capability, CoreCommand, DispenseItemCmd, EntityId, LockedSliceEntry, RenderDelta, Simulation,
    SimulationConfig, Slice, SliceManifest, SlicesLock, SpawnEntityCmd, Transform, TypedStore,
    VoxelMaterialId, VoxelPos, assess_slice_change,
};
use slice_acid_rain::{AcidRainConfig, AcidRainSlice, WEATHER_STATE_KEY};
use slice_faulty_vending::{FaultyVendingSlice, VENDING_MALFUNCTIONS_KEY};
use slice_movement::MovementSlice;
use slice_needs::{AVERAGE_MOOD_KEY, NeedsSlice};
use slice_voxel_build::{BUILT_VOXEL_COUNT_KEY, VoxelBuildSlice, enqueue_build_designation};

use crate::render_consumer::RenderDeltaConsumer;
use crate::ui::{
    AppScreen, FloorCutawayControl, HudSnapshot, SliceModalRow, SliceModalState, UiClick,
};
use crate::window::{ShellWindowConfig, VisualScale};

/// Ordered canonical IDs of the five uniform workspace vertical slices.
pub const WORKSPACE_SLICE_IDS: [&str; 5] = [
    "slice-voxel-build",
    "slice-movement",
    "slice-needs",
    "slice-faulty-vending",
    "slice-acid-rain",
];

/// Configuration for launching a [`ShellAppSession`].
#[derive(Debug, Clone, PartialEq)]
pub struct ShellSessionConfig {
    /// Directory containing the `slice-*/manifest.toml` packages (typically `<workspace>/crates`).
    pub slices_root: PathBuf,
    pub simulation: SimulationConfig,
    pub window: ShellWindowConfig,
    /// Initial camera distance in world units (defaults to zoomed-out `TacticalVoxel`).
    pub initial_camera_distance: f32,
    /// Per-tick placement budget for `slice-voxel-build`.
    pub voxel_placements_per_tick: usize,
    /// Default movement speed per tick for `slice-movement`.
    pub movement_speed_per_tick: f32,
    /// Hunger decay per tick for `slice-needs`.
    pub hunger_decay_per_tick: f32,
    /// Sleep decay per tick for `slice-needs`.
    pub sleep_decay_per_tick: f32,
    /// Deterministic PRNG seed for `slice-faulty-vending`.
    pub vending_seed: u64,
    /// Malfunction probability percentage `[0, 100]` for `slice-faulty-vending`.
    pub vending_malfunction_percent: u8,
    /// Deterministic weather configuration for `slice-acid-rain`.
    pub acid_rain: AcidRainConfig,
    /// Optional extra candidate manifests (e.g., third-party/privileged slices) shown
    /// alongside workspace slices in the Slice Changes Modal.
    pub extra_candidate_manifests: Vec<SliceManifest>,
}

impl Default for ShellSessionConfig {
    fn default() -> Self {
        let slices_root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .map_or_else(|| PathBuf::from("crates"), Path::to_path_buf);

        Self {
            slices_root,
            simulation: SimulationConfig::default(),
            window: ShellWindowConfig::default(),
            initial_camera_distance: 28.0,
            voxel_placements_per_tick: 32,
            movement_speed_per_tick: 0.5,
            hunger_decay_per_tick: 0.25,
            sleep_decay_per_tick: 0.15,
            vending_seed: 0x5EED_C0DE_2077_0001,
            vending_malfunction_percent: 10,
            acid_rain: AcidRainConfig::default(),
            extra_candidate_manifests: Vec::new(),
        }
    }
}

/// Canonical entity handles seeded when starting a new rooftop enclave.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EnclaveActors {
    /// Runner A positioned at `(1.0, 1.0, 1.0)` — can be sheltered by building a roof above `(1, *, 1)`.
    pub runner_a: EntityId,
    /// Runner B positioned at `(3.0, 1.0, 1.0)` — left exposed unless covered.
    pub runner_b: EntityId,
    /// Synth-Noodle Vending Machine positioned at `(3.0, 1.0, 2.0)` — exposed outdoor electronics.
    pub vending_machine: EntityId,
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
        actors: EnclaveActors,
    },
    VoxelBuildQueued {
        pos: VoxelPos,
        material: VoxelMaterialId,
    },
    DispenseQueued {
        dispenser: EntityId,
        recipient: EntityId,
    },
    CutawayUpdated {
        cutaway_y: i32,
    },
    CameraUpdated {
        distance: f32,
        visual_scale: VisualScale,
    },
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
    ManifestIo {
        path: String,
        reason: String,
    },
    ManifestParse {
        path: String,
        reason: String,
    },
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
            Self::ManifestIo { path, reason } => {
                write!(f, "failed to read slice manifest '{path}': {reason}")
            }
            Self::ManifestParse { path, reason } => {
                write!(f, "failed to parse slice manifest '{path}': {reason}")
            }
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
struct CandidateSlice {
    manifest: SliceManifest,
    sha256: String,
}

/// Stateful Thin Wrapper application controller wiring UI clicks, slice approval modal,
/// Thin Core simulation, and `RenderDeltaConsumer`.
#[derive(Debug)]
pub struct ShellAppSession {
    config: ShellSessionConfig,
    screen: AppScreen,
    sim: Simulation,
    consumer: RenderDeltaConsumer,
    cutaway: FloorCutawayControl,
    camera_distance: f32,
    visual_scale: VisualScale,
    slices_lock: SlicesLock,
    pending_candidates: Vec<CandidateSlice>,
    slice_modal: SliceModalState,
    actors: Option<EnclaveActors>,
    total_frames: u64,
    exit_report: Option<SessionExitReport>,
}

impl ShellAppSession {
    /// Launches a new Chromaturm shell session on [`AppScreen::Title`].
    pub fn launch(config: ShellSessionConfig) -> Self {
        let cutaway = FloorCutawayControl::default();
        let visual_scale = config
            .window
            .scale_for_camera_distance(config.initial_camera_distance);
        let sim = Simulation::new(config.simulation);
        let consumer = RenderDeltaConsumer::new(cutaway.active_y);
        let camera_distance = config.initial_camera_distance;

        Self {
            config,
            screen: AppScreen::Title,
            sim,
            consumer,
            cutaway,
            camera_distance,
            visual_scale,
            slices_lock: SlicesLock::new(),
            pending_candidates: Vec::new(),
            slice_modal: SliceModalState::default(),
            actors: None,
            total_frames: 0,
            exit_report: None,
        }
    }

    pub const fn screen(&self) -> AppScreen {
        self.screen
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

    pub const fn actors(&self) -> Option<EnclaveActors> {
        self.actors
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

    pub fn exit_report(&self) -> Option<&SessionExitReport> {
        self.exit_report.as_ref()
    }

    /// Builds an immutable HUD view-model snapshot from Core state, `TypedStore`, and `RenderDeltaConsumer`.
    pub fn hud_snapshot(&self) -> HudSnapshot {
        let store = self.sim.store();
        HudSnapshot {
            screen: self.screen,
            sim_tick: self.sim.tick(),
            cutaway: self.cutaway,
            camera_distance: self.camera_distance,
            visual_scale: self.visual_scale,
            active_slices: self.sim.active_slice_ids(),
            solid_voxel_count: self.sim.voxels().solid_voxel_count(),
            renderable_count: self.consumer.renderable_count(),
            weather: store.get(WEATHER_STATE_KEY).ok().flatten(),
            average_mood: store.get(AVERAGE_MOOD_KEY).ok().flatten(),
            built_voxel_count: store.get(BUILT_VOXEL_COUNT_KEY).ok().flatten().unwrap_or(0),
            vending_malfunctions: store
                .get(VENDING_MALFUNCTIONS_KEY)
                .ok()
                .flatten()
                .unwrap_or(0),
        }
    }

    /// Processes a single user click / UI control interaction.
    pub fn click(&mut self, action: UiClick) -> Result<ClickOutcome, SessionError> {
        match action {
            UiClick::StartNewEnclave => self.handle_start_new_enclave(),
            UiClick::ToggleSlice { slice_id } => self.handle_toggle_slice(slice_id),
            UiClick::ConfirmSliceModal => self.handle_confirm_slice_modal(),
            UiClick::BuildVoxel { pos, material } => self.handle_build_voxel(pos, material),
            UiClick::DispenseSynthNoodles {
                dispenser,
                recipient,
            } => self.handle_dispense_synth_noodles(dispenser, recipient),
            UiClick::SetCutawayFloor(y) => self.handle_set_cutaway_floor(y),
            UiClick::SetCameraDistance(distance) => self.handle_set_camera_distance(distance),
            UiClick::StepFrames { frames, dt_seconds } => {
                self.handle_step_frames(frames, dt_seconds)
            }
            UiClick::Quit => self.handle_quit(),
        }
    }

    fn require_screen(&self, action: &'static str, expected: AppScreen) -> Result<(), SessionError> {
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

        let mut candidates = Vec::with_capacity(
            WORKSPACE_SLICE_IDS.len() + self.config.extra_candidate_manifests.len(),
        );

        for slice_id in WORKSPACE_SLICE_IDS {
            let manifest_path = self.config.slices_root.join(slice_id).join("manifest.toml");
            let raw = fs::read_to_string(&manifest_path).map_err(|err| SessionError::ManifestIo {
                path: manifest_path.display().to_string(),
                reason: err.to_string(),
            })?;
            let manifest =
                SliceManifest::parse_toml(&raw).map_err(|reason| SessionError::ManifestParse {
                    path: manifest_path.display().to_string(),
                    reason,
                })?;
            let sha256 = sha256_hex(raw.as_bytes());
            candidates.push(CandidateSlice { manifest, sha256 });
        }

        for manifest in &self.config.extra_candidate_manifests {
            let fingerprint = canonical_manifest_fingerprint(manifest);
            candidates.push(CandidateSlice {
                manifest: manifest.clone(),
                sha256: sha256_hex(fingerprint.as_bytes()),
            });
        }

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

            if enabled && let Some(slice) = self.instantiate_workspace_slice(&candidate.manifest.id)
            {
                self.sim
                    .mount_slice(slice)
                    .map_err(|err| SessionError::SliceMount {
                        slice_id: candidate.manifest.id.clone(),
                        reason: err.to_string(),
                    })?;
            }
        }

        // Seed initial rooftop enclave actors strictly via typed CoreCommands.
        self.sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
            element_id: "slice_movement:runner_pawn".into(),
            transform: Transform::from_xyz(1.0, 1.0, 1.0),
            mesh: None,
        }));
        self.sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
            element_id: "slice_movement:runner_pawn".into(),
            transform: Transform::from_xyz(3.0, 1.0, 1.0),
            mesh: None,
        }));
        self.sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
            element_id: "slice_faulty_vending:synth_noodle_vender".into(),
            transform: Transform::from_xyz(3.0, 1.0, 2.0),
            mesh: None,
        }));

        // Initial spawn tick populates entities and publishes initial RenderDelta packets.
        let spawn_delta = self.sim.sim_tick();
        let actors = EnclaveActors {
            runner_a: spawn_delta.spawned_renderables[0].entity,
            runner_b: spawn_delta.spawned_renderables[1].entity,
            vending_machine: spawn_delta.spawned_renderables[2].entity,
        };
        self.consumer.consume(spawn_delta);
        self.actors = Some(actors);
        self.screen = AppScreen::InGameHud;

        Ok(ClickOutcome::EnclaveStarted {
            mounted_slices: self.sim.active_slice_ids(),
            actors,
        })
    }

    fn instantiate_workspace_slice(&self, slice_id: &str) -> Option<Box<dyn Slice>> {
        match slice_id {
            "slice-voxel-build" => Some(Box::new(VoxelBuildSlice::new(
                self.config.voxel_placements_per_tick,
            ))),
            "slice-movement" => Some(Box::new(MovementSlice::new(
                self.config.movement_speed_per_tick,
            ))),
            "slice-needs" => Some(Box::new(NeedsSlice::new(
                self.config.hunger_decay_per_tick,
                self.config.sleep_decay_per_tick,
            ))),
            "slice-faulty-vending" => Some(Box::new(FaultyVendingSlice::new(
                self.config.vending_seed,
                self.config.vending_malfunction_percent,
            ))),
            "slice-acid-rain" => Some(Box::new(AcidRainSlice::new(self.config.acid_rain))),
            _ => None,
        }
    }

    fn handle_build_voxel(
        &mut self,
        pos: VoxelPos,
        material: VoxelMaterialId,
    ) -> Result<ClickOutcome, SessionError> {
        self.require_screen("BuildVoxel", AppScreen::InGameHud)?;
        enqueue_build_designation(self.sim.store_mut(), pos, material)
            .map_err(|err| SessionError::Store(err.to_string()))?;
        Ok(ClickOutcome::VoxelBuildQueued { pos, material })
    }

    fn handle_dispense_synth_noodles(
        &mut self,
        dispenser: EntityId,
        recipient: EntityId,
    ) -> Result<ClickOutcome, SessionError> {
        self.require_screen("DispenseSynthNoodles", AppScreen::InGameHud)?;
        self.sim.enqueue_command(CoreCommand::DispenseItem(DispenseItemCmd {
            dispenser,
            recipient,
            item_element_id: "slice_faulty_vending:synth_noodles".into(),
        }));
        Ok(ClickOutcome::DispenseQueued {
            dispenser,
            recipient,
        })
    }

    fn handle_set_cutaway_floor(&mut self, y: i32) -> Result<ClickOutcome, SessionError> {
        self.require_screen("SetCutawayFloor", AppScreen::InGameHud)?;
        let active_y = self.cutaway.set_active_y(y);
        self.consumer.set_cutaway_y(active_y);
        Ok(ClickOutcome::CutawayUpdated { cutaway_y: active_y })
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
            solid_voxel_count: self.sim.voxels().solid_voxel_count(),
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

fn canonical_manifest_fingerprint(manifest: &SliceManifest) -> String {
    let caps: Vec<String> = manifest
        .capabilities
        .iter()
        .map(Capability::to_canonical_string)
        .collect();
    let elems: Vec<&str> = manifest.elements.iter().map(|e| e.id.as_str()).collect();
    format!(
        "id={};version={};desc={};wasm={};caps={};elements={}",
        manifest.id,
        manifest.version,
        manifest.description,
        manifest.wasm_entry.as_deref().unwrap_or(""),
        caps.join(","),
        elems.join(","),
    )
}

/// Pure-Rust, zero-dependency FIPS 180-4 SHA-256 hex digest for deterministic `slices_lock.toml` hashes.
fn sha256_hex(data: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a_2f98, 0x7137_4491, 0xb5c0_fbcf, 0xe9b5_dba5, 0x3956_c25b, 0x59f1_11f1,
        0x923f_82a4, 0xab1c_5ed5, 0xd807_aa98, 0x1283_5b01, 0x2431_85be, 0x550c_7dc3,
        0x72be_5d74, 0x80de_b1fe, 0x9bdc_06a7, 0xc19b_f174, 0xe49b_69c1, 0xefbe_4786,
        0x0fc1_9dc6, 0x240c_a1cc, 0x2de9_2c6f, 0x4a74_84aa, 0x5cb0_a9dc, 0x76f9_88da,
        0x983e_5152, 0xa831_c66d, 0xb003_27c8, 0xbf59_7fc7, 0xc6e0_0bf3, 0xd5a7_9147,
        0x06ca_6351, 0x1429_2967, 0x27b7_0a85, 0x2e1b_2138, 0x4d2c_6dfc, 0x5338_0d13,
        0x650a_7354, 0x766a_0abb, 0x81c2_c92e, 0x9272_2c85, 0xa2bf_e8a1, 0xa81a_664b,
        0xc24b_8b70, 0xc76c_51a3, 0xd192_e819, 0xd699_0624, 0xf40e_3585, 0x106a_a070,
        0x19a4_c116, 0x1e37_6c08, 0x2748_774c, 0x34b0_bcb5, 0x391c_0cb3, 0x4ed8_aa4a,
        0x5b9c_ca4f, 0x682e_6ff3, 0x748f_82ee, 0x78a5_636f, 0x84c8_7814, 0x8cc7_0208,
        0x90be_fffa, 0xa450_6ceb, 0xbef9_a3f7, 0xc671_78f2,
    ];

    let mut h: [u32; 8] = [
        0x6a09_e667,
        0xbb67_ae85,
        0x3c6e_f372,
        0xa54f_f53a,
        0x510e_527f,
        0x9b05_688c,
        0x1f83_d9ab,
        0x5be0_cd19,
    ];

    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut padded = Vec::with_capacity((data.len() + 9).div_ceil(64) * 64);
    padded.extend_from_slice(data);
    padded.push(0x80);
    while (padded.len() % 64) != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_len.to_be_bytes());

    for chunk in padded.as_chunks::<64>().0 {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }

        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);

            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }

        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }

    let mut hex = String::with_capacity(64);
    for word in h {
        use fmt::Write as _;
        let _ = write!(hex, "{word:08x}");
    }
    hex
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_matches_nist_test_vectors() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn rejects_invalid_screen_transitions_and_bad_inputs() {
        let mut session = ShellAppSession::launch(ShellSessionConfig::default());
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
        assert_eq!(session.click(UiClick::Quit), Err(SessionError::AlreadyExited));
    }
}
