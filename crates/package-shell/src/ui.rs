//! Step 2 `egui` UI overlay seam (Floor Cutaway controls + Slice Changes & Permissions Modal).
//!
//! Once `egui`, `egui-wgpu`, and `egui-winit` are added in Step 2, these immutable view-models
//! render directly inside the `wgpu` overlay pass and dispatch typed `CoreCommand`s back to Core.

use chromaturm_core::{RiskAssessment, SliceChangeKind};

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

/// Floor cutaway HUD control driving the `cutaway_y` shader uniform (zero CPU remeshing).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FloorCutawayControl {
    pub min_y: i32,
    pub max_y: i32,
    pub active_y: i32,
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
