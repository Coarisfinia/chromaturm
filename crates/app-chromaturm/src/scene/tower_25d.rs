use super::RooftopDemoScene;
use super::{
    STREET_REVEAL_MAX, STREET_REVEAL_MIN, tower_25d_street::build_tower_25d_accent_lights,
};
use chromaturm_core::{Simulation, SimulationConfig};
use chromaturm_shell::render_consumer::RenderDeltaConsumer;
use chromaturm_shell::renderer::math::Vec3f;
use chromaturm_shell::renderer::{Camera, CameraPreset};

/// Camera framing tailored for the 4-story 2.5D side-view cyberpunk tower diorama (`--tower-25d`).
///
/// Looks straight into the sliced front cross-section from `+Z` toward `-Z` with a gentle
/// ~10 deg downward tilt (`1B`) and continuous macro-to-micro zoom (`SideMacro` -> `SideRoom`).
pub fn camera_for_tower_25d_preset(preset: CameraPreset) -> Camera {
    match preset {
        CameraPreset::SideMacro | CameraPreset::Tactical => Camera {
            // 9.99 deg downward tilt framing the 4-story tower, exit door & fogged cyberpunk street
            position: Vec3f::new(16.5, 16.2, 44.0),
            target: Vec3f::new(16.5, 8.8, 2.0),
            up: Vec3f::Y,
            fov_y_degrees: 36.0,
            near: 0.3,
            far: 180.0,
        },
        CameraPreset::SideRoom | CameraPreset::Closeup => Camera {
            // Smooth continuous zoom along the same +Z -> -Z axis at ~10.0 deg downward tilt
            // right into the Floor 1 street-level ramen/vending lounge for micro Sims domesticity.
            // atan2(8.35 - 6.3, 14.1 - 2.5) = 10.02 deg
            position: Vec3f::new(10.5, 8.35, 14.1),
            target: Vec3f::new(10.5, 6.3, 2.5),
            up: Vec3f::Y,
            fov_y_degrees: 36.0,
            near: 0.2,
            far: 140.0,
        },
    }
}

/// Builds the 4-story, 22-tile-wide 2.5D side-view cyberpunk tower diorama (`--tower-25d`),
/// driven by discovered components via the Central Event Bus.
pub fn build_tower_25d_scene(
    initial_cutaway_y: i32,
    camera_preset: CameraPreset,
    acid_rain: bool,
) -> Result<RooftopDemoScene, crate::runtime::Error> {
    build_tower_25d_scene_with_catalog(
        initial_cutaway_y,
        camera_preset,
        acid_rain,
        crate::runtime::catalog("tower", acid_rain)?,
    )
}

pub fn build_tower_25d_scene_with_catalog(
    initial_cutaway_y: i32,
    camera_preset: CameraPreset,
    acid_rain: bool,
    catalog: chromaturm_shell::catalog::SliceCatalog,
) -> Result<RooftopDemoScene, crate::runtime::Error> {
    let mut sim = Simulation::new(SimulationConfig {
        tick_hz: 20,
        max_ticks_per_frame: 5,
    });
    let mut consumer = RenderDeltaConsumer::new(initial_cutaway_y);
    // Auto-cull the camera-facing front facade built at z = 6 (keep z <= 5).
    consumer.set_front_cutaway_z(Some(5));
    let catalog = crate::runtime::mount(&mut sim, catalog)?;
    let lib_scenario_contract::Actors {
        vender,
        runner_vending,
        runner_rooftop,
        neon_bed,
        rooftop_kiosk,
        exit_door,
        selected_pawn,
    } = lib_scenario_contract::tower(&mut super::Setup(&mut sim, &mut consumer), acid_rain);
    use chromaturm_core::SliceContractCommand;
    let preference = std::env::var("CHROMATURM_LOCALE")
        .ok()
        .map(|lang| lib_i18n_contract::SetActiveLocaleCmd(lang).to_envelope());
    let ui_tree = super::project_hud(&mut sim, preference.as_ref())?;

    let dirty_chunks_remeshed = consumer.drain_remesh_queue();
    let camera = camera_for_tower_25d_preset(camera_preset);
    let weather = acid_rain
        .then(|| lib_scenario_contract::hooks::weather(sim.store()))
        .flatten();
    let accent_lights = build_tower_25d_accent_lights(acid_rain, consumer.active_lights());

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
        fog_bounds: Some((STREET_REVEAL_MIN, STREET_REVEAL_MAX)),
        weather,
        camera,
        camera_preset,
        interpolation_alpha: 0.5,
        accent_lights,
        ui_tree,
    })
}
