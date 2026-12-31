use chromaturm_slice_sdk::TAG_POWERED_ELECTRONIC;
use lib_render_desc::{slots::*, *};
pub(crate) fn register(registry: &mut VoxelPrefabRegistry) {
    let vending = vending_machine_prefab();
    registry.register_element("slice_faulty_vending:synth_noodle_vender", vending.clone());
    registry.register_tag("food_dispenser", vending);
    let terminal = rooftop_terminal_prefab();
    registry.register_tag(TAG_POWERED_ELECTRONIC, terminal.clone());
    registry.register_tag("electronic", terminal.clone());
    registry.register_tag("outdoor_gear", terminal);
}
fn vending_machine_prefab() -> VoxelPrefab {
    VoxelPrefab {
        boxes: vec![
            VoxelBoxSpec::fixed([-0.48, 0.0, -0.40], [0.48, 0.18, 0.42], MAT_CHROME_STEEL),
            VoxelBoxSpec::fixed([-0.44, 0.18, -0.38], [0.44, 1.72, 0.34], MAT_NEON_CONCRETE),
            VoxelBoxSpec::fixed([-0.50, 0.16, -0.40], [-0.40, 1.92, 0.38], MAT_CHROME_STEEL),
            VoxelBoxSpec::fixed([0.40, 0.16, -0.40], [0.50, 1.92, 0.38], MAT_CHROME_STEEL),
            VoxelBoxSpec::fixed([-0.44, 1.72, -0.36], [0.44, 2.02, 0.42], MAT_NEON_MAGENTA),
            VoxelBoxSpec::fixed([-0.34, 0.88, 0.32], [0.34, 1.60, 0.42], MAT_NEON_CYAN),
            VoxelBoxSpec::fixed([-0.24, 0.34, 0.32], [0.24, 0.56, 0.40], MAT_NEON_AMBER),
        ],
        alert_pip_boxes: Vec::new(),
        lights: vec![PrefabLightSpec {
            offset: [0.0, 1.4, 0.95],
            color: LightColorSource::Fixed([0.10, 0.88, 1.0]),
            intensity: 1.45,
            radius: 5.5,
        }],
        visor_table: None,
    }
}
fn rooftop_terminal_prefab() -> VoxelPrefab {
    VoxelPrefab::new(vec![
        VoxelBoxSpec::fixed([-0.44, 0.0, -0.36], [0.44, 0.20, 0.38], MAT_CHROME_STEEL),
        VoxelBoxSpec::fixed([-0.40, 0.20, -0.32], [0.40, 1.42, 0.30], MAT_NEON_CONCRETE),
        VoxelBoxSpec::fixed([-0.44, 1.42, -0.36], [0.44, 1.56, 0.34], MAT_CHROME_STEEL),
        VoxelBoxSpec::fixed([0.22, 1.56, -0.10], [0.34, 1.98, 0.02], MAT_CHROME_STEEL),
        VoxelBoxSpec::fixed([-0.30, 0.78, 0.28], [0.30, 1.28, 0.36], MAT_NEON_CYAN),
        VoxelBoxSpec::fixed([-0.26, 0.42, 0.28], [0.26, 0.56, 0.35], MAT_NEON_AMBER),
    ])
}
