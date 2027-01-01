//! Advance the same simulation that produced the initial scene.
use app_chromaturm::scene::{RooftopDemoScene, project_hud};
use chromaturm_core::WorldQuery;
use chromaturm_shell::{
    egui_hud::ui_action_to_core_command,
    renderer::{RendererBackend, entities::DynamicVoxelMesh},
    window::*,
};
use lib_ui_contract::UiAction;
use std::ops::{Add, Sub};
use std::time::{Duration, Instant};

pub fn run(
    config: &ShellWindowConfig,
    scene: &mut RooftopDemoScene,
    distance: f32,
    mesh: DynamicVoxelMesh,
) -> Result<WindowRunReport, WindowRunError> {
    let chunks = scene.consumer.chunks().clone();
    let dirty = scene.dirty_chunks_remeshed.clone();
    let lights = scene.accent_lights.clone();
    let mut next = Instant::now();
    run_windowed_wgpu(
        config,
        WindowSceneData {
            chunks: &chunks,
            dirty_chunks: &dirty,
            lights: &lights,
            palette: scene.palette.clone(),
            camera: scene.camera,
            cutaway_y: scene.consumer.cutaway_y(),
            front_cutaway_z: scene.consumer.front_cutaway_z(),
            dynamic_mesh: Some(mesh),
            weather: scene.weather,
            ui_tree: scene.ui_tree.clone(),
            update: &mut |actions, backend, camera, mesh, tree| {
                for action in actions {
                    match action {
                        UiAction::Project(cmd) => {
                            *tree = project_hud(&mut scene.sim, Some(&cmd)).ok().flatten()
                        }
                        UiAction::Focus(id) => {
                            if let Some(tf) = scene.sim.entity_transform(id) {
                                let offset = camera.position.sub(camera.target);
                                camera.target = tf.position.into();
                                camera.position = camera.target.add(offset);
                            }
                        }
                        _ => {
                            if let Some(cmd) = ui_action_to_core_command(&action) {
                                scene.sim.enqueue_command(cmd)
                            }
                        }
                    }
                }
                if Instant::now() < next {
                    return;
                }
                next = Instant::now() + Duration::from_millis(100);
                let delta = scene.sim.sim_tick();
                let changed: Vec<_> = delta.dirty_chunks.iter().map(|d| d.coord).collect();
                scene.consumer.consume(delta);
                backend.sync_dirty_chunks(scene.consumer.chunks(), &changed);
                *tree = project_hud(&mut scene.sim, None).ok().flatten();
                scene.selected_pawn = tree.as_ref().and_then(|t| t.selected_pawn);
                *mesh = Some(scene.build_dynamic_mesh(Some(distance)));
            },
        },
    )
}
