//! Cyberpunk Rooftop Demo Scene composed inside `app-chromaturm`.
//!
//! Wires `core-sim`, `core-shell`, `lib-render-desc`, and the workspace vertical
//! slices strictly through the Central Event Bus and `RenderDelta` COW chunk stream
//! (the renderer never reads `Simulation::voxels()` directly).

use chromaturm_core::{ChunkCoord, EntityId, Simulation, TypedStore, VoxelPos};
use chromaturm_shell::render_consumer::RenderDeltaConsumer;
use chromaturm_shell::renderer::entities::{DynamicVoxelMesh, build_dynamic_voxel_mesh_for_view};
use chromaturm_shell::renderer::overlays::{SceneVisualOverlays, append_scene_overlays};
use chromaturm_shell::renderer::{Camera, CameraPreset, PointLight};
use lib_door_contract::DOORS_SUMMARY_KEY;
use lib_render_desc::slots::{MAT_DOOR_BULKHEAD, MAT_DOOR_LOCKED_GLOW, MAT_DOOR_OPEN_GLOW};
use lib_render_desc::{MaterialPalette, VoxelPrefabRegistry, WeatherVisualState};
use lib_transit_contract::TRANSIT_SUMMARY_KEY;
use lib_ui_contract::UiTree;
use lib_worldgen_contract::WORLDGEN_FOG_VISIBILITY_KEY;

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
    pub exit_door: Option<EntityId>,
    pub selected_pawn: Option<EntityId>,
    pub fog_bounds: Option<(VoxelPos, VoxelPos)>,
    pub weather: Option<WeatherVisualState>,
    pub camera: Camera,
    pub camera_preset: CameraPreset,
    pub interpolation_alpha: f32,
    pub accent_lights: Vec<PointLight>,
    pub ui_tree: Option<UiTree>,
}

impl RooftopDemoScene {
    /// Builds the per-frame dynamic entity mesh plus selection ring, interactive door frames,
    /// and 2.5D fog-of-war shroud overlays.
    pub fn build_dynamic_mesh(&self, camera_distance: Option<f32>) -> DynamicVoxelMesh {
        let mut mesh = build_dynamic_voxel_mesh_for_view(
            &self.consumer,
            &self.prefabs,
            &self.palette,
            self.interpolation_alpha,
            self.consumer.cutaway_y(),
            self.consumer.front_cutaway_z(),
            camera_distance,
            self.weather,
        );
        let doors = self.sim.store().get(DOORS_SUMMARY_KEY).ok().flatten();
        let fog = self
            .sim
            .store()
            .get(WORLDGEN_FOG_VISIBILITY_KEY)
            .ok()
            .flatten();
        let transit = self.sim.store().get(TRANSIT_SUMMARY_KEY).ok().flatten();
        append_scene_overlays(
            &mut mesh,
            &self.consumer,
            self.interpolation_alpha,
            self.consumer.cutaway_y(),
            self.consumer.front_cutaway_z(),
            &SceneVisualOverlays {
                selected_pawn: self.selected_pawn,
                doors: doors.as_ref(),
                fog_visibility: fog.as_ref(),
                fog_bounds: self.fog_bounds,
                transit: transit.as_ref(),
                door_frame_material: MAT_DOOR_BULKHEAD,
                door_closed_glow_material: MAT_DOOR_LOCKED_GLOW,
                door_open_glow_material: MAT_DOOR_OPEN_GLOW,
            },
        );
        mesh
    }
}

mod city;
pub use city::build_stress_city;
mod rooftop;
mod stress_200;
mod tower_25d;
mod tower_25d_street;

pub use lib_scenario_contract::{STREET_REVEAL_MAX, STREET_REVEAL_MIN, TOWER_EXIT_DOOR_POS};
pub use rooftop::{build_rooftop_demo_scene, camera_for_preset};
pub use stress_200::{build_stress_200_enclave_scene, camera_for_stress_200_preset};
pub use tower_25d::{
    build_tower_25d_scene, build_tower_25d_scene_with_catalog, camera_for_tower_25d_preset,
};

#[cfg(test)]
mod tests;

struct Setup<'a>(&'a mut Simulation, &'a mut RenderDeltaConsumer);
impl lib_scenario_contract::ScenarioHost for Setup<'_> {
    fn advance(&mut self) {
        self.1.consume(self.0.sim_tick());
    }
    fn entity_ids(&self) -> Vec<EntityId> {
        self.0.entity_ids()
    }
    fn enqueue_command(&mut self, command: chromaturm_core::CoreCommand) {
        self.0.enqueue_command(command);
    }
}

/// Resolve a fresh tree for initial presentation or a display command. If the
/// display guest is absent, show stable keys instead of serialized messages.
pub fn project_hud(
    sim: &mut Simulation,
    command: Option<&chromaturm_core::ContractCommandEnvelope>,
) -> Result<Option<UiTree>, chromaturm_core::StoreError> {
    use lib_i18n_contract::LocalizedText;
    let mut tree = sim.project(lib_ui_contract::UI_TREE_KEY, command)?;
    if let Some(tree) = &mut tree {
        tree.map_text(|s| match LocalizedText::read(s) {
            LocalizedText::Literal(s) => s,
            LocalizedText::Key { id, .. } => id,
        });
    }
    Ok(tree)
}
