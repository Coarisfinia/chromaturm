use chromaturm_core::{
    CoreCommand, Simulation, SimulationConfig, Slice, SpawnEntityCmd, Transform, TypedStore,
    VoxelPos,
};
use lib_inventory_contract::{
    ApplyShrinkCmd, ContainerKind, DropEntityCmd, EntityLocation, EquipItemCmd, MAT_STEEL,
    MaterialComposition, PickUpEntityCmd, RegisterContainerCmd, RegisterItemCmd,
    StoreInContainerCmd, UnequipItemCmd, entity_inventory_snapshot_key,
};
use lib_render_desc::{SocketId, SocketZone};

use crate::{
    InventorySlice, ballistic_vest_equipment_spec, builtin_materials, courier_pack_equipment_spec,
    cyber_earring_equipment_spec, default_pockets_entity_id, fingerless_gloves_equipment_spec,
    padded_jacket_equipment_spec, subdermal_stash_cavity_spec,
};

fn spawn_test_sim() -> (
    Simulation,
    chromaturm_core::EntityId,
    chromaturm_core::EntityId,
) {
    let mut sim = Simulation::new(SimulationConfig::default());
    sim.mount_slice(Box::new(InventorySlice::new()))
        .expect("mount slice-inventory");
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "core:actor_pawn".into(),
        transform: Transform::from_xyz(1.0, 1.0, 1.0),
        mesh: None,
    }));
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "core:actor_pawn".into(),
        transform: Transform::from_xyz(3.0, 1.0, 1.0),
        mesh: None,
    }));
    sim.sim_tick();
    let ids = sim.entity_ids();
    (sim, ids[0], ids[1])
}

#[test]
fn zero_clone_nested_container_transfer_and_capacity_enforcement() {
    let (mut sim, pawn_a, pawn_b) = spawn_test_sim();

    // Spawn a Courier Pack and a heavy Steel Ingot as real world entities.
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "core:item_generic".into(),
        transform: Transform::from_xyz(2.0, 1.0, 1.0),
        mesh: None,
    }));
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "core:item_generic".into(),
        transform: Transform::from_xyz(2.0, 1.0, 1.0),
        mesh: None,
    }));
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "core:item_generic".into(),
        transform: Transform::from_xyz(2.0, 1.0, 1.0),
        mesh: None,
    }));
    sim.sim_tick();
    let ids = sim.entity_ids();
    let pack = ids[2];
    let ingot = ids[3];
    let oversized = ids[4];

    let pack_spec = courier_pack_equipment_spec();
    sim.dispatch_contract_command(&RegisterItemCmd {
        entity: pack,
        name: "Courier Pack".into(),
        weight_kg: 1.4,
        volume_l: 4.5,
        composition: pack_spec.composition.clone(),
        equipment: Some(pack_spec),
        initial_location: EntityLocation::Placed(VoxelPos::new(2, 1, 1)),
    });
    sim.dispatch_contract_command(&RegisterItemCmd {
        entity: ingot,
        name: "Steel Ingot".into(),
        weight_kg: 6.0,
        volume_l: 3.0,
        composition: MaterialComposition::pure(MAT_STEEL),
        equipment: None,
        initial_location: EntityLocation::Placed(VoxelPos::new(2, 1, 1)),
    });
    sim.dispatch_contract_command(&RegisterItemCmd {
        entity: oversized,
        name: "Reactor Core".into(),
        weight_kg: 80.0,
        volume_l: 90.0,
        composition: MaterialComposition::pure(MAT_STEEL),
        equipment: None,
        initial_location: EntityLocation::Placed(VoxelPos::new(2, 1, 1)),
    });
    sim.sim_tick();

    // Pawn A equips the pack on TorsoBack, stores ingot inside pack, and fails to store oversized core.
    sim.dispatch_contract_command(&EquipItemCmd {
        wearer: pawn_a,
        item: pack,
        socket: SocketId::Torso,
        zone: SocketZone::TorsoBack,
    });
    sim.dispatch_contract_command(&StoreInContainerCmd {
        actor: pawn_a,
        item: ingot,
        container: pack,
    });
    sim.dispatch_contract_command(&StoreInContainerCmd {
        actor: pawn_a,
        item: oversized,
        container: pack,
    });
    // Also reject self-cycle storing pack inside itself!
    sim.dispatch_contract_command(&StoreInContainerCmd {
        actor: pawn_a,
        item: pack,
        container: pack,
    });
    sim.sim_tick();

    let snap_a = sim
        .store()
        .get(entity_inventory_snapshot_key(pawn_a))
        .unwrap()
        .expect("pawn_a inventory snapshot");
    assert_eq!(snap_a.equipped.len(), 1);
    assert_eq!(snap_a.equipped[0].entity, pack);
    assert_eq!(snap_a.contained_items.len(), 1);
    assert_eq!(snap_a.contained_items[0].entity, ingot);
    assert_eq!(
        snap_a.contained_items[0].location,
        EntityLocation::ContainedIn(pack)
    );

    // Pawn A drops the loaded pack; Pawn B picks up the exact same pack EntityId.
    // The inner ingot stays ContainedIn(pack) with its exact EntityId intact!
    sim.dispatch_contract_command(&DropEntityCmd {
        actor: pawn_a,
        item: pack,
        pos: VoxelPos::new(2, 1, 1),
    });
    sim.dispatch_contract_command(&PickUpEntityCmd {
        carrier: pawn_b,
        item: pack,
    });
    sim.sim_tick();

    let snap_a_after = sim
        .store()
        .get(entity_inventory_snapshot_key(pawn_a))
        .unwrap()
        .unwrap();
    assert!(snap_a_after.equipped.is_empty());
    assert!(snap_a_after.contained_items.is_empty());

    let snap_b = sim
        .store()
        .get(entity_inventory_snapshot_key(pawn_b))
        .unwrap()
        .unwrap();
    assert_eq!(snap_b.carried_in_hands.len(), 1);
    assert_eq!(snap_b.carried_in_hands[0].entity, pack);
    assert_eq!(snap_b.contained_items.len(), 1);
    assert_eq!(snap_b.contained_items[0].entity, ingot);
    assert_eq!(
        snap_b.contained_items[0].location,
        EntityLocation::ContainedIn(pack)
    );

    // Shrinking the oversized reactor core (0.10x) lets it fit inside the pack while keeping its EntityId!
    sim.dispatch_contract_command(&ApplyShrinkCmd {
        item: oversized,
        shrink_scale: 0.10,
    });
    sim.dispatch_contract_command(&StoreInContainerCmd {
        actor: pawn_b,
        item: oversized,
        container: pack,
    });
    sim.sim_tick();

    let snap_b_shrunk = sim
        .store()
        .get(entity_inventory_snapshot_key(pawn_b))
        .unwrap()
        .unwrap();
    assert_eq!(snap_b_shrunk.contained_items.len(), 2);
    let shrunk_core = snap_b_shrunk
        .contained_items
        .iter()
        .find(|i| i.entity == oversized)
        .expect("shrunk reactor core stored with exact EntityId");
    assert!((shrunk_core.effective_weight_kg - 8.0).abs() < 1e-3);
    assert!((shrunk_core.effective_volume_l - 9.0).abs() < 1e-3);
}

#[test]
fn equipment_presets_derivation_chrome_storage_and_save_load_roundtrip() {
    let mats = builtin_materials();
    let vest = ballistic_vest_equipment_spec();
    let jacket = padded_jacket_equipment_spec();
    assert!((vest.thickness - jacket.thickness).abs() < 1e-6);
    assert!(vest.derived_weight_kg(&mats, 1.0) > jacket.derived_weight_kg(&mats, 1.0));
    assert!(
        vest.derived_armor_rating(SocketId::Torso, &mats)
            > jacket.derived_armor_rating(SocketId::Torso, &mats) * 4.0
    );

    let earring = cyber_earring_equipment_spec();
    assert_eq!(earring.coverage_for(SocketId::LeftEar), 0);
    assert_eq!(earring.derived_armor_rating(SocketId::LeftEar, &mats), 0.0);

    let gloves = fingerless_gloves_equipment_spec();
    assert_eq!(gloves.coverage_for(SocketId::RightIndexFinger), 10);
    assert!(gloves.derived_armor_rating(SocketId::RightIndexFinger, &mats) > 0.0);

    // Verify chrome storage upgrade + unequip + binary save/load round-trip.
    let (mut sim, pawn_a, _) = spawn_test_sim();
    let stash_id = chromaturm_core::EntityId::from_u64(0xC400_0001);
    sim.dispatch_contract_command(&RegisterContainerCmd {
        entity: stash_id,
        owner: Some(pawn_a),
        spec: subdermal_stash_cavity_spec(),
        location: EntityLocation::CarriedBy(pawn_a),
    });
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "core:item_generic".into(),
        transform: Transform::from_xyz(1.0, 1.0, 1.0),
        mesh: None,
    }));
    sim.sim_tick();
    let vest_entity = sim.entity_ids()[2];
    sim.dispatch_contract_command(&RegisterItemCmd {
        entity: vest_entity,
        name: "Ballistic Vest".into(),
        weight_kg: 5.0,
        volume_l: 7.0,
        composition: vest.composition.clone(),
        equipment: Some(vest),
        initial_location: EntityLocation::Placed(VoxelPos::new(1, 1, 1)),
    });
    sim.dispatch_contract_command(&EquipItemCmd {
        wearer: pawn_a,
        item: vest_entity,
        socket: SocketId::Torso,
        zone: SocketZone::TorsoFront,
    });
    sim.sim_tick();

    let snap = sim
        .store()
        .get(entity_inventory_snapshot_key(pawn_a))
        .unwrap()
        .unwrap();
    assert!(
        snap.containers
            .iter()
            .any(|c| c.container_entity == default_pockets_entity_id(pawn_a)
                && c.kind == ContainerKind::DefaultPockets)
    );
    assert!(
        snap.containers
            .iter()
            .any(|c| c.container_entity == stash_id && c.kind == ContainerKind::ChromeImplant)
    );
    assert_eq!(snap.equipped.len(), 1);

    // Unequip moves back to hands.
    sim.dispatch_contract_command(&UnequipItemCmd {
        wearer: pawn_a,
        item: vest_entity,
    });
    sim.sim_tick();
    let snap2 = sim
        .store()
        .get(entity_inventory_snapshot_key(pawn_a))
        .unwrap()
        .unwrap();
    assert!(snap2.equipped.is_empty());
    assert_eq!(snap2.carried_in_hands.len(), 1);
    assert_eq!(snap2.carried_in_hands[0].entity, vest_entity);

    // Save/load slice state losslessly.
    let mut slice_a = InventorySlice::new();
    slice_a.ensure_pawn_starter_pockets(pawn_a);
    let saved = slice_a.save().expect("save slice-inventory");
    let mut slice_b = InventorySlice::new();
    slice_b.load(saved).expect("load slice-inventory");
    assert_eq!(
        slice_b.build_pawn_snapshot(pawn_a),
        slice_a.build_pawn_snapshot(pawn_a)
    );
}

#[test]
fn nested_container_owner_clearing_and_ancestor_weight_limits() {
    let (mut sim, pawn_a, _) = spawn_test_sim();
    let world_crate = chromaturm_core::EntityId::from_u64(0xB000_0001);
    let inner_pack = chromaturm_core::EntityId::from_u64(0xB000_0002);
    let heavy_bar = chromaturm_core::EntityId::from_u64(0xB000_0003);

    sim.dispatch_contract_command(&RegisterContainerCmd {
        entity: world_crate,
        owner: None,
        spec: lib_inventory_contract::ContainerSpec {
            name: "Tight Crate".into(),
            kind: ContainerKind::WorldContainer,
            max_weight_kg: 10.0,
            max_volume_l: 50.0,
            own_weight_kg: 2.0,
            own_volume_l: 55.0,
        },
        location: EntityLocation::Placed(VoxelPos::new(1, 1, 1)),
    });
    let pack_spec = courier_pack_equipment_spec();
    sim.dispatch_contract_command(&RegisterItemCmd {
        entity: inner_pack,
        name: "Courier Pack".into(),
        weight_kg: 1.4,
        volume_l: 4.5,
        composition: pack_spec.composition.clone(),
        equipment: Some(pack_spec),
        initial_location: EntityLocation::CarriedBy(pawn_a),
    });
    sim.dispatch_contract_command(&RegisterItemCmd {
        entity: heavy_bar,
        name: "Heavy Steel Bar".into(),
        weight_kg: 12.0,
        volume_l: 2.0,
        composition: MaterialComposition::pure(MAT_STEEL),
        equipment: None,
        initial_location: EntityLocation::CarriedBy(pawn_a),
    });
    sim.dispatch_contract_command(&StoreInContainerCmd {
        actor: pawn_a,
        item: inner_pack,
        container: world_crate,
    });
    // Storing heavy_bar (12 kg) into inner_pack (28 kg cap) must be rejected because outer
    // world_crate only has 10 kg max weight!
    sim.dispatch_contract_command(&StoreInContainerCmd {
        actor: pawn_a,
        item: heavy_bar,
        container: inner_pack,
    });
    sim.sim_tick();

    let snap_a = sim
        .store()
        .get(entity_inventory_snapshot_key(pawn_a))
        .unwrap()
        .unwrap();
    // Storing inner_pack in world_crate cleared its pawn ownership (only starter pockets remain).
    assert_eq!(snap_a.containers.len(), 1);
    assert_eq!(snap_a.containers[0].kind, ContainerKind::DefaultPockets);
    // heavy_bar was rejected by outer crate weight cap and remains in pawn_a's hands.
    assert_eq!(snap_a.carried_in_hands.len(), 1);
    assert_eq!(snap_a.carried_in_hands[0].entity, heavy_bar);
}
