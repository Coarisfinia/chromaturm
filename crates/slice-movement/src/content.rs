use chromaturm_slice_sdk::TAG_ACTOR_PAWN;
use lib_render_desc::{slots::*, *};
pub(crate) fn register(registry: &mut VoxelPrefabRegistry) {
    let pawn = runner_pawn_prefab();
    registry.register_element("slice_movement:runner_pawn", pawn.clone());
    registry.register_element("core:actor_pawn", pawn.clone());
    registry.register_tag(TAG_ACTOR_PAWN, pawn.clone());
    registry.register_tag("pawn", pawn.clone());
    registry.register_tag("colonist", pawn);
}
fn runner_visor_table() -> ExpressionVisorTable {
    let cyan = VisorStyle {
        material: MAT_NEON_CYAN,
        light_rgb: [0.06, 0.90, 1.0],
        show_alert_pip: false,
        alert_pip_material: MAT_NEON_RED,
    };
    let red_alert = VisorStyle {
        material: MAT_NEON_RED,
        light_rgb: [1.0, 0.16, 0.10],
        show_alert_pip: true,
        alert_pip_material: MAT_NEON_RED,
    };
    ExpressionVisorTable {
        neutral: cyan,
        happy: cyan,
        annoyed: red_alert,
        caffeinated: VisorStyle {
            material: MAT_NEON_MAGENTA,
            light_rgb: [1.0, 0.12, 0.68],
            show_alert_pip: false,
            alert_pip_material: MAT_NEON_RED,
        },
        exhausted: VisorStyle {
            material: MAT_NEON_AMBER,
            light_rgb: [1.0, 0.58, 0.12],
            show_alert_pip: false,
            alert_pip_material: MAT_NEON_RED,
        },
        cyberpsychosis_twitch: red_alert,
    }
}
fn runner_pawn_prefab() -> VoxelPrefab {
    VoxelPrefab {
        boxes: vec![
            VoxelBoxSpec::fixed([-0.22, 0.0, -0.14], [-0.04, 0.66, 0.14], MAT_NEON_CONCRETE),
            VoxelBoxSpec::fixed([0.04, 0.0, -0.14], [0.22, 0.66, 0.14], MAT_NEON_CONCRETE),
            VoxelBoxSpec::fixed([-0.28, 0.66, -0.18], [0.28, 1.28, 0.18], MAT_CHROME_STEEL),
            VoxelBoxSpec::visor([-0.26, 1.16, -0.20], [0.26, 1.26, 0.20]),
            VoxelBoxSpec::fixed([-0.42, 0.72, -0.12], [-0.28, 1.24, 0.12], MAT_NEON_CONCRETE),
            VoxelBoxSpec::fixed([0.28, 0.72, -0.12], [0.42, 1.24, 0.12], MAT_NEON_CONCRETE),
            VoxelBoxSpec::fixed([-0.20, 1.30, -0.18], [0.20, 1.72, 0.18], MAT_CHROME_STEEL),
            VoxelBoxSpec::visor([-0.23, 1.44, -0.22], [0.23, 1.58, 0.22]),
        ],
        alert_pip_boxes: vec![
            VoxelBoxSpec::alert_pip([-0.07, 1.94, -0.07], [0.07, 2.08, 0.07]),
            VoxelBoxSpec::alert_pip([-0.07, 2.14, -0.07], [0.07, 2.44, 0.07]),
        ],
        lights: vec![PrefabLightSpec {
            offset: [0.0, 1.65, 0.35],
            color: LightColorSource::ExpressionVisor,
            intensity: 1.05,
            radius: 4.0,
        }],
        visor_table: Some(runner_visor_table()),
    }
}
