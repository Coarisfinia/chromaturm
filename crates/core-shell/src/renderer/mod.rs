//! Renderer abstraction seam (`RendererBackend`) and shared 3D camera/light types.
//!
//! Completely decoupled from concrete `slice-*` crates and `Simulation::voxels()`:
//! reads chunk snapshots exclusively from [`ChunkSnapshotCache`] and material/weather
//! visual descriptors exclusively from [`lib_render_desc`].

pub mod entities;
pub mod math;
pub mod mesher;
pub mod overlays;
pub mod picking;
pub mod png;
pub mod rig;
pub mod software;
pub mod transit_overlays;
pub mod wgpu_backend;

use std::fmt;

use chromaturm_core::{ChunkCoord, LightDelta};
use lib_render_desc::{MaterialPalette, WeatherVisualState};
use lib_ui_contract::UiTree;

use crate::render_consumer::ChunkSnapshotCache;

use self::entities::DynamicVoxelMesh;
use self::math::{Mat4, Vec3f};
use self::png::RgbaFramebuffer;

/// Named camera framing presets selectable via `--camera <tactical|closeup|side-macro|side-room>`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CameraPreset {
    #[default]
    Tactical,
    Closeup,
    /// Primary 2.5D side-view dollhouse camera (macro tower overview with ~10 deg downward tilt).
    SideMacro,
    /// Smoothly zoomed-in 2.5D side-view single-room domesticity framing (~10 deg downward tilt).
    SideRoom,
}

impl CameraPreset {
    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.to_ascii_lowercase().as_str() {
            "tactical" => Ok(Self::Tactical),
            "closeup" | "close-up" | "optical" => Ok(Self::Closeup),
            "side-macro" | "sidemacro" | "side" | "tower" => Ok(Self::SideMacro),
            "side-room" | "sideroom" | "room" => Ok(Self::SideRoom),
            other => Err(format!(
                "invalid --camera '{other}': expected 'tactical', 'closeup', 'side-macro', or 'side-room'"
            )),
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Tactical => "tactical",
            Self::Closeup => "closeup",
            Self::SideMacro => "side-macro",
            Self::SideRoom => "side-room",
        }
    }
}

/// Perspective 3D camera configuration.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Camera {
    pub position: Vec3f,
    pub target: Vec3f,
    pub up: Vec3f,
    pub fov_y_degrees: f32,
    pub near: f32,
    pub far: f32,
}

impl Camera {
    pub fn view_projection(&self, aspect: f32) -> Mat4 {
        let view = Mat4::look_at_rh(self.position, self.target, self.up);
        let proj = Mat4::perspective_rh(
            self.fov_y_degrees.to_radians(),
            aspect.max(0.01),
            self.near,
            self.far,
        );
        proj.mul_mat4(view)
    }
}

/// Dynamic cyberpunk point light in linear RGB space.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PointLight {
    pub position: Vec3f,
    pub color: Vec3f,
    pub intensity: f32,
    pub radius: f32,
}

impl From<LightDelta> for PointLight {
    fn from(delta: LightDelta) -> Self {
        Self {
            position: Vec3f::from(delta.position),
            color: Vec3f::from(delta.color_rgb),
            intensity: delta.intensity,
            radius: delta.radius.max(0.5),
        }
    }
}

/// Per-frame immutable inputs supplied to [`RendererBackend::render_frame`].
#[derive(Debug)]
pub struct RenderFrameInput<'a> {
    pub camera: &'a Camera,
    pub lights: &'a [PointLight],
    pub cutaway_y: i32,
    /// Optional 2.5D side-view front-wall auto-culling plane: when `Some(max_z)`, any voxel
    /// with `z > max_z` (camera-facing `+Z` facade) is culled/hidden while depth toward `-Z`
    /// remains completely unbounded.
    pub front_cutaway_z: Option<i32>,
    pub dynamic_mesh: Option<&'a DynamicVoxelMesh>,
    pub weather: Option<WeatherVisualState>,
    /// Optional immutable declarative HUD tree published by `slice-ui-base` (rendered via `egui`).
    pub ui_tree: Option<&'a UiTree>,
}

/// Telemetry returned by [`RendererBackend::render_frame`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FrameStats {
    pub width: u32,
    pub height: u32,
    pub active_chunks: usize,
    pub solid_voxels: usize,
    pub visible_faces: usize,
    pub culled_faces: usize,
    pub dynamic_entities: usize,
    pub spark_bursts: usize,
    pub rain_streaks: usize,
    pub triangles_submitted: usize,
    pub triangles_rasterized: usize,
    pub active_lights: usize,
    pub pixels_shaded: usize,
    /// Duration of the most recent dirty-chunk remesh pass in microseconds.
    pub remesh_us: u64,
    /// Total frame render duration (encode + raster/readback) in microseconds.
    pub render_us: u64,
}

/// Pluggable renderer backend interface (`SoftwareRenderer` in v1, `wgpu` in Step 2).
pub trait RendererBackend: fmt::Debug {
    fn name(&self) -> &'static str;
    fn viewport(&self) -> (u32, u32);
    fn resize(&mut self, width: u32, height: u32);
    fn set_cutaway_y(&mut self, cutaway_y: i32);
    fn set_front_cutaway_z(&mut self, front_cutaway_z: Option<i32>);
    fn set_material_palette(&mut self, palette: MaterialPalette);
    fn set_pseudo_l10n(&mut self, _enabled: bool) {}
    fn sync_dirty_chunks(&mut self, chunks: &ChunkSnapshotCache, dirty_chunks: &[ChunkCoord]);
    fn render_frame(&mut self, frame: &RenderFrameInput<'_>) -> FrameStats;
    fn framebuffer(&self) -> Option<&RgbaFramebuffer>;
}
