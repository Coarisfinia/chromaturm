//! Cyberpunk Rooftop Demo Scene composed inside `app-chromaturm`.
//!
//! Wires `core-sim`, `core-shell`, `lib-render-desc`, and the workspace vertical
//! slices strictly through the Central Event Bus and `RenderDelta` COW chunk stream
//! (the renderer never reads `Simulation::voxels()` directly).

use chromaturm_core::{ChunkCoord, EntityId, Simulation};
use chromaturm_shell::render_consumer::RenderDeltaConsumer;
use chromaturm_shell::renderer::{Camera, CameraPreset, PointLight};
use lib_render_desc::{MaterialPalette, VoxelPrefabRegistry, WeatherVisualState};
use lib_ui_contract::UiTree;

/// Built simulation world + shell delta consumer + data-driven render descriptors.
#[derive(Debug)]
pub struct RooftopDemoScene {
    pub sim: Simulation,
    pub consumer: RenderDeltaConsumer,
    pub palette: MaterialPalette,
    pub prefabs: VoxelPrefabRegistry,
    pub dirty_chunks_remeshed: Vec<ChunkCoord>,
    pub vender: EntityId,
    pub runner_vending: EntityId,
    pub runner_rooftop: EntityId,
    pub neon_bed: EntityId,
    pub rooftop_kiosk: Option<EntityId>,
    pub weather: Option<WeatherVisualState>,
    pub camera: Camera,
    pub camera_preset: CameraPreset,
    pub interpolation_alpha: f32,
    pub accent_lights: Vec<PointLight>,
    pub ui_tree: Option<UiTree>,
}

mod rooftop;
mod stress_200;
mod stress_200_voxels;
mod tower_25d;
mod tower_25d_voxels;

pub use rooftop::{build_rooftop_demo_scene, camera_for_preset};
pub use stress_200::{build_stress_200_enclave_scene, camera_for_stress_200_preset};
pub use tower_25d::{build_tower_25d_scene, camera_for_tower_25d_preset};

#[cfg(test)]
mod tests;
