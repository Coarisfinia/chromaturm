use std::ops::Add;

use super::RooftopDemoScene;
use chromaturm_core::{Simulation, SimulationConfig};
use chromaturm_shell::render_consumer::RenderDeltaConsumer;
use chromaturm_shell::renderer::math::Vec3f;
use chromaturm_shell::renderer::{Camera, CameraPreset, PointLight};

/// Returns the camera framing for `preset` (tactical overview, interior close-up, or 2.5D side view).
pub fn camera_for_preset(preset: CameraPreset) -> Camera {
    match preset {
        CameraPreset::Tactical => Camera {
            position: Vec3f::new(23.5, 16.4, 24.0),
            target: Vec3f::new(4.9, 3.2, 4.9),
            up: Vec3f::Y,
            fov_y_degrees: 36.0,
            near: 0.25,
            far: 140.0,
        },
        CameraPreset::Closeup => Camera {
            position: Vec3f::new(12.2, 8.6, 12.8),
            target: Vec3f::new(4.3, 1.9, 3.3),
            up: Vec3f::Y,
            fov_y_degrees: 37.0,
            near: 0.2,
            far: 100.0,
        },
        CameraPreset::SideMacro => Camera {
            position: Vec3f::new(5.0, 8.2, 26.0),
            target: Vec3f::new(5.0, 4.2, 4.0),
            up: Vec3f::Y,
            fov_y_degrees: 36.0,
            near: 0.25,
            far: 140.0,
        },
        CameraPreset::SideRoom => Camera {
            position: Vec3f::new(5.0, 4.4, 14.5),
            target: Vec3f::new(5.0, 2.4, 3.5),
            up: Vec3f::Y,
            fov_y_degrees: 36.0,
            near: 0.2,
            far: 100.0,
        },
    }
}

/// Populates the 2-level cyberpunk rooftop building (4 slices by default, 5 slices when
/// `acid_rain` is `true`) and steps fixed-timestep simulation ticks via the Event Bus.
pub fn build_rooftop_demo_scene(
    initial_cutaway_y: i32,
    camera_preset: CameraPreset,
    acid_rain: bool,
) -> Result<RooftopDemoScene, crate::runtime::Error> {
    let mut sim = Simulation::new(SimulationConfig {
        tick_hz: 20,
        max_ticks_per_frame: 5,
    });
    let mut consumer = RenderDeltaConsumer::new(initial_cutaway_y);
    let catalog = crate::runtime::mount(&mut sim, crate::runtime::catalog("roof", acid_rain)?)?;
    let lib_scenario_contract::Actors {
        vender,
        runner_vending,
        runner_rooftop,
        neon_bed,
        rooftop_kiosk,
        exit_door,
        selected_pawn,
    } = lib_scenario_contract::roof(&mut super::Setup(&mut sim, &mut consumer), acid_rain);
    let dirty_chunks_remeshed = consumer.drain_remesh_queue();
    let camera = camera_for_preset(camera_preset);
    let weather = acid_rain
        .then(|| lib_scenario_contract::hooks::weather(sim.store()))
        .flatten();
    let mut accent_lights = vec![
        PointLight {
            position: Vec3f::new(9.8, 1.6, 5.5),
            color: if acid_rain {
                Vec3f::new(0.14, 0.96, 0.44)
            } else {
                Vec3f::new(0.04, 0.88, 1.0)
            },
            intensity: 1.25,
            radius: 8.0,
        },
        PointLight {
            position: Vec3f::new(4.2, 2.6, 4.2),
            color: Vec3f::new(1.0, 0.14, 0.68),
            intensity: 1.35,
            radius: 7.5,
        },
    ];
    for &delta_light in consumer.active_lights() {
        let mut light = PointLight::from(delta_light);
        light.position = light.position.add(Vec3f::new(0.0, 1.35, 0.85));
        light.radius = light.radius.max(6.0);
        accent_lights.push(light);
    }

    drop(catalog.setup_guard);
    Ok(RooftopDemoScene {
        sim,
        consumer,
        palette: catalog.materials,
        prefabs: catalog.prefabs,
        dirty_chunks_remeshed,
        vender,
        runner_vending,
        runner_rooftop,
        neon_bed,
        rooftop_kiosk,
        exit_door,
        selected_pawn,
        fog_bounds: None,
        weather,
        camera,
        camera_preset,
        interpolation_alpha: 0.5,
        accent_lights,
        ui_tree: None,
    })
}
