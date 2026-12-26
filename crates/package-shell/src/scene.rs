//! Milestone 2 Full 4-Slice Cyberpunk Rooftop Scene driven through `chromaturm-core`'s
//! fixed-timestep `Simulation` + `RenderDeltaConsumer`.
//!
//! All four uniform vertical slices actively contribute to the rendered frame:
//! - `slice-voxel-build`: constructs the 2-level cyberpunk rooftop apartment & catwalk
//! - `slice-movement`: walks both runners smoothly along waypoints (`TransformDelta` interpolation)
//! - `slice-needs`: tracks colonist needs/expressions and provides `slice_needs:neon_bed`
//! - `slice-faulty-vending`: triggers a malfunction on the synth-noodle vending machine,
//!   emitting `SparkEffectEvent`, `LightDelta`, mood penalty, and `ExpressionId::Annoyed`.

use std::ops::Add;

use chromaturm_core::{
    ChunkCoord, CoreCommand, DispenseItemCmd, EntityId, Simulation, SimulationConfig,
    SpawnEntityCmd, Transform, Vec3, VoxelPos,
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
use crate::renderer::{Camera, CameraPreset, PointLight};

/// Built Milestone 2 simulation world + shell delta consumer ready for rendering.
#[derive(Debug)]
pub struct RooftopDemoScene {
    pub sim: Simulation,
    pub consumer: RenderDeltaConsumer,
    pub dirty_chunks_remeshed: Vec<ChunkCoord>,
    pub vender: EntityId,
    pub runner_vending: EntityId,
    pub runner_rooftop: EntityId,
    pub neon_bed: EntityId,
    pub camera: Camera,
    pub camera_preset: CameraPreset,
    pub interpolation_alpha: f32,
    pub accent_lights: Vec<PointLight>,
}

/// Returns the camera framing for `preset` (tactical overview vs interior close-up).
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
    }
}

/// Populates a 2-level cyberpunk rooftop building & all 4 slices, stepping the simulation
/// so the final tick delivers live movement deltas, sparks, lights, and expression changes.
pub fn build_rooftop_demo_scene(
    initial_cutaway_y: i32,
    camera_preset: CameraPreset,
) -> RooftopDemoScene {
    let mut sim = Simulation::new(SimulationConfig {
        tick_hz: 20,
        max_ticks_per_frame: 5,
    });
    let mut consumer = RenderDeltaConsumer::new(initial_cutaway_y);

    // Budget 128 placements/tick so the 2-level structure finishes construction across ticks 0..=4.
    let mut voxel_slice = VoxelBuildSlice::new(128);
    enqueue_two_level_cyberpunk_rooftop(&mut voxel_slice);

    sim.mount_slice(Box::new(voxel_slice))
        .expect("mount slice-voxel-build");
    sim.mount_slice(Box::new(MovementSlice::new(0.45)))
        .expect("mount slice-movement");
    sim.mount_slice(Box::new(NeedsSlice::default()))
        .expect("mount slice-needs");
    // 100% malfunction probability in this demo run so spark + Annoyed reaction always fires.
    sim.mount_slice(Box::new(FaultyVendingSlice::new(0x2077, 100)))
        .expect("mount slice-faulty-vending");

    // Seed entities from all slices via typed CoreCommands:
    // EntityId(0,1): ground-floor synth-noodle vending machine facing +Z into the open arcade.
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "slice_faulty_vending:synth_noodle_vender".into(),
        transform: Transform::from_xyz(5.6, 1.0, 1.8),
        mesh: None,
    }));
    // EntityId(1,1): runner walking up to the vending machine (will get sparked & Annoyed).
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "slice_movement:runner_pawn".into(),
        transform: Transform::from_xyz(7.6, 1.0, 3.7),
        mesh: None,
    }));
    // EntityId(2,1): second runner strolling on the upper second-floor rooftop terrace (y = 6.0).
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "slice_movement:runner_pawn".into(),
        transform: Transform::from_xyz(2.1, 6.0, 3.2),
        mesh: None,
    }));
    // EntityId(3,1): neon apartment bed sheltered inside the ground-floor sleeping alcove.
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "slice_needs:neon_bed".into(),
        transform: Transform::from_xyz(1.9, 1.0, 2.5),
        mesh: None,
    }));

    // Tick 0: spawn entities and begin placing voxels.
    let d0 = sim.sim_tick();
    consumer.consume(d0);

    let ids = sim.entity_ids();
    let vender = ids[0];
    let runner_vending = ids[1];
    let runner_rooftop = ids[2];
    let neon_bed = ids[3];

    // Ticks 1..=4: complete 2-level voxel build and walk both runners smoothly across their floors.
    for step in 1..=4 {
        let t = step as f32 / 4.0;
        let vending_pos = Vec3::new(7.6, 1.0, 3.7).lerp(Vec3::new(5.6, 1.0, 3.7), t);
        let rooftop_pos = Vec3::new(2.1, 6.0, 3.2).lerp(Vec3::new(3.9, 6.0, 3.6), t);
        sim.enqueue_command(CoreCommand::MoveEntity(chromaturm_core::MoveEntityCmd {
            entity: runner_vending,
            transform: Transform {
                position: vending_pos,
                ..Transform::IDENTITY
            },
        }));
        sim.enqueue_command(CoreCommand::MoveEntity(chromaturm_core::MoveEntityCmd {
            entity: runner_rooftop,
            transform: Transform {
                position: rooftop_pos,
                ..Transform::IDENTITY
            },
        }));
        let delta = sim.sim_tick();
        consumer.consume(delta);
    }

    // Queue synth-noodle dispense right before Tick 5 so ItemDispensed fires on Tick 6 (final tick).
    sim.enqueue_command(CoreCommand::DispenseItem(DispenseItemCmd {
        dispenser: vender,
        recipient: runner_vending,
        item_element_id: "slice_faulty_vending:synth_noodles".into(),
    }));
    sim.enqueue_command(CoreCommand::MoveEntity(chromaturm_core::MoveEntityCmd {
        entity: runner_rooftop,
        transform: Transform::from_xyz(4.3, 6.0, 3.7),
    }));

    // Tick 5: DispenseItem emits ItemDispensed for Tick 6.
    let d5 = sim.sim_tick();
    consumer.consume(d5);

    // Tick 6 (final tick): FaultyVendingSlice emits spark + light_delta + Annoyed expression!
    // Also step rooftop runner one more increment so TransformDelta interpolation is live at render time.
    sim.enqueue_command(CoreCommand::MoveEntity(chromaturm_core::MoveEntityCmd {
        entity: runner_rooftop,
        transform: Transform::from_xyz(4.7, 6.0, 3.8),
    }));
    let d6 = sim.sim_tick();
    consumer.consume(d6);

    let dirty_chunks_remeshed = consumer.drain_remesh_queue();
    let camera = camera_for_preset(camera_preset);

    // Combine subtle scene accent lights with live RenderDelta::light_deltas.
    let mut accent_lights = vec![
        PointLight {
            position: Vec3f::new(9.8, 1.6, 5.5),
            color: Vec3f::new(0.04, 0.88, 1.0),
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
        // Elevate vending spark light slightly to align with the front dispenser burst.
        light.position = light.position.add(Vec3f::new(0.0, 1.35, 0.85));
        light.radius = light.radius.max(6.0);
        accent_lights.push(light);
    }

    RooftopDemoScene {
        sim,
        consumer,
        dirty_chunks_remeshed,
        vender,
        runner_vending,
        runner_rooftop,
        neon_bed,
        camera,
        camera_preset,
        interpolation_alpha: 0.5,
        accent_lights,
    }
}

/// Enqueues a 2-level cyberpunk rooftop building (ground-floor interior lounge + vending bay,
/// cantilevered upper-floor roof slab & rooftop terrace, neon signage, and catwalk grates).
fn enqueue_two_level_cyberpunk_rooftop(slice: &mut VoxelBuildSlice) {
    // 1. Ground-floor wet concrete slab (y = 0, 10x10) with glowing cyan perimeter & magenta interior strip.
    for x in 0..10 {
        for z in 0..10 {
            let mat = if (x == 9 && (2..8).contains(&z)) || (z == 9 && (2..8).contains(&x)) {
                MAT_NEON_CYAN
            } else if (x == 7 && (2..6).contains(&z)) || (z == 6 && (2..7).contains(&x)) {
                MAT_NEON_MAGENTA
            } else if (x == 5 || x == 6) && (7..9).contains(&z) {
                MAT_CATWALK_GRATE
            } else if (x == 9 && z == 9) || (x == 0 && z == 9) || (x == 9 && z == 0) {
                MAT_CHROME_STEEL
            } else {
                MAT_NEON_CONCRETE
            };
            slice.enqueue_build(VoxelPos::new(x, 0, z), mat);
        }
    }

    // Protruding cantilevered metal catwalk grates around the open front edges (y = 0).
    for z in 1..9 {
        slice.enqueue_build(VoxelPos::new(10, 0, z), MAT_CATWALK_GRATE);
    }
    for x in 1..9 {
        slice.enqueue_build(VoxelPos::new(x, 0, 10), MAT_CATWALK_GRATE);
    }
    slice.enqueue_build(VoxelPos::new(10, 0, 0), MAT_CHROME_STEEL);
    slice.enqueue_build(VoxelPos::new(10, 0, 9), MAT_CHROME_STEEL);
    slice.enqueue_build(VoxelPos::new(0, 0, 10), MAT_CHROME_STEEL);
    slice.enqueue_build(VoxelPos::new(9, 0, 10), MAT_CHROME_STEEL);

    // 2. Corner steel spine (y = 0..9) + glowing rooftop amber beacon at (0, 9, 0).
    for y in 0..9 {
        slice.enqueue_build(VoxelPos::new(0, y, 0), MAT_CHROME_STEEL);
    }
    slice.enqueue_build(VoxelPos::new(0, 9, 0), MAT_NEON_AMBER);

    // 3. Ground-floor back walls (y = 1..5) with glowing interior neon strips so cutaway interior glows.
    // Left wall (x = 0, z = 1..10): tall through level 2 for z <= 6, stepping down at front-left.
    for z in 1..10 {
        let max_y = if z <= 6 {
            5
        } else if z <= 8 {
            4
        } else {
            3
        };
        for y in 1..max_y {
            let mat = if z == 9 || z == 6 {
                MAT_CHROME_STEEL
            } else if y == 3 && (2..6).contains(&z) {
                MAT_NEON_CYAN
            } else {
                MAT_NEON_CONCRETE
            };
            slice.enqueue_build(VoxelPos::new(0, y, z), mat);
        }
    }

    // Right wall (z = 0, x = 1..10): tall through level 2 for x <= 7, stepping down at front-right.
    for x in 1..10 {
        let max_y = if x <= 7 {
            5
        } else if x <= 8 {
            4
        } else {
            3
        };
        for y in 1..max_y {
            let mat = if x == 9 || x == 7 {
                MAT_CHROME_STEEL
            } else if y == 3 && (2..6).contains(&x) {
                MAT_NEON_MAGENTA
            } else {
                MAT_NEON_CONCRETE
            };
            slice.enqueue_build(VoxelPos::new(x, y, 0), mat);
        }
    }

    // Ground-floor interior low divider counter between sleeping alcove and vending bay (y = 1).
    slice.enqueue_build(VoxelPos::new(3, 1, 1), MAT_NEON_CONCRETE);
    slice.enqueue_build(VoxelPos::new(3, 1, 2), MAT_CHROME_STEEL);

    // Ground-floor structural support columns framing the upper-floor overhang without blocking sightlines.
    for y in 1..5 {
        slice.enqueue_build(VoxelPos::new(1, y, 6), MAT_CHROME_STEEL);
        slice.enqueue_build(VoxelPos::new(7, y, 1), MAT_CHROME_STEEL);
    }

    // Foreground power-relay / cargo voxel stack tucked along the right plaza edge (unobstructed interior sightlines).
    slice.enqueue_build(VoxelPos::new(8, 1, 4), MAT_CHROME_STEEL);
    slice.enqueue_build(VoxelPos::new(8, 1, 5), MAT_NEON_CONCRETE);
    slice.enqueue_build(VoxelPos::new(8, 2, 4), MAT_NEON_AMBER);

    // 4. Second-floor / roof slab (y = 5) — sliced cleanly away when --cutaway-y 4!
    for x in 0..7 {
        for z in 0..6 {
            let mat = if (x == 6 && (1..5).contains(&z)) || (z == 5 && (1..6).contains(&x)) {
                MAT_NEON_CYAN
            } else if x == 6 && z == 5 {
                MAT_CHROME_STEEL
            } else {
                MAT_NEON_CONCRETE
            };
            slice.enqueue_build(VoxelPos::new(x, 5, z), mat);
        }
    }
    // Cantilevered upper-level catwalk balcony overhang around the roof slab (y = 5).
    for z in 1..6 {
        slice.enqueue_build(VoxelPos::new(7, 5, z), MAT_CATWALK_GRATE);
    }
    for x in 1..7 {
        slice.enqueue_build(VoxelPos::new(x, 5, 6), MAT_CATWALK_GRATE);
    }
    slice.enqueue_build(VoxelPos::new(7, 5, 0), MAT_CHROME_STEEL);
    slice.enqueue_build(VoxelPos::new(0, 5, 6), MAT_CHROME_STEEL);
    slice.enqueue_build(VoxelPos::new(7, 5, 6), MAT_CHROME_STEEL);
    slice.enqueue_build(VoxelPos::new(7, 6, 6), MAT_NEON_AMBER);

    // 5. Upper-level rooftop parapet & glowing neon rooftop sign walls (y = 6..9).
    for z in 1..6 {
        for y in 6..9 {
            let mat = if y == 7 && (2..5).contains(&z) {
                MAT_NEON_MAGENTA
            } else if z == 5 && y == 8 {
                MAT_CHROME_STEEL
            } else {
                MAT_NEON_CONCRETE
            };
            slice.enqueue_build(VoxelPos::new(0, y, z), mat);
        }
    }
    for x in 1..6 {
        for y in 6..9 {
            let mat = if y == 7 && (2..5).contains(&x) {
                MAT_NEON_CYAN
            } else if x == 5 && y == 8 {
                MAT_CHROME_STEEL
            } else {
                MAT_NEON_CONCRETE
            };
            slice.enqueue_build(VoxelPos::new(x, y, 0), mat);
        }
    }

    // Upper rooftop canopy cornice (y = 8) overhanging the corner.
    for z in 0..4 {
        slice.enqueue_build(VoxelPos::new(1, 8, z), MAT_CHROME_STEEL);
    }
    for x in 2..4 {
        slice.enqueue_build(VoxelPos::new(x, 8, 1), MAT_CHROME_STEEL);
    }
    slice.enqueue_build(VoxelPos::new(2, 8, 2), MAT_NEON_CYAN);
}
