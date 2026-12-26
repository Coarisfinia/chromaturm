//! Step 2 `egui` UI overlay seam (Screens, Typed Click Actions, Floor Cutaway controls,
//! and Slice Changes & Permissions Modal).
//!
//! Once `egui`, `egui-wgpu`, and `egui-winit` are added in Step 2, these immutable view-models
//! render directly inside the `wgpu` overlay pass and dispatch typed [`UiClick`] actions to
//! [`crate::app_session::ShellAppSession`].

use chromaturm_core::{EntityId, RiskAssessment, SliceChangeKind, VoxelMaterialId, VoxelPos};
use slice_acid_rain::WeatherState;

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
    /// Click to designate a voxel build so `slice-voxel-build` places it via the Event Bus.
    BuildVoxel {
        pos: VoxelPos,
        material: VoxelMaterialId,
    },
    /// Click to dispense synth-noodles from a vending machine to a colonist via `CoreCommand::DispenseItem`.
    DispenseSynthNoodles {
        dispenser: EntityId,
        recipient: EntityId,
    },
    /// Adjust the HUD Floor Cutaway slider (updates `RenderDeltaConsumer::cutaway_y` with zero CPU remeshing).
    SetCutawayFloor(i32),
    /// Adjust camera zoom distance (switches `VisualScale` between `TacticalVoxel` and `OpticalPbr`).
    SetCameraDistance(f32),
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
    pub weather: Option<WeatherState>,
    pub average_mood: Option<f32>,
    pub built_voxel_count: u64,
    pub vending_malfunctions: u64,
}
