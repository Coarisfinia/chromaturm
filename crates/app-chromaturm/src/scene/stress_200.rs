use std::ops::Add;

use super::RooftopDemoScene;
use chromaturm_core::{Simulation, SimulationConfig};
use chromaturm_shell::render_consumer::RenderDeltaConsumer;
use chromaturm_shell::renderer::math::Vec3f;
use chromaturm_shell::renderer::{Camera, CameraPreset, PointLight};

/// Camera framing tailored for the larger 28x12x28 `--stress-200` multi-story enclave.
pub fn camera_for_stress_200_preset(preset: CameraPreset) -> Camera {
    match preset {
        CameraPreset::Tactical => Camera {
            position: Vec3f::new(43.0, 29.5, 44.0),
            target: Vec3f::new(12.5, 3.8, 12.5),
            up: Vec3f::Y,
            fov_y_degrees: 38.0,
            near: 0.3,
            far: 200.0,
        },
        CameraPreset::Closeup => Camera {
            position: Vec3f::new(26.0, 14.0, 27.0),
            target: Vec3f::new(13.0, 3.0, 13.0),
            up: Vec3f::Y,
            fov_y_degrees: 38.0,
            near: 0.25,
            far: 160.0,
        },
        CameraPreset::SideMacro => Camera {
            position: Vec3f::new(14.0, 13.5, 52.0),
            target: Vec3f::new(14.0, 5.5, 12.0),
            up: Vec3f::Y,
            fov_y_degrees: 36.0,
            near: 0.3,
            far: 200.0,
        },
        CameraPreset::SideRoom => Camera {
            position: Vec3f::new(14.0, 6.2, 24.0),
            target: Vec3f::new(14.0, 3.5, 10.0),
            up: Vec3f::Y,
            fov_y_degrees: 36.0,
            near: 0.25,
            far: 160.0,
        },
    }
}

/// Builds a multi-story 28x12x28 cyberpunk voxel enclave populated with 210 active blocky
/// runner pawns across ground plaza, mezzanine decks, skybridges, and rooftop penthouse.
///
/// Captures rolling telemetry and respects `AGENTS.md`'s simple-voxel-shapes rule.
pub fn build_stress_200_enclave_scene(
    initial_cutaway_y: i32,
    camera_preset: CameraPreset,
    acid_rain: bool,
) -> Result<RooftopDemoScene, crate::runtime::Error> {
    let mut sim = Simulation::new(SimulationConfig {
        tick_hz: 20,
        max_ticks_per_frame: 5,
    });
    let mut consumer = RenderDeltaConsumer::new(initial_cutaway_y);
    let catalog = crate::runtime::mount(&mut sim, crate::runtime::catalog("stress", acid_rain)?)?;
    let lib_scenario_contract::Actors {
        vender,
        runner_vending,
        runner_rooftop,
        neon_bed,
        rooftop_kiosk,
        exit_door,
        selected_pawn,
    } = lib_scenario_contract::stress(&mut super::Setup(&mut sim, &mut consumer), acid_rain);
    let dirty_chunks_remeshed = consumer.drain_remesh_queue();
    let camera = camera_for_stress_200_preset(camera_preset);
    let weather = acid_rain
        .then(|| lib_scenario_contract::hooks::weather(sim.store()))
        .flatten();
    let mut accent_lights = vec![
        PointLight {
            position: Vec3f::new(20.0, 4.2, 20.0),
            color: Vec3f::new(0.06, 0.90, 1.0),
            intensity: 1.55,
            radius: 14.0,
        },
        PointLight {
            position: Vec3f::new(13.5, 4.0, 13.5),
            color: Vec3f::new(1.0, 0.14, 0.68),
            intensity: 1.55,
            radius: 13.0,
        },
        PointLight {
            position: Vec3f::new(6.0, 3.2, 6.0),
            color: Vec3f::new(0.08, 0.85, 1.0),
            intensity: 1.35,
            radius: 11.0,
        },
        PointLight {
            position: Vec3f::new(21.0, 7.2, 6.0),
            color: Vec3f::new(1.0, 0.18, 0.72),
            intensity: 1.40,
            radius: 11.5,
        },
        PointLight {
            position: Vec3f::new(6.0, 7.2, 20.0),
            color: Vec3f::new(0.05, 0.92, 1.0),
            intensity: 1.40,
            radius: 11.5,
        },
        PointLight {
            position: Vec3f::new(14.5, 6.8, 6.0),
            color: Vec3f::new(1.0, 0.62, 0.14),
            intensity: 1.35,
            radius: 9.5,
        },
        PointLight {
            position: Vec3f::new(5.5, 11.2, 5.5),
            color: Vec3f::new(0.08, 0.92, 1.0),
            intensity: 1.45,
            radius: 11.0,
        },
        PointLight {
            position: Vec3f::new(1.5, 11.5, 1.5),
            color: Vec3f::new(1.0, 0.58, 0.12),
            intensity: 1.40,
            radius: 10.0,
        },
        PointLight {
            position: Vec3f::new(26.5, 3.0, 26.5),
            color: Vec3f::new(0.05, 0.88, 1.0),
            intensity: 1.25,
            radius: 11.0,
        },
        PointLight {
            position: Vec3f::new(26.5, 6.5, 10.0),
            color: Vec3f::new(1.0, 0.58, 0.12),
            intensity: 1.25,
            radius: 9.5,
        },
        PointLight {
            position: Vec3f::new(10.0, 6.5, 25.0),
            color: Vec3f::new(1.0, 0.16, 0.66),
            intensity: 1.25,
            radius: 9.5,
        },
        PointLight {
            position: Vec3f::new(14.0, 3.2, 25.5),
            color: Vec3f::new(0.06, 0.90, 1.0),
            intensity: 1.20,
            radius: 10.5,
        },
    ];
    for &delta_light in consumer.active_lights() {
        let mut light = PointLight::from(delta_light);
        light.position = light.position.add(Vec3f::new(0.0, 1.35, 0.85));
        light.radius = light.radius.max(6.5);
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
