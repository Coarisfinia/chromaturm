//! Step 2 `winit` + `wgpu` Dual-Scale Visual Pipeline entry-point seam (Architecture Section 5).
//!
//! Planned Step 2 activation:
//! - `winit::application::ApplicationHandler` driving the uncapped 60–144+ FPS frame loop
//! - `wgpu` device/surface + `multi_draw_indirect` voxel megabuffer (Binary Greedy Meshing + Triplanar PBR)
//! - GPU-instanced Stylized PBR pipeline (1 shared colonist rig + 2D face-atlas decals + palette props)
//! - Diegetic Optical-Feed zoom transition between Tactical Voxel view and Stylized PBR close-up
//! - Background deterministic Local Asset Baker (`.glb` -> SHA-256 keyed voxel LOD cache)

use std::path::PathBuf;

/// Window and presentation configuration for Shell startup (`SoftwareRenderer` or `winit`/`wgpu`).
#[derive(Debug, Clone, PartialEq)]
pub struct ShellWindowConfig {
    pub title: String,
    pub width: u32,
    pub height: u32,
    pub optical_zoom_threshold: f32,
    /// Optional automated frame budget so non-interactive runs always exit cleanly.
    pub auto_close_frames: Option<u32>,
    /// Optional PNG export path triggered after rendering the scene.
    pub screenshot_path: Option<PathBuf>,
}

impl Default for ShellWindowConfig {
    fn default() -> Self {
        Self {
            title: "Chromaturm".to_string(),
            width: 1280,
            height: 720,
            optical_zoom_threshold: 18.0,
            auto_close_frames: Some(1),
            screenshot_path: None,
        }
    }
}

/// Active visual scale selected by camera zoom distance (Section 5.B).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VisualScale {
    /// Zoomed-out Tactical Netrunner View (crisp voxel silhouettes + data overlays).
    TacticalVoxel,
    /// Zoomed-in Live Optical Feed (smooth Stylized PBR colonists + wet neon interiors).
    OpticalPbr,
}

impl ShellWindowConfig {
    pub fn scale_for_camera_distance(&self, distance: f32) -> VisualScale {
        if distance >= self.optical_zoom_threshold {
            VisualScale::TacticalVoxel
        } else {
            VisualScale::OpticalPbr
        }
    }
}
