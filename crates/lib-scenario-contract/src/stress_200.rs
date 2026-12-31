use crate::stress_200_voxels::*;
use crate::{Actors, ScenarioHost};
use chromaturm_slice_sdk::*;
use lib_transport_contract::SetMoveTarget;
pub fn stress(sim: &mut impl ScenarioHost, acid_rain: bool) -> Actors {
    dispatch_stress_200_enclave_voxels(sim);

    // 1. Seed cyberpunk kiosk, bed, and utility props (strictly simple voxel prefabs).
    let vending_positions = [
        Vec3::new(6.0, 1.0, 13.0),
        Vec3::new(19.0, 1.0, 13.0),
        Vec3::new(19.0, 1.0, 21.0),
        Vec3::new(6.5, 5.0, 4.5),
        Vec3::new(20.5, 5.0, 5.5),
        Vec3::new(5.5, 9.0, 4.5),
    ];
    for pos in vending_positions {
        sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
            element_id: "slice_faulty_vending:synth_noodle_vender".into(),
            transform: Transform::from_xyz(pos.x, pos.y, pos.z),
            mesh: None,
        }));
    }

    let bed_positions = [
        Vec3::new(3.0, 1.0, 4.0),
        Vec3::new(3.0, 1.0, 7.0),
        Vec3::new(19.0, 1.0, 4.0),
    ];
    for pos in bed_positions {
        sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
            element_id: "slice_needs:neon_bed".into(),
            transform: Transform::from_xyz(pos.x, pos.y, pos.z),
            mesh: None,
        }));
    }

    let collector_positions = [
        Vec3::new(9.0, 9.0, 3.0),
        Vec3::new(24.0, 5.0, 3.0),
        Vec3::new(8.5, 5.0, 22.5),
    ];
    for pos in collector_positions {
        sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
            element_id: "slice_acid_rain:rain_collector".into(),
            transform: Transform::from_xyz(pos.x, pos.y, pos.z),
            mesh: None,
        }));
    }

    if acid_rain {
        for pos in [
            Vec3::new(16.0, 1.0, 18.0),
            Vec3::new(22.0, 1.0, 24.0),
            Vec3::new(7.0, 9.0, 7.0),
        ] {
            sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
                element_id: "slice_acid_rain:acid_puddle".into(),
                transform: Transform::from_xyz(pos.x, pos.y, pos.z),
                mesh: None,
            }));
        }
    }

    // 2. Spawn 210 blocky voxel runner pawns across ground plaza, mezzanines, skybridge & rooftop.
    let pawn_spawns = generate_stress_200_pawn_routes();
    assert!(
        pawn_spawns.len() >= 200,
        "stress-200 scene must spawn at least 200 pawns"
    );
    for &(start, _target) in &pawn_spawns {
        sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
            element_id: "slice_movement:runner_pawn".into(),
            transform: Transform::from_xyz(start.x, start.y, start.z),
            mesh: None,
        }));
    }

    // Tick 0: materialize all entities and build the bulk of the multi-story enclave.
    sim.advance();

    let all_ids = sim.entity_ids();
    let vender = all_ids[0];
    let vender_mid = all_ids[3];
    let vender_top = all_ids[5];
    let neon_bed = all_ids[vending_positions.len()];
    let prop_count = vending_positions.len()
        + bed_positions.len()
        + collector_positions.len()
        + if acid_rain { 3 } else { 0 };
    let pawn_ids = &all_ids[prop_count..];
    let runner_vending = pawn_ids[0];
    let runner_rooftop = *pawn_ids.last().expect("at least one rooftop pawn");

    // Dispatch SetMoveTarget Tier 4 contracts for every runner pawn.
    for (&pawn_id, &(_start, target)) in pawn_ids.iter().zip(pawn_spawns.iter()) {
        sim.dispatch_contract_command(&SetMoveTarget {
            entity: pawn_id,
            target,
        });
    }

    // Ticks 1..=18: finish enclave voxels, walk 210 pawns smoothly, and build rolling PerfSnapshot.
    for _ in 1..=18 {
        sim.advance();
    }

    // Tick 19: trigger synth-noodle vending malfunctions on 3 kiosks for sparks + contrast visors.
    for (kiosk, recipient) in [
        (vender, pawn_ids[0]),
        (vender_mid, pawn_ids[pawn_ids.len() / 2]),
        (vender_top, runner_rooftop),
    ] {
        sim.enqueue_command(CoreCommand::DispenseItem(DispenseItemCmd {
            dispenser: kiosk,
            recipient,
            item_element_id: "slice_faulty_vending:synth_noodles".into(),
        }));
    }
    sim.advance();

    Actors {
        vender,
        runner_vending,
        runner_rooftop,
        neon_bed,
        rooftop_kiosk: Some(vender_top),
        exit_door: None,
        selected_pawn: None,
    }
}
/// Returns `(start_pos, move_target)` pairs for 210 blocky runner pawns spread cleanly across
/// the 28x12x28 multi-story cyberpunk enclave.
fn generate_stress_200_pawn_routes() -> Vec<(Vec3, Vec3)> {
    let mut routes = Vec::with_capacity(210);

    let mut push_grid = |x0: f32,
                         z0: f32,
                         y: f32,
                         cols: usize,
                         rows: usize,
                         spacing_x: f32,
                         spacing_z: f32,
                         walk_dx: f32,
                         walk_dz: f32| {
        for r in 0..rows {
            for c in 0..cols {
                let jitter_x = (((r * 7 + c * 13) % 5) as f32 - 2.0) * 0.08;
                let jitter_z = (((r * 11 + c * 5) % 5) as f32 - 2.0) * 0.08;
                let sx = x0 + (c as f32) * spacing_x + jitter_x;
                let sz = z0 + (r as f32) * spacing_z + jitter_z;
                let dir = if (r + c).is_multiple_of(2) { 1.0 } else { -1.0 };
                let tx = (sx + walk_dx * dir).clamp(x0 - 0.3, x0 + (cols as f32) * spacing_x);
                let tz = (sz + walk_dz * dir).clamp(z0 - 0.3, z0 + (rows as f32) * spacing_z);
                routes.push((Vec3::new(sx, y, sz), Vec3::new(tx, y, tz)));
            }
        }
    };

    // 1. Ground plaza SE open neon courtyard (9 x 10 = 90 pawns)
    push_grid(13.2, 13.8, 1.0, 9, 10, 1.45, 1.32, 1.8, 1.4);
    // 2. Ground plaza sheltered NW + NE + SW lanes (40 pawns)
    push_grid(2.6, 2.6, 1.0, 5, 4, 1.9, 2.0, 1.5, 0.8);
    push_grid(16.8, 2.8, 1.0, 5, 4, 1.8, 2.0, 1.4, 0.9);
    // 3. Level 1 NW Mezzanine deck (6 x 4 = 24 pawns)
    push_grid(2.2, 2.2, 5.0, 6, 4, 1.72, 2.05, 1.4, 1.0);
    // 4. Level 1 NE Mezzanine deck (5 x 4 = 20 pawns)
    push_grid(17.2, 2.2, 5.0, 5, 4, 1.75, 2.05, 1.3, 1.0);
    // 5. Level 1 SW Terrace deck (5 x 4 = 20 pawns)
    push_grid(2.2, 16.2, 5.0, 5, 4, 1.75, 2.0, 1.3, 1.0);
    // 6. Level 2 Rooftop Penthouse deck (4 x 3 = 12 pawns)
    push_grid(2.4, 2.4, 9.0, 4, 3, 2.0, 2.1, 1.2, 0.9);
    // Additional skybridge (2) and upper-rooftop (2) runners -> 210 total pawns.
    routes.push((Vec3::new(13.8, 5.0, 5.2), Vec3::new(15.6, 5.0, 5.2)));
    routes.push((Vec3::new(15.2, 5.0, 6.6), Vec3::new(13.4, 5.0, 6.6)));
    routes.push((Vec3::new(3.5, 9.0, 8.2), Vec3::new(7.5, 9.0, 8.2)));
    routes.push((Vec3::new(8.2, 9.0, 5.0), Vec3::new(8.2, 9.0, 8.0)));

    routes
}
