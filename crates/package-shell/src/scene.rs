//! Milestone 1 Cyberpunk Rooftop Corner voxel scene driven through `slice-voxel-build`
//! and `chromaturm-core`'s fixed-timestep `Simulation` + `RenderDeltaConsumer`.

use std::ops::Add;

use chromaturm_core::{
    ChunkCoord, CoreCommand, DispenseItemCmd, EntityId, Simulation, SimulationConfig,
    SpawnEntityCmd, Transform, VoxelPos,
};
use slice_faulty_vending::FaultyVendingSlice;
use slice_movement::MovementSlice;
use slice_needs::NeedsSlice;
use slice_voxel_build::{
    MAT_CATWALK_GRATE, MAT_CHROME_STEEL, MAT_NEON_AMBER, MAT_NEON_CONCRETE, MAT_NEON_CYAN,
    MAT_NEON_MAGENTA, VoxelBuildSlice,
};

use crate::render_consumer::RenderDeltaConsumer;
use crate::renderer::math::Vec3f;
use crate::renderer::{Camera, PointLight};

/// Built Milestone 1 simulation world + shell delta consumer ready for rendering.
#[derive(Debug)]
pub struct RooftopDemoScene {
    pub sim: Simulation,
    pub consumer: RenderDeltaConsumer,
    pub dirty_chunks_remeshed: Vec<ChunkCoord>,
    pub vender: EntityId,
    pub runner: EntityId,
    pub camera: Camera,
    pub accent_lights: Vec<PointLight>,
}

/// Populates a stepped cyberpunk rooftop voxel platform/corner exclusively through
/// `slice-voxel-build` build designations and ticks the full 4-slice `Simulation`.
pub fn build_rooftop_demo_scene(initial_cutaway_y: i32) -> RooftopDemoScene {
    let mut sim = Simulation::new(SimulationConfig {
        tick_hz: 20,
        max_ticks_per_frame: 5,
    });
    let mut consumer = RenderDeltaConsumer::new(initial_cutaway_y);

    // Budget 64 placements/tick so the ~260-voxel stepped corner completes across ~5 ticks.
    let mut voxel_slice = VoxelBuildSlice::new(64);
    enqueue_cyberpunk_rooftop_corner(&mut voxel_slice);

    sim.mount_slice(Box::new(voxel_slice))
        .expect("mount slice-voxel-build");
    sim.mount_slice(Box::new(MovementSlice::new(0.5)))
        .expect("mount slice-movement");
    sim.mount_slice(Box::new(NeedsSlice::default()))
        .expect("mount slice-needs");
    sim.mount_slice(Box::new(FaultyVendingSlice::new(0x2077, 100)))
        .expect("mount slice-faulty-vending");

    // Seed rooftop apartment entities via typed CoreCommands.
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "slice_faulty_vending:synth_noodle_vender".into(),
        transform: Transform::from_xyz(2.0, 2.0, 1.5),
        mesh: None,
    }));
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "slice_movement:runner_pawn".into(),
        transform: Transform::from_xyz(3.5, 2.0, 3.0),
        mesh: None,
    }));

    // Tick 0 spawns entities and begins voxel construction.
    let d0 = sim.sim_tick();
    consumer.consume(d0);

    let ids = sim.entity_ids();
    let vender = ids[0];
    let runner = ids[1];

    // Queue a synth-noodle dispense on Tick 1 so FaultyVendingSlice fires spark + Annoyed face.
    sim.enqueue_command(CoreCommand::DispenseItem(DispenseItemCmd {
        dispenser: vender,
        recipient: runner,
        item_element_id: "slice_faulty_vending:synth_noodles".into(),
    }));

    // Run ticks 1..=6 so all queued voxel placements finish and slice events propagate.
    for _ in 0..6 {
        let delta = sim.sim_tick();
        consumer.consume(delta);
    }

    let dirty_chunks_remeshed = consumer.drain_remesh_queue();

    // Elevated 3/4 isometric-perspective corner angle framing the full stepped diorama with clean margins.
    let camera = Camera {
        position: Vec3f::new(19.8, 13.9, 20.2),
        target: Vec3f::new(4.2, 2.8, 4.2),
        up: Vec3f::Y,
        fov_y_degrees: 36.0,
        near: 0.25,
        far: 120.0,
    };

    // Subtle atmospheric neon rim/spark lights supplementing chunk emissive clusters.
    let mut accent_lights = vec![
        PointLight {
            position: Vec3f::new(9.2, 1.4, 5.0),
            color: Vec3f::new(0.04, 0.88, 1.0),
            intensity: 1.35,
            radius: 7.5,
        },
        PointLight {
            position: Vec3f::new(5.0, 2.4, 6.2),
            color: Vec3f::new(1.0, 0.12, 0.66),
            intensity: 1.30,
            radius: 7.0,
        },
    ];
    for &delta_light in consumer.active_lights() {
        accent_lights.push(PointLight::from(delta_light));
    }
    for spark in consumer.recent_sparks() {
        accent_lights.push(PointLight {
            position: Vec3f::from(spark.position).add(Vec3f::new(0.5, 1.1, 0.8)),
            color: Vec3f::new(1.0, 0.76, 0.24),
            intensity: 1.8 * spark.intensity.max(0.5),
            radius: 5.5,
        });
    }

    RooftopDemoScene {
        sim,
        consumer,
        dirty_chunks_remeshed,
        vender,
        runner,
        camera,
        accent_lights,
    }
}

/// Enqueues a stepped cyberpunk rooftop platform/corner with wet concrete, catwalk grates,
/// brushed chrome steel columns, and glowing cyan/magenta/amber neon accents.
fn enqueue_cyberpunk_rooftop_corner(slice: &mut VoxelBuildSlice) {
    // 1. Main wet-concrete deck (y = 0, 9x9) with inset drainage catwalk & glowing cyan perimeter trim.
    for x in 0..9 {
        for z in 0..9 {
            let mat = if (x == 8 && (2..7).contains(&z)) || (z == 8 && (2..6).contains(&x)) {
                MAT_NEON_CYAN
            } else if x == 5 && (5..8).contains(&z) {
                MAT_CATWALK_GRATE
            } else if (x == 8 && z == 8) || (x == 0 && z == 8) || (x == 8 && z == 0) {
                MAT_CHROME_STEEL
            } else {
                MAT_NEON_CONCRETE
            };
            slice.enqueue_build(VoxelPos::new(x, 0, z), mat);
        }
    }

    // Protruding cantilevered metal catwalk grates along the two open rooftop edges (y = 0).
    for z in 1..8 {
        slice.enqueue_build(VoxelPos::new(9, 0, z), MAT_CATWALK_GRATE);
    }
    for x in 1..7 {
        slice.enqueue_build(VoxelPos::new(x, 0, 9), MAT_CATWALK_GRATE);
    }
    slice.enqueue_build(VoxelPos::new(9, 0, 0), MAT_CHROME_STEEL);
    slice.enqueue_build(VoxelPos::new(9, 0, 8), MAT_CHROME_STEEL);
    slice.enqueue_build(VoxelPos::new(0, 0, 9), MAT_CHROME_STEEL);
    slice.enqueue_build(VoxelPos::new(7, 0, 9), MAT_CHROME_STEEL);

    // 2. Stepped mezzanine terrace (y = 1) with glowing magenta edge trim and corner stairs.
    for x in 1..6 {
        for z in 1..6 {
            let mat = if (x == 5 && (2..5).contains(&z)) || (z == 5 && (2..5).contains(&x)) {
                MAT_NEON_MAGENTA
            } else if x == 5 && z == 5 {
                MAT_CHROME_STEEL
            } else if x == 5 && z == 1 {
                MAT_CATWALK_GRATE
            } else {
                MAT_NEON_CONCRETE
            };
            slice.enqueue_build(VoxelPos::new(x, 1, z), mat);
        }
    }
    // Wide catwalk step apron leading onto the mezzanine from the right side.
    slice.enqueue_build(VoxelPos::new(6, 0, 2), MAT_CATWALK_GRATE);
    slice.enqueue_build(VoxelPos::new(6, 0, 3), MAT_CATWALK_GRATE);
    slice.enqueue_build(VoxelPos::new(6, 0, 4), MAT_CATWALK_GRATE);

    // 3. Architectural L-shaped corner back walls (x = 0 and z = 0) with stepped skyline.
    // Structural chrome-steel corner column & antenna mast.
    for y in 0..8 {
        slice.enqueue_build(VoxelPos::new(0, y, 0), MAT_CHROME_STEEL);
    }
    slice.enqueue_build(VoxelPos::new(0, 8, 0), MAT_NEON_AMBER);

    // Left wall (x = 0, z = 1..9) facing +X.
    for z in 1..9 {
        let height = if z <= 5 {
            6
        } else if z <= 7 {
            4
        } else {
            3
        };
        for y in 1..height {
            let mat = if z == 8 {
                MAT_CHROME_STEEL
            } else if y == 4 && (2..5).contains(&z) {
                MAT_NEON_CYAN
            } else if y == 5 && z == 5 {
                MAT_CHROME_STEEL
            } else {
                MAT_NEON_CONCRETE
            };
            slice.enqueue_build(VoxelPos::new(0, y, z), mat);
        }
    }

    // Right wall (z = 0, x = 1..9) facing +Z.
    for x in 1..9 {
        let height = if x <= 5 {
            6
        } else if x <= 7 {
            4
        } else {
            3
        };
        for y in 1..height {
            let mat = if x == 8 {
                MAT_CHROME_STEEL
            } else if y == 4 && (2..5).contains(&x) {
                MAT_NEON_MAGENTA
            } else if x == 6 && (1..4).contains(&y) {
                MAT_NEON_CYAN
            } else {
                MAT_NEON_CONCRETE
            };
            slice.enqueue_build(VoxelPos::new(x, y, 0), mat);
        }
    }

    // 4. Overhanging rooftop canopy cornice (y = 6) with glowing cyan underside accent.
    for z in 0..5 {
        slice.enqueue_build(VoxelPos::new(1, 6, z), MAT_CHROME_STEEL);
    }
    for x in 2..5 {
        slice.enqueue_build(VoxelPos::new(x, 6, 1), MAT_CHROME_STEEL);
    }
    slice.enqueue_build(VoxelPos::new(2, 6, 2), MAT_NEON_CYAN);

    // 5. Elevated side catwalk balcony along the left wall (y = 3) with steel strut & amber beacon.
    for z in 5..8 {
        slice.enqueue_build(VoxelPos::new(1, 3, z), MAT_CATWALK_GRATE);
        slice.enqueue_build(VoxelPos::new(2, 3, z), MAT_CATWALK_GRATE);
    }
    slice.enqueue_build(VoxelPos::new(2, 1, 7), MAT_CHROME_STEEL);
    slice.enqueue_build(VoxelPos::new(2, 2, 7), MAT_CHROME_STEEL);
    slice.enqueue_build(VoxelPos::new(2, 4, 7), MAT_NEON_AMBER);

    // 6. Rooftop synth-noodle vending kiosk / server block on the upper terrace.
    for y in 2..4 {
        slice.enqueue_build(VoxelPos::new(2, y, 1), MAT_CHROME_STEEL);
        slice.enqueue_build(VoxelPos::new(3, y, 1), MAT_NEON_CONCRETE);
    }
    slice.enqueue_build(VoxelPos::new(2, 3, 2), MAT_NEON_MAGENTA);
    slice.enqueue_build(VoxelPos::new(3, 2, 2), MAT_NEON_CYAN);
    slice.enqueue_build(VoxelPos::new(2, 4, 1), MAT_NEON_CONCRETE);
    slice.enqueue_build(VoxelPos::new(3, 4, 1), MAT_CHROME_STEEL);

    // 7. Foreground cargo / power relay crate stack on the lower deck (x=6..8, z=6..8).
    slice.enqueue_build(VoxelPos::new(7, 1, 6), MAT_CHROME_STEEL);
    slice.enqueue_build(VoxelPos::new(7, 1, 7), MAT_NEON_CONCRETE);
    slice.enqueue_build(VoxelPos::new(6, 1, 7), MAT_NEON_CONCRETE);
    slice.enqueue_build(VoxelPos::new(7, 2, 7), MAT_CHROME_STEEL);
    slice.enqueue_build(VoxelPos::new(7, 2, 6), MAT_NEON_AMBER);
}
