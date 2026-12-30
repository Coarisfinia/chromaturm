//! Data-driven simple blocky voxel prefabs for `app-chromaturm`'s native slice catalog.
//!
//! Strictly adheres to Chromaturm's simple-voxel-shapes rule (axis-aligned boxes only).

use chromaturm_core::{TAG_ACTOR_PAWN, TAG_POWERED_ELECTRONIC};
use lib_render_desc::{
    ExpressionVisorTable, LightColorSource, PrefabLightSpec, VisorStyle, VoxelBoxSpec, VoxelPrefab,
    VoxelPrefabRegistry,
};
use slice_acid_rain::{ELEMENT_ACID_PUDDLE, ELEMENT_RAIN_COLLECTOR, MAT_ACID_GREEN};
use slice_doors::{ELEMENT_EXTERIOR_DOOR, MAT_DOOR_BULKHEAD};
use slice_transport::{
    ELEMENT_FREIGHT_LIFT_CAGE, ELEMENT_MAG_RAIL_SPINE, ELEMENT_PNEUMATIC_TUBE, MAT_ACRYLIC_GLASS,
    MAT_FREIGHT_HAZARD, MAT_MAG_RAIL_GLOW,
};
use slice_vending::{ELEMENT_ANCIENT_VENDING_MACHINE, ELEMENT_LIVING_MEGACORP_VENDING_MACHINE};
use slice_voxel_build::{
    MAT_CATWALK_GRATE, MAT_CHROME_STEEL, MAT_NEON_AMBER, MAT_NEON_CONCRETE, MAT_NEON_CYAN,
    MAT_NEON_MAGENTA,
};

use crate::catalog::MAT_NEON_RED;

/// Assembles the data-driven blocky [`VoxelPrefabRegistry`] for all registered elements & tags.
pub fn build_prefab_registry() -> VoxelPrefabRegistry {
    let mut registry = VoxelPrefabRegistry::new(VoxelPrefab::generic_fallback(
        MAT_CHROME_STEEL,
        MAT_NEON_AMBER,
    ));

    let vending = vending_machine_prefab();
    registry.register_element("slice_faulty_vending:synth_noodle_vender", vending.clone());
    registry.register_element(ELEMENT_ANCIENT_VENDING_MACHINE, vending.clone());
    registry.register_element(ELEMENT_LIVING_MEGACORP_VENDING_MACHINE, vending.clone());
    registry.register_tag("food_dispenser", vending);

    let pawn = runner_pawn_prefab();
    registry.register_element("slice_movement:runner_pawn", pawn.clone());
    registry.register_element("core:actor_pawn", pawn.clone());
    registry.register_tag(TAG_ACTOR_PAWN, pawn.clone());
    registry.register_tag("pawn", pawn.clone());
    registry.register_tag("colonist", pawn);

    let bed = neon_bed_prefab();
    registry.register_element("slice_needs:neon_bed", bed.clone());
    registry.register_tag("bed", bed);

    let collector = rain_collector_prefab();
    registry.register_element(ELEMENT_RAIN_COLLECTOR, collector.clone());
    registry.register_tag("rain_collector", collector);

    let puddle = acid_puddle_prefab();
    registry.register_element(ELEMENT_ACID_PUDDLE, puddle.clone());
    registry.register_tag("acid_puddle", puddle);

    let mag_rail = mag_rail_spine_prefab();
    registry.register_element(ELEMENT_MAG_RAIL_SPINE, mag_rail.clone());
    registry.register_tag("mag_rail", mag_rail);

    let tube = pneumatic_tube_prefab();
    registry.register_element(ELEMENT_PNEUMATIC_TUBE, tube.clone());
    registry.register_tag("pneumatic_tube", tube);

    let lift = freight_lift_cage_prefab();
    registry.register_element(ELEMENT_FREIGHT_LIFT_CAGE, lift.clone());
    registry.register_tag("freight_lift", lift);

    let door = exterior_door_prefab();
    registry.register_element(ELEMENT_EXTERIOR_DOOR, door.clone());
    registry.register_tag("door", door);

    let terminal = rooftop_terminal_prefab();
    registry.register_tag(TAG_POWERED_ELECTRONIC, terminal.clone());
    registry.register_tag("electronic", terminal.clone());
    registry.register_tag("outdoor_gear", terminal);

    registry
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

fn neon_bed_prefab() -> VoxelPrefab {
    VoxelPrefab::new(vec![
        VoxelBoxSpec::fixed([-0.52, 0.0, -0.88], [0.52, 0.24, 0.88], MAT_CHROME_STEEL),
        VoxelBoxSpec::fixed([-0.46, 0.04, -0.82], [0.54, 0.14, 0.82], MAT_NEON_MAGENTA),
        VoxelBoxSpec::fixed([-0.48, 0.24, -0.82], [0.48, 0.50, 0.82], MAT_NEON_CONCRETE),
        VoxelBoxSpec::fixed([-0.36, 0.50, -0.74], [0.36, 0.66, -0.40], MAT_CHROME_STEEL),
        VoxelBoxSpec::fixed([-0.52, 0.24, -0.92], [0.52, 0.96, -0.78], MAT_NEON_CYAN),
    ])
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

/// 1-tile powered Mag-Rail / Bidirectional Grav-Pole spine spanning the background `-Z` layer.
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

/// High-speed translucent acrylic Pneumatic Transit Tube with glowing neon ring lights.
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

/// Open industrial Freight Lift / Counterweight Cage in the background `-Z` layer.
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

fn exterior_door_prefab() -> VoxelPrefab {
    VoxelPrefab::new(vec![
        // Compact architectural jamb posts flanking the doorway (dynamic overlay renders live state).
        VoxelBoxSpec::fixed([-0.48, 0.0, -0.52], [0.48, 3.05, -0.36], MAT_DOOR_BULKHEAD),
        VoxelBoxSpec::fixed([-0.48, 0.0, 0.36], [0.48, 3.05, 0.52], MAT_DOOR_BULKHEAD),
    ])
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
