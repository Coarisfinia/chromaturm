use crate::{Actors, ScenarioHost};
use chromaturm_slice_sdk::build::DesignateBuild;
use chromaturm_slice_sdk::*;
use lib_render_desc::slots::*;
use lib_transport_contract::SetMoveTarget;
pub fn roof(sim: &mut impl ScenarioHost, acid_rain: bool) -> Actors {
    dispatch_two_level_cyberpunk_rooftop(sim);
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "slice_faulty_vending:synth_noodle_vender".into(),
        transform: Transform::from_xyz(5.6, 1.0, 1.8),
        mesh: None,
    }));
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "slice_movement:runner_pawn".into(),
        transform: Transform::from_xyz(6.2, 1.0, 3.7),
        mesh: None,
    }));
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "slice_movement:runner_pawn".into(),
        transform: Transform::from_xyz(2.8, 6.0, 3.4),
        mesh: None,
    }));
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "slice_needs:neon_bed".into(),
        transform: Transform::from_xyz(1.9, 1.0, 2.5),
        mesh: None,
    }));

    if acid_rain {
        sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
            element_id: "slice_faulty_vending:synth_noodle_vender".into(),
            transform: Transform::from_xyz(2.3, 6.0, 3.6),
            mesh: None,
        }));
        sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
            element_id: "slice_acid_rain:rain_collector".into(),
            transform: Transform::from_xyz(5.4, 6.0, 1.8),
            mesh: None,
        }));
        sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
            element_id: "slice_acid_rain:acid_puddle".into(),
            transform: Transform::from_xyz(4.0, 6.0, 4.7),
            mesh: None,
        }));
        sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
            element_id: "slice_acid_rain:acid_puddle".into(),
            transform: Transform::from_xyz(8.2, 1.0, 7.6),
            mesh: None,
        }));
    }

    // Tick 0: spawn entities and begin placing voxels.
    sim.advance();

    let ids = sim.entity_ids();
    let vender = ids[0];
    let runner_vending = ids[1];
    let runner_rooftop = ids[2];
    let neon_bed = ids[3];
    let rooftop_kiosk = if acid_rain { Some(ids[4]) } else { None };

    // Direct both runners via Tier 4 SetMoveTarget contract commands handled by MovementSlice.
    sim.dispatch_contract_command(&SetMoveTarget {
        entity: runner_vending,
        target: Vec3::new(5.6, 1.0, 3.7),
    });
    sim.dispatch_contract_command(&SetMoveTarget {
        entity: runner_rooftop,
        target: Vec3::new(4.7, 6.0, 3.8),
    });

    // Ticks 1..=5: complete 2-level voxel build and walk both runners smoothly via MovementSlice.
    for _ in 1..=5 {
        sim.advance();
    }

    // Tick 6: dispense synth-noodles (settling DispenseItem -> FaultyVending -> Needs -> Expression in 1 tick!).
    if !acid_rain {
        sim.enqueue_command(CoreCommand::DispenseItem(DispenseItemCmd {
            dispenser: vender,
            recipient: runner_vending,
            item_element_id: "slice_faulty_vending:synth_noodles".into(),
        }));
    }
    sim.advance();

    Actors {
        vender,
        runner_vending,
        runner_rooftop,
        neon_bed,
        rooftop_kiosk,
        exit_door: None,
        selected_pawn: None,
    }
}
fn dispatch_two_level_cyberpunk_rooftop(sim: &mut impl ScenarioHost) {
    let mut designate = |pos: VoxelPos, material| {
        sim.dispatch_contract_command(&DesignateBuild { pos, material });
    };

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
            designate(VoxelPos::new(x, 0, z), mat);
        }
    }

    // Protruding cantilevered metal catwalk grates around the open front edges (y = 0).
    for z in 1..9 {
        designate(VoxelPos::new(10, 0, z), MAT_CATWALK_GRATE);
    }
    for x in 1..9 {
        designate(VoxelPos::new(x, 0, 10), MAT_CATWALK_GRATE);
    }
    designate(VoxelPos::new(10, 0, 0), MAT_CHROME_STEEL);
    designate(VoxelPos::new(10, 0, 9), MAT_CHROME_STEEL);
    designate(VoxelPos::new(0, 0, 10), MAT_CHROME_STEEL);
    designate(VoxelPos::new(9, 0, 10), MAT_CHROME_STEEL);

    // 2. Corner steel spine (y = 0..9) + glowing rooftop amber beacon at (0, 9, 0).
    for y in 0..9 {
        designate(VoxelPos::new(0, y, 0), MAT_CHROME_STEEL);
    }
    designate(VoxelPos::new(0, 9, 0), MAT_NEON_AMBER);

    // 3. Ground-floor back walls (y = 1..5).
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
            designate(VoxelPos::new(0, y, z), mat);
        }
    }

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
            designate(VoxelPos::new(x, y, 0), mat);
        }
    }

    // Ground-floor interior low divider counter.
    designate(VoxelPos::new(3, 1, 1), MAT_NEON_CONCRETE);
    designate(VoxelPos::new(3, 1, 2), MAT_CHROME_STEEL);

    // Ground-floor structural support columns.
    for y in 1..5 {
        designate(VoxelPos::new(1, y, 6), MAT_CHROME_STEEL);
        designate(VoxelPos::new(7, y, 1), MAT_CHROME_STEEL);
    }

    // Foreground power-relay / cargo voxel stack.
    designate(VoxelPos::new(8, 1, 4), MAT_CHROME_STEEL);
    designate(VoxelPos::new(8, 1, 5), MAT_NEON_CONCRETE);
    designate(VoxelPos::new(8, 2, 4), MAT_NEON_AMBER);

    // 4. Second-floor / roof slab (y = 5).
    for x in 0..7 {
        for z in 0..6 {
            let mat = if (x == 6 && (1..5).contains(&z)) || (z == 5 && (1..6).contains(&x)) {
                MAT_NEON_CYAN
            } else if x == 6 && z == 5 {
                MAT_CHROME_STEEL
            } else {
                MAT_NEON_CONCRETE
            };
            designate(VoxelPos::new(x, 5, z), mat);
        }
    }
    for z in 1..6 {
        designate(VoxelPos::new(7, 5, z), MAT_CATWALK_GRATE);
    }
    for x in 1..7 {
        designate(VoxelPos::new(x, 5, 6), MAT_CATWALK_GRATE);
    }
    designate(VoxelPos::new(7, 5, 0), MAT_CHROME_STEEL);
    designate(VoxelPos::new(0, 5, 6), MAT_CHROME_STEEL);
    designate(VoxelPos::new(7, 5, 6), MAT_CHROME_STEEL);
    designate(VoxelPos::new(7, 6, 6), MAT_NEON_AMBER);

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
            designate(VoxelPos::new(0, y, z), mat);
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
            designate(VoxelPos::new(x, y, 0), mat);
        }
    }

    // Upper rooftop canopy cornice (y = 8).
    for z in 0..4 {
        designate(VoxelPos::new(1, 8, z), MAT_CHROME_STEEL);
    }
    for x in 2..4 {
        designate(VoxelPos::new(x, 8, 1), MAT_CHROME_STEEL);
    }
    designate(VoxelPos::new(2, 8, 2), MAT_NEON_CYAN);
}
