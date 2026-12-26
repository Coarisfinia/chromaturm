//! Renderer abstraction seam (`RendererBackend`) and shared 3D camera/material/light types.
//!
//! Designed so a GPU `wgpu` backend can drop directly behind [`RendererBackend`] once
//! external crates are enabled, while Milestone 1 renders cleanly via [`software::SoftwareRenderer`].

pub mod entities;
pub mod math;
pub mod mesher;
pub mod png;
pub mod software;

use std::fmt;

use chromaturm_core::{ChunkCoord, LightDelta, VoxelGrid, VoxelMaterialId};
use slice_acid_rain::WeatherState;
use slice_voxel_build::{
    MAT_CATWALK_GRATE, MAT_CHROME_STEEL, MAT_NEON_AMBER, MAT_NEON_CONCRETE, MAT_NEON_CYAN,
    MAT_NEON_MAGENTA,
};

use self::entities::DynamicVoxelMesh;
use self::math::{Mat4, Vec3f};
use self::png::RgbaFramebuffer;

/// Renderer-side palette IDs for reactive entity expression visors, sparks, and acid rain voxels.
pub const MAT_NEON_RED: VoxelMaterialId = 7;
pub const MAT_SPARK_WHITE: VoxelMaterialId = 8;
pub const MAT_ACID_GREEN: VoxelMaterialId = 9;
pub const MAT_ACID_RAIN_STREAK: VoxelMaterialId = 10;

/// Named camera framing presets selectable via `--camera <tactical|closeup>`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CameraPreset {
    #[default]
    Tactical,
    Closeup,
}

impl CameraPreset {
    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.to_ascii_lowercase().as_str() {
            "tactical" => Ok(Self::Tactical),
            "closeup" | "close-up" | "optical" => Ok(Self::Closeup),
            other => Err(format!(
                "invalid --camera '{other}': expected 'tactical' or 'closeup'"
            )),
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Tactical => "tactical",
            Self::Closeup => "closeup",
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

/// Surface appearance descriptor for a voxel material ID.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MaterialStyle {
    pub albedo: Vec3f,
    pub specular: f32,
    pub shininess: f32,
    pub emissive_color: Vec3f,
    pub emissive_strength: f32,
}

/// Maps a [`VoxelMaterialId`] to its stylized cyberpunk PBR surface parameters.
pub fn material_style(material: VoxelMaterialId) -> MaterialStyle {
    match material {
        MAT_NEON_CONCRETE => MaterialStyle {
            albedo: Vec3f::new(0.052, 0.064, 0.095),
            specular: 0.48,
            shininess: 42.0,
            emissive_color: Vec3f::ZERO,
            emissive_strength: 0.0,
        },
        MAT_CATWALK_GRATE => MaterialStyle {
            albedo: Vec3f::new(0.095, 0.115, 0.155),
            specular: 0.78,
            shininess: 68.0,
            emissive_color: Vec3f::ZERO,
            emissive_strength: 0.0,
        },
        MAT_NEON_CYAN => MaterialStyle {
            albedo: Vec3f::new(0.04, 0.85, 1.0),
            specular: 0.5,
            shininess: 48.0,
            emissive_color: Vec3f::new(0.04, 0.92, 1.0),
            emissive_strength: 3.0,
        },
        MAT_NEON_MAGENTA => MaterialStyle {
            albedo: Vec3f::new(1.0, 0.10, 0.66),
            specular: 0.5,
            shininess: 48.0,
            emissive_color: Vec3f::new(1.0, 0.10, 0.66),
            emissive_strength: 3.0,
        },
        MAT_CHROME_STEEL => MaterialStyle {
            albedo: Vec3f::new(0.115, 0.140, 0.190),
            specular: 0.88,
            shininess: 84.0,
            emissive_color: Vec3f::ZERO,
            emissive_strength: 0.0,
        },
        MAT_NEON_AMBER => MaterialStyle {
            albedo: Vec3f::new(1.0, 0.60, 0.10),
            specular: 0.45,
            shininess: 40.0,
            emissive_color: Vec3f::new(1.0, 0.54, 0.08),
            emissive_strength: 2.7,
        },
        MAT_NEON_RED => MaterialStyle {
            albedo: Vec3f::new(1.0, 0.04, 0.03),
            specular: 0.55,
            shininess: 48.0,
            emissive_color: Vec3f::new(1.0, 0.06, 0.04),
            emissive_strength: 2.9,
        },
        MAT_SPARK_WHITE => MaterialStyle {
            albedo: Vec3f::new(1.0, 0.94, 0.72),
            specular: 0.8,
            shininess: 64.0,
            emissive_color: Vec3f::new(1.0, 0.86, 0.45),
            emissive_strength: 3.5,
        },
        MAT_ACID_GREEN => MaterialStyle {
            albedo: Vec3f::new(0.06, 0.95, 0.22),
            specular: 0.85,
            shininess: 72.0,
            emissive_color: Vec3f::new(0.08, 0.98, 0.24),
            emissive_strength: 1.95,
        },
        MAT_ACID_RAIN_STREAK => MaterialStyle {
            albedo: Vec3f::new(0.12, 1.0, 0.42),
            specular: 0.5,
            shininess: 48.0,
            emissive_color: Vec3f::new(0.12, 0.98, 0.36),
            emissive_strength: 1.85,
        },
        _ => MaterialStyle {
            albedo: Vec3f::new(0.35, 0.35, 0.40),
            specular: 0.25,
            shininess: 24.0,
            emissive_color: Vec3f::ZERO,
            emissive_strength: 0.0,
        },
    }
}

/// Per-frame immutable inputs supplied to [`RendererBackend::render_frame`].
#[derive(Debug)]
pub struct RenderFrameInput<'a> {
    pub camera: &'a Camera,
    pub lights: &'a [PointLight],
    pub cutaway_y: i32,
    pub dynamic_mesh: Option<&'a DynamicVoxelMesh>,
    pub weather: Option<WeatherState>,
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
}

/// Pluggable renderer backend interface (`SoftwareRenderer` in Milestone 1/2, `wgpu` in Step 2).
pub trait RendererBackend: fmt::Debug {
    fn name(&self) -> &'static str;
    fn viewport(&self) -> (u32, u32);
    fn resize(&mut self, width: u32, height: u32);
    fn set_cutaway_y(&mut self, cutaway_y: i32);
    fn sync_dirty_chunks(&mut self, grid: &VoxelGrid, dirty_chunks: &[ChunkCoord]);
    fn render_frame(&mut self, frame: &RenderFrameInput<'_>) -> FrameStats;
    fn framebuffer(&self) -> Option<&RgbaFramebuffer>;
}
