use crate::{Actors, ScenarioHost};
use crate::{tower_25d_street::*, tower_25d_voxels::*};
use chromaturm_slice_sdk::*;
use lib_disassembly_contract::{ASSEMBLY_XP, WRIST_TORCH_HP};
use lib_identity_contract::CraftWorkshopFaceplateCmd;
use lib_render_desc::{
    FACEPLATE_MOD_ANTENNA_STUB, FACEPLATE_MOD_FARADAY_MESH, FACEPLATE_MOD_STATUS_LED_STRIP,
    OledGlyph,
};
use lib_stat_contract::anatomy::tags as anatomy_tags;
use lib_stat_contract::augment::*;
use lib_stat_contract::tags::{HEALTH, TEMPO};
use lib_stat_contract::{ApplyStatModifierCmd, SetRigAttachmentCmd, SetStatCmd};
use lib_transport_contract::SetMoveTarget;
use lib_transport_contract::{RegisterTransportShaftCmd, TransportShaftKind};
use lib_ui_contract::{SelectPawnCmd, ToggleExpandCmd};
use lib_worldgen_contract::{GenerateRegionCmd, RevealFogCmd};
pub fn tower(sim: &mut impl ScenarioHost, acid_rain: bool) -> Actors {
    dispatch_tower_25d_voxels(sim);
    dispatch_cyberpunk_street_voxels(sim);

    // Register the three visible background `-Z` Transport Layer shafts spanning Floors 0..=3.
    for (shaft_id, kind, x) in [
        (1, TransportShaftKind::MagRail, 6),
        (2, TransportShaftKind::PneumaticTube, 10),
        (3, TransportShaftKind::FreightLift, 16),
    ] {
        sim.dispatch_contract_command(&RegisterTransportShaftCmd {
            shaft_id,
            kind,
            x,
            z: -1,
            min_y: 1,
            max_y: 15,
            powered: true,
        });
    }

    // 0: Floor 1 Street-Level sparking synth-noodle vending machine (sheltered, triggered via DispenseItem).
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "slice_faulty_vending:synth_noodle_vender".into(),
        transform: Transform::from_xyz(13.5, 5.0, 2.2),
        mesh: None,
    }));
    // 1: Floor 1 annoyed runner standing right beside the faulty vending machine.
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "slice_movement:runner_pawn".into(),
        transform: Transform::from_xyz(10.6, 5.0, 3.2),
        mesh: None,
    }));
    // 2: Floor 3 exposed rooftop runner (becomes Annoyed during AcidDownpour — framed against dark skyline).
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "slice_movement:runner_pawn".into(),
        transform: Transform::from_xyz(8.2, 15.0, 3.0),
        mesh: None,
    }));
    // 3: Floor 2 Left Apartment neon bed.
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "slice_needs:neon_bed".into(),
        transform: Transform::from_xyz(4.0, 10.0, 2.2),
        mesh: None,
    }));
    // 4: Floor 3 Rooftop outdoor electronic unit (sparks during AcidDownpour via slice-acid-rain).
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "slice_faulty_vending:synth_noodle_vender".into(),
        transform: Transform::from_xyz(16.8, 15.0, 2.2),
        mesh: None,
    }));
    // 5: Floor 2 Right Apartment neon bed.
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "slice_needs:neon_bed".into(),
        transform: Transform::from_xyz(17.5, 10.0, 2.2),
        mesh: None,
    }));
    // 6: Floor 0 Basement sheltered server-vault runner (calm cyan visor).
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "slice_movement:runner_pawn".into(),
        transform: Transform::from_xyz(9.2, 1.0, 2.6),
        mesh: None,
    }));
    // 7: Floor 1 Street-Level sheltered ramen-bar patron (calm cyan visor).
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "slice_combat:marksman".into(),
        transform: Transform::from_xyz(5.8, 5.0, 3.5),
        mesh: None,
    }));
    // 8: Floor 2 Left Apartment sheltered tenant (calm cyan visor).
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "slice_combat:operator".into(),
        transform: Transform::from_xyz(7.2, 10.0, 3.1),
        mesh: None,
    }));
    // 9: Floor 2 Right Apartment sheltered tenant (calm cyan visor).
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "slice_movement:runner_pawn".into(),
        transform: Transform::from_xyz(14.6, 10.0, 3.1),
        mesh: None,
    }));
    // 10: Floor 3 Rooftop glowing acid-green rain collector.
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "slice_acid_rain:rain_collector".into(),
        transform: Transform::from_xyz(5.5, 15.0, 2.2),
        mesh: None,
    }));
    // 11..=13: Visible background `-Z` Transport Layer shafts permanently visible through the
    // transparent back-wall windows & shaft doors (Mag-Rail, Pneumatic Tube, Freight Lift).
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "slice_transport:mag_rail_spine".into(),
        transform: Transform::from_xyz(6.5, 1.0, -0.65),
        mesh: None,
    }));
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "slice_transport:pneumatic_tube".into(),
        transform: Transform::from_xyz(10.5, 1.0, -0.65),
        mesh: None,
    }));
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "slice_transport:freight_lift_cage".into(),
        transform: Transform::from_xyz(16.5, 1.0, -0.65),
        mesh: None,
    }));
    // 14: Ground-floor Exterior Exit Door leading onto the cluttered cyberpunk street.
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "slice_doors:exterior_door".into(),
        transform: Transform::from_xyz(21.5, 5.0, 2.5),
        mesh: None,
    }));

    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "slice_combat:sentry".into(),
        transform: Transform::from_xyz(24.5, 5., 2.5),
        mesh: None,
    }));
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "slice_intel:officer".into(),
        transform: Transform::from_xyz(3.1, 10., 3.8),
        mesh: None,
    }));
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "slice_intel:camera".into(),
        transform: Transform::from_xyz(10.2, 12.6, 3.0),
        mesh: None,
    }));
    for (x, y) in [(61., 14.), (63., 14.), (38., 5.), (40., 5.)] {
        sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
            element_id: "slice_combat:sentry".into(),
            transform: Transform::from_xyz(x, y, 2.),
            mesh: None,
        }));
    }
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "slice_intel:salvaged_mesh".into(),
        transform: Transform::from_xyz(8.5, 5., 2.),
        mesh: None,
    }));
    // Identical pair of Megacorp Factory-Vat grunts patrolling the outer street (#68/#67).
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "slice_pawn_identity:megacorp_vat_grunt".into(),
        transform: Transform::from_xyz(26.0, 5.0, 2.6),
        mesh: None,
    }));
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "slice_pawn_identity:megacorp_vat_grunt".into(),
        transform: Transform::from_xyz(27.5, 5.0, 2.6),
        mesh: None,
    }));
    if acid_rain {
        // Acid puddles on the exposed rooftop terrace.
        sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
            element_id: "slice_acid_rain:acid_puddle".into(),
            transform: Transform::from_xyz(8.5, 15.0, 3.4),
            mesh: None,
        }));
        sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
            element_id: "slice_acid_rain:acid_puddle".into(),
            transform: Transform::from_xyz(14.0, 15.0, 3.6),
            mesh: None,
        }));
    }

    // Tick 0: spawn all entities, place the 4-story tower voxels, and let
    // `slice-biomes-cyberpunk` register all 9 biomes & 5 modular prefabs with `slice-worldgen`.
    sim.advance();

    // Request a deterministic procedural Undercity sub-stratum cross-section directly beneath
    // Floor 0 (`y = -5..=-1`, `z = 0..=5`) and reveal its 2.5D fog-of-war pocket.
    sim.dispatch_contract_command(&GenerateRegionCmd::new(
        VoxelPos::new(0, -5, 0),
        VoxelPos::new(19, -1, 5),
    ));
    sim.dispatch_contract_command(&RevealFogCmd::new(VoxelPos::new(8, -3, 2), 6));

    let ids = sim.entity_ids();
    let vender = ids[0];
    let runner_vending = ids[1];
    let runner_rooftop = ids[2];
    let neon_bed = ids[3];
    let rooftop_kiosk = Some(ids[4]);
    let runner_basement = ids[6];
    let runner_ramen = ids[7];
    let runner_flat_left = ids[8];
    let runner_flat_right = ids[9];
    let exit_door = ids[14];
    configure_exit_door_and_initial_fog(sim, exit_door);

    // Walk runners gently along their respective floors via MovementSlice.
    sim.dispatch_contract_command(&SetMoveTarget {
        entity: runner_vending,
        target: Vec3::new(11.6, 5.0, 3.2),
    });
    sim.dispatch_contract_command(&SetMoveTarget {
        entity: runner_rooftop,
        target: Vec3::new(8.6, 15.0, 3.0),
    });
    sim.dispatch_contract_command(&SetMoveTarget {
        entity: runner_basement,
        target: Vec3::new(11.0, 1.0, 2.6),
    });
    sim.dispatch_contract_command(&SetMoveTarget {
        entity: runner_ramen,
        target: Vec3::new(6.8, 5.0, 3.5),
    });
    sim.dispatch_contract_command(&SetMoveTarget {
        entity: runner_flat_left,
        target: Vec3::new(8.0, 10.0, 3.1),
    });
    sim.dispatch_contract_command(&SetMoveTarget {
        entity: runner_flat_right,
        target: Vec3::new(14.0, 10.0, 3.1),
    });
    enqueue_tower_showcase_jobs(sim, vender);

    // Ticks 1..=4: complete tower build, enter AcidDownpour (tick 4+), and settle movement.
    for _ in 1..=4 {
        sim.advance();
    }

    // Tick 5: apply showcase stats, augments, anatomy, inventory, provenance, vending, and firmware.
    sim.dispatch_contract_command(&SetStatCmd::new(runner_ramen, NANOMESH_ACTIVE, 30.0));
    sim.dispatch_contract_command(&SetStatCmd::new(runner_ramen, HEALTH, 82.0));
    sim.dispatch_contract_command(&SetStatCmd::new(runner_ramen, anatomy_tags::LEFT_HAND, 0.0));
    sim.dispatch_contract_command(&SetStatCmd::new(
        runner_ramen,
        anatomy_tags::HOLO_FACEPLATE,
        14.0,
    ));
    sim.dispatch_contract_command(&SetRigAttachmentCmd::new(
        runner_ramen,
        nanomesh_forearm_blade_attachment(),
    ));
    sim.dispatch_contract_command(&SetStatCmd::new(runner_ramen, WRIST_TORCH_HP, 30.0));
    sim.dispatch_contract_command(&SetStatCmd::new(runner_ramen, ASSEMBLY_XP, 18.0));
    equip_tower_showcase_gear(sim, runner_ramen);
    seed_tower_showcase_provenance(sim, runner_ramen);
    seed_tower_showcase_vending(sim, vender, rooftop_kiosk);
    seed_tower_showcase_factions(
        sim,
        runner_ramen,
        ids[15],
        [ids[18], ids[19], ids[20], ids[21]],
    );
    for id in [ids[16], ids[17]] {
        sim.dispatch_contract_command(&lib_intel_contract::IntelCmd::Link(id, 2));
    }
    sim.dispatch_contract_command(&CraftWorkshopFaceplateCmd {
        crafter: runner_flat_left,
        target: runner_ramen,
        glyph: OledGlyph::ColonyCrest,
        mod_flags: FACEPLATE_MOD_ANTENNA_STUB
            | FACEPLATE_MOD_STATUS_LED_STRIP
            | FACEPLATE_MOD_FARADAY_MESH,
    });
    sim.dispatch_contract_command(
        &ApplyStatModifierCmd::new(
            runner_ramen,
            TEMPO,
            "synaptic_overclock",
            13.0,
            None,
            "slice-stat-baseline",
        )
        .with_max_delta(6.0),
    );
    sim.enqueue_command(CoreCommand::DispenseItem(DispenseItemCmd {
        dispenser: vender,
        recipient: runner_ramen,
        item_element_id: "slice_coffee:canned_coffee".into(),
    }));
    sim.dispatch_contract_command(&SelectPawnCmd {
        pawn: Some(runner_ramen),
    });
    sim.dispatch_contract_command(&ToggleExpandCmd::new(format!(
        "stat:{}",
        TEMPO.canonical_name()
    )));
    sim.dispatch_contract_command(&ToggleExpandCmd::new(format!(
        "anatomy:{}",
        anatomy_tags::LEFT_HAND.canonical_name()
    )));
    sim.advance();

    // Tick 6: nanomesh modifiers & Approach B UI panels settle.
    sim.advance();

    // Tick 7: trigger Floor 1 vending malfunction alongside AcidDownpour & live UiTree.
    sim.enqueue_command(CoreCommand::DispenseItem(DispenseItemCmd {
        dispenser: vender,
        recipient: runner_vending,
        item_element_id: "slice_faulty_vending:synth_noodles".into(),
    }));
    sim.advance();

    Actors {
        vender,
        runner_vending,
        runner_rooftop,
        neon_bed,
        rooftop_kiosk,
        exit_door: Some(exit_door),
        selected_pawn: Some(runner_ramen),
    }
}
