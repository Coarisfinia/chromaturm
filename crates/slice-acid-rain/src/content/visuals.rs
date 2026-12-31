use crate::*;
use lib_render_desc::{slots::*, *};
pub(crate) fn register(registry: &mut VoxelPrefabRegistry) {
    let collector = rain_collector_prefab();
    registry.register_element(ELEMENT_RAIN_COLLECTOR, collector.clone());
    registry.register_tag("rain_collector", collector);
    let puddle = acid_puddle_prefab();
    registry.register_element(ELEMENT_ACID_PUDDLE, puddle.clone());
    registry.register_tag("acid_puddle", puddle);
}
fn rain_collector_prefab() -> VoxelPrefab {
    VoxelPrefab {
        boxes: vec![
            VoxelBoxSpec::fixed([-0.46, 0.0, -0.46], [0.46, 0.20, 0.46], MAT_CHROME_STEEL),
            VoxelBoxSpec::fixed([-0.34, 0.20, -0.34], [0.34, 0.92, 0.34], MAT_ACID_GREEN),
            VoxelBoxSpec::fixed([-0.48, 0.92, -0.48], [0.48, 1.08, -0.34], MAT_CHROME_STEEL),
            VoxelBoxSpec::fixed([-0.48, 0.92, 0.34], [0.48, 1.08, 0.48], MAT_CHROME_STEEL),
            VoxelBoxSpec::fixed([-0.48, 0.92, -0.34], [-0.34, 1.08, 0.34], MAT_CHROME_STEEL),
            VoxelBoxSpec::fixed([0.34, 0.92, -0.34], [0.48, 1.08, 0.34], MAT_CHROME_STEEL),
        ],
        alert_pip_boxes: Vec::new(),
        lights: vec![PrefabLightSpec {
            offset: [0.0, 1.15, 0.0],
            color: LightColorSource::Fixed([0.18, 1.0, 0.40]),
            intensity: 1.5,
            radius: 5.5,
        }],
        visor_table: None,
    }
}
fn acid_puddle_prefab() -> VoxelPrefab {
    VoxelPrefab {
        boxes: vec![
            VoxelBoxSpec::fixed([-0.55, 0.0, -0.42], [0.55, 0.07, 0.42], MAT_ACID_GREEN),
            VoxelBoxSpec::fixed([-0.32, 0.0, 0.42], [0.28, 0.06, 0.62], MAT_ACID_GREEN),
        ],
        alert_pip_boxes: Vec::new(),
        lights: vec![PrefabLightSpec {
            offset: [0.0, 0.45, 0.0],
            color: LightColorSource::Fixed([0.16, 1.0, 0.36]),
            intensity: 1.15,
            radius: 4.5,
        }],
        visor_table: None,
    }
}
