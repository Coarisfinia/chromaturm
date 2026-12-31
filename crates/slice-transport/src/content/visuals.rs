use crate::*;
use lib_render_desc::{slots::*, *};
pub(crate) fn register(registry: &mut VoxelPrefabRegistry) {
    let mag_rail = mag_rail_spine_prefab();
    registry.register_element(ELEMENT_MAG_RAIL_SPINE, mag_rail.clone());
    registry.register_tag("mag_rail", mag_rail);
    let tube = pneumatic_tube_prefab();
    registry.register_element(ELEMENT_PNEUMATIC_TUBE, tube.clone());
    registry.register_tag("pneumatic_tube", tube);
    let lift = freight_lift_cage_prefab();
    registry.register_element(ELEMENT_FREIGHT_LIFT_CAGE, lift.clone());
    registry.register_tag("freight_lift", lift);
}
fn mag_rail_spine_prefab() -> VoxelPrefab {
    let mut boxes = vec![
        // Central brushed-steel vertical rail mast + glowing electric grav-core strip.
        VoxelBoxSpec::fixed([-0.18, 0.0, -0.22], [0.18, 15.6, 0.14], MAT_CHROME_STEEL),
        VoxelBoxSpec::fixed([-0.10, 0.1, 0.12], [0.10, 15.5, 0.24], MAT_MAG_RAIL_GLOW),
    ];
    // Glowing directional commuter magnetic collars at each floor landing.
    for y in [1.0_f32, 5.0, 10.0, 15.0] {
        boxes.push(VoxelBoxSpec::fixed(
            [-0.36, y, -0.28],
            [0.36, y + 0.24, 0.28],
            MAT_CHROME_STEEL,
        ));
        boxes.push(VoxelBoxSpec::fixed(
            [-0.30, y + 0.24, -0.24],
            [0.30, y + 0.36, 0.24],
            MAT_NEON_CYAN,
        ));
    }
    VoxelPrefab {
        boxes,
        alert_pip_boxes: Vec::new(),
        lights: vec![
            PrefabLightSpec {
                offset: [0.0, 7.0, 0.4],
                color: LightColorSource::Fixed([0.16, 0.72, 1.0]),
                intensity: 1.35,
                radius: 6.0,
            },
            PrefabLightSpec {
                offset: [0.0, 12.0, 0.4],
                color: LightColorSource::Fixed([0.16, 0.72, 1.0]),
                intensity: 1.35,
                radius: 6.0,
            },
        ],
        visor_table: None,
    }
}
fn pneumatic_tube_prefab() -> VoxelPrefab {
    let mut boxes = vec![
        // Translucent acrylic vertical shaft casing.
        VoxelBoxSpec::fixed([-0.42, 0.0, -0.42], [0.42, 15.8, 0.42], MAT_ACRYLIC_GLASS),
        // Glowing transit pod paused mid-flight inside the tube for clear readability.
        VoxelBoxSpec::fixed([-0.24, 6.2, -0.24], [0.24, 7.6, 0.24], MAT_CHROME_STEEL),
        VoxelBoxSpec::fixed([-0.26, 6.6, -0.26], [0.26, 7.1, 0.26], MAT_NEON_MAGENTA),
    ];
    // Neon accelerator ring lights spaced vertically every 2.5 tiles.
    for i in 0..=6 {
        let y = 0.6 + (i as f32) * 2.4;
        let ring_mat = if i % 2 == 0 {
            MAT_NEON_CYAN
        } else {
            MAT_NEON_MAGENTA
        };
        boxes.push(VoxelBoxSpec::fixed(
            [-0.48, y, -0.48],
            [0.48, y + 0.16, 0.48],
            ring_mat,
        ));
    }
    VoxelPrefab {
        boxes,
        alert_pip_boxes: Vec::new(),
        lights: vec![
            PrefabLightSpec {
                offset: [0.0, 6.8, 0.5],
                color: LightColorSource::Fixed([1.0, 0.18, 0.74]),
                intensity: 1.45,
                radius: 6.5,
            },
            PrefabLightSpec {
                offset: [0.0, 11.8, 0.5],
                color: LightColorSource::Fixed([0.08, 0.90, 1.0]),
                intensity: 1.40,
                radius: 6.5,
            },
        ],
        visor_table: None,
    }
}
fn freight_lift_cage_prefab() -> VoxelPrefab {
    VoxelPrefab {
        boxes: vec![
            // Twin heavy steel guide rails spanning all 4 floors.
            VoxelBoxSpec::fixed([-0.82, 0.0, -0.42], [-0.66, 15.8, -0.22], MAT_CHROME_STEEL),
            VoxelBoxSpec::fixed([0.66, 0.0, -0.42], [0.82, 15.8, -0.22], MAT_CHROME_STEEL),
            // Heavy counterweight block riding behind the cage on the upper floors.
            VoxelBoxSpec::fixed(
                [-0.46, 10.6, -0.48],
                [0.46, 12.2, -0.26],
                MAT_FREIGHT_HAZARD,
            ),
            // Open industrial freight platform & safety cage resting at Floor 1/2 transition.
            VoxelBoxSpec::fixed([-0.68, 5.2, -0.34], [0.68, 5.44, 0.42], MAT_CATWALK_GRATE),
            VoxelBoxSpec::fixed([-0.70, 5.14, 0.32], [0.70, 5.46, 0.44], MAT_FREIGHT_HAZARD),
            VoxelBoxSpec::fixed([-0.68, 5.44, -0.34], [-0.58, 7.6, -0.24], MAT_CHROME_STEEL),
            VoxelBoxSpec::fixed([0.58, 5.44, -0.34], [0.68, 7.6, -0.24], MAT_CHROME_STEEL),
            VoxelBoxSpec::fixed([-0.68, 7.48, -0.34], [0.68, 7.68, 0.36], MAT_CHROME_STEEL),
            VoxelBoxSpec::fixed([-0.62, 7.56, 0.24], [0.62, 7.72, 0.38], MAT_NEON_AMBER),
            // Heavy industrial cargo crate riding on the open freight lift platform.
            VoxelBoxSpec::fixed([-0.34, 5.44, -0.18], [0.34, 6.22, 0.26], MAT_FREIGHT_HAZARD),
        ],
        alert_pip_boxes: Vec::new(),
        lights: vec![PrefabLightSpec {
            offset: [0.0, 7.5, 0.5],
            color: LightColorSource::Fixed([1.0, 0.58, 0.12]),
            intensity: 1.45,
            radius: 6.5,
        }],
        visor_table: None,
    }
}
