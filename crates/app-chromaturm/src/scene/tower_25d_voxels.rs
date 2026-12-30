use chromaturm_core::{Simulation, VoxelPos};
use slice_transport::MAT_ACRYLIC_GLASS;
use slice_voxel_build::{
    DesignateBuild, MAT_CATWALK_GRATE, MAT_CHROME_STEEL, MAT_NEON_AMBER, MAT_NEON_CONCRETE,
    MAT_NEON_CYAN, MAT_NEON_MAGENTA,
};

/// Dispatches `DesignateBuild` contracts for the 22-wide, 4-story cyberpunk tower (`x = 0..=21`).
///
/// - Floor 0 (Basement Server Vault): `y = 0..=3`, **8 tiles deep** (`z = -2..=5`).
/// - Floor 1 (Street-Level Ramen & Vending Lounge): `y = 4..=8`, 6 tiles deep (`z = 0..=5`).
/// - Floor 2 (Mid-Tower Capsule Flats): `y = 9..=13`, 6 tiles deep (`z = 0..=5`) with rear windows.
/// - Floor 3 (Rooftop Terrace): `y = 14..=17`, 6 tiles deep (`z = 0..=5`), open to Acid Rain.
/// - Front facade wall built at `z = 6` (`y = 0..=14`), auto-culled by `front_cutaway_z = Some(5)`.
pub(super) fn dispatch_tower_25d_voxels(sim: &mut Simulation) {
    let mut designate = |pos: VoxelPos, material| {
        sim.dispatch_contract_command(&DesignateBuild { pos, material });
    };

    // -------------------------------------------------------------------------
    // Floor 0: Basement / Sub-Level Server Vault (y = 0..=3, 8 tiles deep z = -2..=5)
    // -------------------------------------------------------------------------
    for x in 0..=21 {
        for z in -2..=5 {
            let mat = if (z == 4 || z == -1) && (2..=19).contains(&x) {
                MAT_NEON_CYAN
            } else if z == 5 || x == 0 || x == 21 {
                MAT_CHROME_STEEL
            } else if (z == 1 || z == 2) && (3..=18).contains(&x) {
                MAT_CATWALK_GRATE
            } else {
                MAT_NEON_CONCRETE
            };
            designate(VoxelPos::new(x, 0, z), mat);
        }
    }
    // Deep basement back wall (z = -2) & side walls (x = 0, x = 21) for y = 1..=3.
    for y in 1..=3 {
        for x in 0..=21 {
            let mat = if x == 0 || x == 21 || x == 7 || x == 14 {
                MAT_CHROME_STEEL
            } else if y == 3 && (2..=5).contains(&x) || y == 3 && (16..=19).contains(&x) {
                MAT_NEON_CYAN
            } else {
                MAT_NEON_CONCRETE
            };
            designate(VoxelPos::new(x, y, -2), mat);
        }
        for z in -1..=5 {
            let mat = if z == 5 {
                MAT_CHROME_STEEL
            } else {
                MAT_NEON_CONCRETE
            };
            designate(VoxelPos::new(0, y, z), mat);
            designate(VoxelPos::new(21, y, z), mat);
        }
    }
    // Glowing cyan server racks recessed into the deep back half (z = -1..=0),
    // leaving clear vertical corridors at x = 6 (Mag-Rail), x = 10 (Pneumatic Tube), and x = 16 (Freight Lift).
    for rack_x in [3, 8, 13, 19] {
        for y in 1..=3 {
            designate(VoxelPos::new(rack_x, y, -1), MAT_CHROME_STEEL);
            let core_mat = if y == 2 {
                MAT_NEON_CYAN
            } else {
                MAT_CHROME_STEEL
            };
            designate(VoxelPos::new(rack_x, y, 0), core_mat);
        }
    }
    // Basement ceiling slab over the deeper rear vault extension (z = -2..=-1, y = 4),
    // leaving open vertical shaft portals at x = 6, x = 10, and x = 15..=17 for the `-Z` Transport Layer.
    for x in 0..=21 {
        for z in -2..=-1 {
            let is_shaft_cutout = z == -1 && (x == 6 || x == 10 || (15..=17).contains(&x));
            if !is_shaft_cutout {
                designate(VoxelPos::new(x, 4, z), MAT_NEON_CONCRETE);
            }
        }
    }

    // -------------------------------------------------------------------------
    // Floor 1: Street-Level Ramen & Vending Lounge (y = 4..=8, 6 tiles deep z = 0..=5)
    // -------------------------------------------------------------------------
    for x in 0..=21 {
        for z in 0..=5 {
            let mat = if z == 5 {
                MAT_CHROME_STEEL
            } else if z == 4 && (2..=9).contains(&x) {
                MAT_NEON_AMBER
            } else if z == 4 && (11..=19).contains(&x) {
                MAT_NEON_MAGENTA
            } else if (x == 10 || x == 11) && (1..=3).contains(&z) {
                MAT_CATWALK_GRATE
            } else {
                MAT_NEON_CONCRETE
            };
            designate(VoxelPos::new(x, 4, z), mat);
        }
    }
    // Exterior cantilevered street-side catwalk balcony on the left side (x = -2..=-1) at y = 4.
    // The right side (x = 22..=33) opens directly onto the cluttered cyberpunk street.
    for z in 1..=4 {
        designate(VoxelPos::new(-1, 4, z), MAT_CATWALK_GRATE);
        designate(VoxelPos::new(-2, 4, z), MAT_CHROME_STEEL);
    }
    // Floor 1 back wall (z = 0) & side walls (x = 0, x = 21) for y = 5..=8.
    // Generous framed transparent glass windows & transparent transport-shaft doors at
    // x = 6 (Mag-Rail), x = 10 (Pneumatic Tube), and x = 15..=17 (Freight Lift) keep the
    // `-Z` background Transport Layer permanently visible behind the rooms!
    for y in 5..=8 {
        for x in 0..=21 {
            let in_mag_door = x == 6 && (5..=7).contains(&y);
            let in_tube_door = x == 10 && (5..=7).contains(&y);
            let in_freight_door = (15..=17).contains(&x) && (5..=7).contains(&y);
            let in_left_window = (4..=9).contains(&x) && (6..=7).contains(&y);
            let in_right_window = (14..=18).contains(&x) && (6..=7).contains(&y);
            if in_mag_door || in_tube_door || in_freight_door || in_left_window || in_right_window {
                designate(VoxelPos::new(x, y, 0), MAT_ACRYLIC_GLASS);
                continue;
            }
            let mat = if x == 0 || x == 21 || x == 11 {
                MAT_CHROME_STEEL
            } else if y == 8 && (4..=9).contains(&x) {
                MAT_NEON_AMBER
            } else if y == 8 && (14..=18).contains(&x) {
                MAT_NEON_MAGENTA
            } else if y == 8 && (2..=19).contains(&x) && x % 4 == 0 {
                MAT_CHROME_STEEL
            } else {
                MAT_NEON_CONCRETE
            };
            designate(VoxelPos::new(x, y, 0), mat);
        }
        for z in 1..=5 {
            let mat = if z == 5 {
                MAT_CHROME_STEEL
            } else if y == 7 && (z == 2 || z == 3) {
                MAT_NEON_AMBER
            } else {
                MAT_NEON_CONCRETE
            };
            designate(VoxelPos::new(0, y, z), mat);
            // Leave an exterior doorway opening at x = 21, y = 5..=7, z = 2 for `slice-doors`.
            if z == 2 && (5..=7).contains(&y) {
                continue;
            }
            let right_mat = if z == 5 {
                MAT_CHROME_STEEL
            } else if y == 7 && z == 3 {
                MAT_NEON_MAGENTA
            } else {
                MAT_NEON_CONCRETE
            };
            designate(VoxelPos::new(21, y, z), right_mat);
        }
    }
    // Simple blocky ramen bar counter (left side of Floor 1) + warm amber bar accent.
    for x in 3..=8 {
        designate(VoxelPos::new(x, 5, 2), MAT_CHROME_STEEL);
        designate(VoxelPos::new(x, 5, 1), MAT_NEON_AMBER);
    }
    // Sleek steel menu canopy above ramen bar with single warm amber accent.
    for x in 3..=8 {
        let mat = if x == 3 || x == 8 {
            MAT_NEON_AMBER
        } else {
            MAT_CHROME_STEEL
        };
        designate(VoxelPos::new(x, 8, 2), mat);
    }
    // Right-side lounge crate/table near vending machine.
    designate(VoxelPos::new(17, 5, 2), MAT_CHROME_STEEL);
    designate(VoxelPos::new(18, 5, 2), MAT_NEON_CONCRETE);
    designate(VoxelPos::new(18, 6, 2), MAT_NEON_MAGENTA);

    // -------------------------------------------------------------------------
    // Floor 2: Mid-Tower Capsule Flats (y = 9..=13, 6 tiles deep z = 0..=5)
    // -------------------------------------------------------------------------
    for x in 0..=21 {
        for z in 0..=5 {
            let mat = if z == 5 {
                MAT_CHROME_STEEL
            } else if z == 4 && (2..=9).contains(&x) {
                MAT_NEON_MAGENTA
            } else if z == 4 && (12..=19).contains(&x) {
                MAT_NEON_CYAN
            } else {
                MAT_NEON_CONCRETE
            };
            designate(VoxelPos::new(x, 9, z), mat);
        }
    }
    // Exterior side balcony on Floor 2 right side (catches acid rain outside the flat).
    for z in 1..=4 {
        designate(VoxelPos::new(22, 9, z), MAT_CATWALK_GRATE);
        designate(VoxelPos::new(23, 9, z), MAT_CHROME_STEEL);
    }
    designate(VoxelPos::new(23, 10, 1), MAT_CHROME_STEEL);
    designate(VoxelPos::new(23, 10, 4), MAT_CHROME_STEEL);

    // Floor 2 back wall (z = 0) with wide framed transparent glass windows & transparent
    // transport-shaft doors (x = 6 Mag-Rail, x = 10 Pneumatic Tube, x = 15..=17 Freight Lift)
    // revealing both the `-Z` background Transport Layer and the rainy megacity skyline!
    for y in 10..=13 {
        for x in 0..=21 {
            let in_mag_door = x == 6 && (10..=12).contains(&y);
            let in_tube_door = x == 10 && (10..=12).contains(&y);
            let in_freight_door = (15..=17).contains(&x) && (10..=12).contains(&y);
            let in_left_window = (3..=9).contains(&x) && (11..=12).contains(&y);
            let in_right_window = (13..=19).contains(&x) && (11..=12).contains(&y);
            if in_mag_door || in_tube_door || in_freight_door || in_left_window || in_right_window {
                designate(VoxelPos::new(x, y, 0), MAT_ACRYLIC_GLASS);
                continue;
            }
            let mat = if x == 0 || x == 21 || x == 11 {
                MAT_CHROME_STEEL
            } else if y == 10 && (3..=9).contains(&x) {
                MAT_NEON_MAGENTA
            } else if y == 10 && (13..=19).contains(&x) {
                MAT_NEON_CYAN
            } else if y == 13 && ((3..=10).contains(&x) || (13..=19).contains(&x)) {
                MAT_CHROME_STEEL
            } else {
                MAT_NEON_CONCRETE
            };
            designate(VoxelPos::new(x, y, 0), mat);
        }
        // Side walls (x = 0, x = 21) and central apartment divider wall (x = 11).
        for z in 1..=5 {
            let cap = if z == 5 {
                MAT_CHROME_STEEL
            } else {
                MAT_NEON_CONCRETE
            };
            designate(VoxelPos::new(0, y, z), cap);
            designate(VoxelPos::new(11, y, z), cap);
            designate(VoxelPos::new(21, y, z), cap);
        }
    }
    // Simple blocky apartment desk/shelf units in Left & Right flats.
    designate(VoxelPos::new(9, 10, 1), MAT_CHROME_STEEL);
    designate(VoxelPos::new(9, 11, 1), MAT_NEON_CYAN);
    designate(VoxelPos::new(13, 10, 1), MAT_CHROME_STEEL);
    designate(VoxelPos::new(13, 11, 1), MAT_NEON_AMBER);

    // -------------------------------------------------------------------------
    // Floor 3: Rooftop Terrace (y = 14..=17, 6 tiles deep z = 0..=5, EXPOSED)
    // -------------------------------------------------------------------------
    for x in 0..=21 {
        for z in 0..=5 {
            let mat = if z == 5 || x == 0 || x == 21 {
                MAT_CHROME_STEEL
            } else if z == 4 && (2..=19).contains(&x) {
                MAT_NEON_CYAN
            } else if (8..=13).contains(&x) && (1..=3).contains(&z) {
                MAT_CATWALK_GRATE
            } else {
                MAT_NEON_CONCRETE
            };
            designate(VoxelPos::new(x, 14, z), mat);
        }
    }
    // Low rooftop parapet along back and sides (y = 15) + corner amber beacons,
    // leaving open rooftop shaft landing portals at x = 6, x = 10, and x = 15..=17.
    for x in 0..=21 {
        if x == 6 || x == 10 || (15..=17).contains(&x) {
            continue;
        }
        let mat = if x == 0 || x == 21 {
            MAT_CHROME_STEEL
        } else {
            MAT_NEON_CONCRETE
        };
        designate(VoxelPos::new(x, 15, 0), mat);
    }
    for z in 1..=5 {
        designate(VoxelPos::new(0, 15, z), MAT_CHROME_STEEL);
        designate(VoxelPos::new(21, 15, z), MAT_CHROME_STEEL);
    }
    designate(VoxelPos::new(0, 16, 0), MAT_NEON_AMBER);
    designate(VoxelPos::new(21, 16, 0), MAT_NEON_AMBER);

    // Glowing cyberpunk rooftop billboard frame at z = 0 (x = 11..=15, y = 16..=17),
    // leaving open dark rainy skyline behind the exposed rooftop runner at x = 8.6.
    designate(VoxelPos::new(11, 16, 0), MAT_CHROME_STEEL);
    designate(VoxelPos::new(15, 16, 0), MAT_CHROME_STEEL);
    for x in 12..=14 {
        designate(VoxelPos::new(x, 16, 0), MAT_NEON_MAGENTA);
        designate(VoxelPos::new(x, 17, 0), MAT_NEON_CYAN);
    }
    designate(VoxelPos::new(11, 17, 0), MAT_CHROME_STEEL);
    designate(VoxelPos::new(15, 17, 0), MAT_CHROME_STEEL);

    // -------------------------------------------------------------------------
    // Real Front Facade Wall (z = 6, y = 0..=14) — auto-culled by front_cutaway_z = Some(5)!
    // -------------------------------------------------------------------------
    for y in 0..=14 {
        for x in 0..=21 {
            let mat = if y == 0 || y == 4 || y == 9 || y == 14 || x == 0 || x == 21 {
                MAT_CHROME_STEEL
            } else {
                MAT_NEON_CONCRETE
            };
            designate(VoxelPos::new(x, y, 6), mat);
        }
    }
}

/// Equips the focused showcase runner in the 2.5D tower diorama with multi-material gear.
pub fn equip_tower_showcase_gear(
    sim: &mut chromaturm_core::Simulation,
    runner: chromaturm_core::EntityId,
) {
    use lib_inventory_contract::{
        EntityLocation, EquipItemCmd, MAT_STEEL, MaterialComposition, RegisterItemCmd,
        StoreInContainerCmd,
    };
    use lib_render_desc::{SocketId, SocketZone};
    use slice_inventory::{
        ballistic_vest_equipment_spec, courier_pack_equipment_spec,
        fingerless_gloves_equipment_spec,
    };

    let (vest_id, pack_id, gloves_id, kit_id) = (
        chromaturm_core::EntityId::from_u64(0x7000_0001),
        chromaturm_core::EntityId::from_u64(0x7000_0002),
        chromaturm_core::EntityId::from_u64(0x7000_0003),
        chromaturm_core::EntityId::from_u64(0x7000_0004),
    );
    let vest = ballistic_vest_equipment_spec();
    let pack = courier_pack_equipment_spec();
    let gloves = fingerless_gloves_equipment_spec();

    sim.dispatch_contract_command(&RegisterItemCmd {
        entity: vest_id,
        name: "Ballistic Vest".into(),
        weight_kg: 4.5,
        volume_l: vest.base_volume_l,
        composition: vest.composition.clone(),
        equipment: Some(vest),
        initial_location: EntityLocation::CarriedBy(runner),
    });
    sim.dispatch_contract_command(&RegisterItemCmd {
        entity: pack_id,
        name: "Courier Pack".into(),
        weight_kg: 1.4,
        volume_l: pack.base_volume_l,
        composition: pack.composition.clone(),
        equipment: Some(pack),
        initial_location: EntityLocation::CarriedBy(runner),
    });
    sim.dispatch_contract_command(&RegisterItemCmd {
        entity: gloves_id,
        name: "Fingerless Gloves".into(),
        weight_kg: 0.4,
        volume_l: gloves.base_volume_l,
        composition: gloves.composition.clone(),
        equipment: Some(gloves),
        initial_location: EntityLocation::CarriedBy(runner),
    });
    sim.dispatch_contract_command(&RegisterItemCmd {
        entity: kit_id,
        name: "Steel Field Kit".into(),
        weight_kg: 3.2,
        volume_l: 4.0,
        composition: MaterialComposition::pure(MAT_STEEL),
        equipment: None,
        initial_location: EntityLocation::CarriedBy(runner),
    });
    sim.dispatch_contract_command(&EquipItemCmd {
        wearer: runner,
        item: vest_id,
        socket: SocketId::Torso,
        zone: SocketZone::TorsoFront,
    });
    sim.dispatch_contract_command(&EquipItemCmd {
        wearer: runner,
        item: pack_id,
        socket: SocketId::Torso,
        zone: SocketZone::TorsoBack,
    });
    sim.dispatch_contract_command(&EquipItemCmd {
        wearer: runner,
        item: gloves_id,
        socket: SocketId::RightHand,
        zone: SocketZone::Default,
    });
    sim.dispatch_contract_command(&StoreInContainerCmd {
        actor: runner,
        item: kit_id,
        container: pack_id,
    });
}

/// Enqueues showcase colony jobs for the right-docked `JOBS` HUD panel.
pub(super) fn enqueue_tower_showcase_jobs(sim: &mut Simulation, vender: chromaturm_core::EntityId) {
    use lib_jobs_contract::{EnqueueJobCmd, JobId, JobKind, JobPriority, JobSpec};
    sim.dispatch_contract_command(&EnqueueJobCmd {
        spec: JobSpec {
            job_id: JobId::new(101),
            kind: JobKind::Repair,
            title: "Repair Vender Relay".into(),
            target_entity: Some(vender),
            target_voxel: Some(VoxelPos::new(13, 5, 2)),
            required_work_ticks: 12,
            priority: JobPriority::URGENT,
            pre_task_hook_tag: Some("field_prep".into()),
        },
    });
    sim.dispatch_contract_command(&EnqueueJobCmd {
        spec: JobSpec {
            job_id: JobId::new(102),
            kind: JobKind::Haul,
            title: "Haul Coolant Cell".into(),
            target_entity: None,
            target_voxel: Some(VoxelPos::new(10, 1, 2)),
            required_work_ticks: 14,
            priority: JobPriority::HIGH,
            pre_task_hook_tag: None,
        },
    });
}

/// Seeds realistic showcase provenance lineage entries on the focused runner.
pub(super) fn seed_tower_showcase_provenance(
    sim: &mut Simulation,
    runner: chromaturm_core::EntityId,
) {
    use lib_provenance_contract::{
        AssignEntityNameCmd, EntityArchetype, ProvenanceEventKind, RecordProvenanceCmd,
        cyberpunk_day_tick,
    };
    use lib_stat_contract::BodyPartId;
    sim.dispatch_contract_command(&AssignEntityNameCmd::new(
        runner,
        "Kira \"Wire\"",
        EntityArchetype::Pawn,
    ));
    sim.dispatch_contract_command(
        &RecordProvenanceCmd::new(
            runner,
            ProvenanceEventKind::Salvaged,
            "Salvaged from derelict drone",
        )
        .with_tick(cyberpunk_day_tick(4, 'a', 1)),
    );
    sim.dispatch_contract_command(
        &RecordProvenanceCmd::new(runner, ProvenanceEventKind::Shot, "shot this arm")
            .with_actor_name("Fibblecorp Security Drone Herbert")
            .with_part(BodyPartId::LeftHand)
            .with_tick(cyberpunk_day_tick(3, 'z', 5)),
    );
}

/// Registers Floor 1 Ancient & Floor 3 Living Megacorp vending units with `slice-vending`.
pub(super) fn seed_tower_showcase_vending(
    sim: &mut Simulation,
    ancient_id: chromaturm_core::EntityId,
    living_id: Option<chromaturm_core::EntityId>,
) {
    use chromaturm_core::EntityId;
    use lib_firmware_contract::{EmitterSourceKind, FirmwareStrain, RegisterFirmwareEmitterCmd};
    use lib_inventory_contract::EntityLocation;
    use lib_vending_contract::{RegisterVendingMachineCmd, VendingMachineKind, VendingStockItem};
    let item = |id: u64, name: &str, price: u32| {
        VendingStockItem::new(EntityId::from_u64(id), name, price)
    };
    sim.dispatch_contract_command(&RegisterVendingMachineCmd {
        machine_id: ancient_id,
        kind: VendingMachineKind::Ancient,
        corp_name: "Old-World OmniVend".into(),
        allow_buying: None,
        location: EntityLocation::Placed(VoxelPos::new(13, 5, 2)),
        stock: vec![
            item(0x3501, "Pre-Collapse Ramen", 45),
            item(0x3502, "Vintage Synth-Cola", 30),
        ],
    });
    if let Some(id) = living_id {
        sim.dispatch_contract_command(&RegisterVendingMachineCmd {
            machine_id: id,
            kind: VendingMachineKind::LivingMegacorp,
            corp_name: "Kuroda-Sato Corp".into(),
            allow_buying: None,
            location: EntityLocation::Placed(VoxelPos::new(16, 15, 2)),
            stock: vec![item(0x3503, "Kuroda Energy Shot", 55)],
        });
    }
    sim.dispatch_contract_command(&RegisterFirmwareEmitterCmd {
        emitter_id: ancient_id,
        source_kind: EmitterSourceKind::MalfunctioningMachine,
        label: "OmniVend Rogue Beacon".into(),
        strain: FirmwareStrain::ViralAdware,
        radius_tiles: 3.5,
        signal_strength: 85,
        ttl_ticks: None,
    });
}
