use chromaturm_core::LightDelta;
use chromaturm_shell::renderer::{PointLight, math::Vec3f};
use std::ops::Add;
/// Curated per-floor cyberpunk lighting for the 4-story tower & exterior street.
pub(super) fn build_tower_25d_accent_lights(
    acid_rain: bool,
    active_lights: &[LightDelta],
) -> Vec<PointLight> {
    let mut accent_lights = vec![
        PointLight {
            position: Vec3f::new(6.0, 2.6, 1.5),
            color: Vec3f::new(0.05, 0.90, 1.0),
            intensity: 1.55,
            radius: 10.0,
        },
        PointLight {
            position: Vec3f::new(16.0, 2.6, 1.5),
            color: Vec3f::new(0.05, 0.90, 1.0),
            intensity: 1.55,
            radius: 10.0,
        },
        PointLight {
            position: Vec3f::new(6.0, 7.2, 3.2),
            color: Vec3f::new(1.0, 0.56, 0.12),
            intensity: 1.75,
            radius: 10.5,
        },
        PointLight {
            position: Vec3f::new(14.5, 7.2, 3.2),
            color: Vec3f::new(1.0, 0.16, 0.66),
            intensity: 1.65,
            radius: 10.5,
        },
        PointLight {
            position: Vec3f::new(6.0, 12.2, 3.0),
            color: Vec3f::new(1.0, 0.18, 0.70),
            intensity: 1.45,
            radius: 9.5,
        },
        PointLight {
            position: Vec3f::new(16.0, 12.2, 3.0),
            color: Vec3f::new(0.08, 0.88, 1.0),
            intensity: 1.45,
            radius: 9.5,
        },
        PointLight {
            position: Vec3f::new(11.0, 16.8, 3.0),
            color: if acid_rain {
                Vec3f::new(0.16, 0.98, 0.44)
            } else {
                Vec3f::new(0.08, 0.90, 1.0)
            },
            intensity: 1.55,
            radius: 12.0,
        },
        // Subtle streetlamp glow outside the exit door so silhouettes read through the fog shroud.
        PointLight {
            position: Vec3f::new(29.5, 8.2, 2.5),
            color: Vec3f::new(0.85, 0.22, 0.88),
            intensity: 1.25,
            radius: 10.0,
        },
    ];
    for &delta_light in active_lights {
        let mut light = PointLight::from(delta_light);
        light.position = light.position.add(Vec3f::new(0.0, 1.25, 0.85));
        light.radius = light.radius.max(6.5);
        accent_lights.push(light);
    }
    accent_lights
}
