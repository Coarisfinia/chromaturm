use std::collections::BTreeMap;

use chromaturm_slice_sdk::{
    EntityId, SchemaTyped, SliceContractCommand, SliceContractEvent, VoxelPos,
};
use lib_render_desc::{PartCoverage, SocketAnchorTier, SocketId, SocketZone};

use crate::{
    ApplyShrinkCmd, ContainerKind, ContainerSpec, ContainerUsage, DropEntityCmd, EntityLocation,
    EntityLocationChangedEvent, EquipItemCmd, EquipmentSpec, ItemSummary, MAT_STEEL,
    MAT_SYNTHWEAVE, MaterialComposition, MaterialId, MaterialSpec, PawnInventorySnapshot,
    PickUpEntityCmd, RegisterContainerCmd, RegisterItemCmd, RegisterMaterialCmd,
    StoreInContainerCmd, UnequipItemCmd,
};

fn test_materials() -> BTreeMap<MaterialId, MaterialSpec> {
    let mut map = BTreeMap::new();
    map.insert(
        MAT_STEEL,
        MaterialSpec {
            id: MAT_STEEL,
            name: "Steel".into(),
            density_kg_per_m3: 7850.0,
            armor_factor: 1.0,
            acid_resistance: 0.55,
            base_rgb: [0.55, 0.58, 0.62],
            metallic: 0.90,
            render_material: 14,
        },
    );
    map.insert(
        MAT_SYNTHWEAVE,
        MaterialSpec {
            id: MAT_SYNTHWEAVE,
            name: "Synthweave".into(),
            density_kg_per_m3: 1150.0,
            armor_factor: 0.45,
            acid_resistance: 0.85,
            base_rgb: [0.16, 0.22, 0.30],
            metallic: 0.15,
            render_material: 15,
        },
    );
    map
}

#[test]
fn material_composition_validates_sum_100_and_blends_properties_and_scrap() {
    assert!(MaterialComposition::new(vec![]).is_err());
    assert!(MaterialComposition::new(vec![(MAT_STEEL, 60), (MAT_SYNTHWEAVE, 30)]).is_err());
    assert!(MaterialComposition::new(vec![(MAT_STEEL, 100), (MAT_SYNTHWEAVE, 0)]).is_err());

    let comp = MaterialComposition::new(vec![(MAT_STEEL, 60), (MAT_SYNTHWEAVE, 40)]).unwrap();
    let mats = test_materials();

    let expected_density = 7850.0 * 0.60 + 1150.0 * 0.40;
    assert!((comp.blended_density_kg_per_m3(&mats) - expected_density).abs() < 1e-3);
    let expected_armor = 1.0 * 0.60 + 0.45 * 0.40;
    assert!((comp.blended_armor_factor(&mats) - expected_armor).abs() < 1e-5);
    assert_eq!(comp.format_label(&mats), "60% Steel + 40% Synthweave");

    let scrap = comp.scrap_breakdown(10.0);
    assert_eq!(scrap.len(), 2);
    assert!((scrap[0].1 - 6.0).abs() < 1e-5);
    assert!((scrap[1].1 - 4.0).abs() < 1e-5);
}

#[test]
fn equal_thickness_items_derive_different_weight_and_armor_and_respect_explicit_coverage() {
    let mats = test_materials();
    let vest_comp = MaterialComposition::new(vec![(MAT_STEEL, 60), (MAT_SYNTHWEAVE, 40)]).unwrap();

    let vest = EquipmentSpec {
        item_name: "Ballistic Vest".into(),
        mount_socket: SocketId::Torso,
        mount_zone: SocketZone::TorsoFront,
        anchor: SocketAnchorTier::OutermostLayerPoint,
        layer_order: 20,
        thickness: 0.030,
        weight_mult: 0.25,
        armor_mult: 1.50,
        coverage: vec![PartCoverage::new(SocketId::Torso, 100)],
        composition: vest_comp.clone(),
        base_volume_l: 8.0,
        container: None,
    };

    let jacket = EquipmentSpec {
        item_name: "Padded Jacket".into(),
        mount_socket: SocketId::Torso,
        mount_zone: SocketZone::TorsoFront,
        anchor: SocketAnchorTier::OutermostLayerPoint,
        layer_order: 10,
        thickness: 0.030, // identical thickness!
        weight_mult: 0.12,
        armor_mult: 0.35,
        coverage: vec![PartCoverage::new(SocketId::Torso, 100)],
        composition: MaterialComposition::pure(MAT_SYNTHWEAVE),
        base_volume_l: 8.0,
        container: None,
    };

    let vest_weight = vest.derived_weight_kg(&mats, 1.0);
    let jacket_weight = jacket.derived_weight_kg(&mats, 1.0);
    assert!(vest_weight > jacket_weight * 4.0);
    assert!(
        vest.derived_armor_rating(SocketId::Torso, &mats)
            > jacket.derived_armor_rating(SocketId::Torso, &mats) * 5.0
    );
    // Uncovered socket yields 0 armor (never inferred!).
    assert_eq!(vest.derived_armor_rating(SocketId::Head, &mats), 0.0);

    // Shrinking compresses effective weight & volume cleanly while preserving scrap yield.
    let shrunk_weight = vest.derived_weight_kg(&mats, 0.25);
    assert!((shrunk_weight - vest_weight * 0.25).abs() < 1e-4);
    assert!((vest.derived_volume_l(0.25) - 2.0).abs() < 1e-4);

    // Explicit 0% earring coverage -> 0 armor, tiny non-zero physical mass.
    let earring = EquipmentSpec {
        item_name: "Cyber Earring".into(),
        mount_socket: SocketId::LeftEar,
        mount_zone: SocketZone::Default,
        anchor: SocketAnchorTier::OuterSkinPoint,
        layer_order: 5,
        thickness: 0.004,
        weight_mult: 1.0,
        armor_mult: 1.0,
        coverage: vec![PartCoverage::new(SocketId::LeftEar, 0)],
        composition: MaterialComposition::pure(MAT_STEEL),
        base_volume_l: 0.01,
        container: None,
    };
    assert_eq!(earring.derived_armor_rating(SocketId::LeftEar, &mats), 0.0);
    assert!(earring.derived_weight_kg(&mats, 1.0) > 0.0);

    // Explicit 10% fingerless glove coverage per finger.
    let glove = EquipmentSpec {
        item_name: "Fingerless Gloves".into(),
        mount_socket: SocketId::LeftHand,
        mount_zone: SocketZone::Default,
        anchor: SocketAnchorTier::OuterSkinPoint,
        layer_order: 15,
        thickness: 0.008,
        weight_mult: 0.5,
        armor_mult: 0.8,
        coverage: vec![
            PartCoverage::new(SocketId::LeftHand, 80),
            PartCoverage::new(SocketId::LeftIndexFinger, 10),
        ],
        composition: MaterialComposition::pure(MAT_SYNTHWEAVE),
        base_volume_l: 0.6,
        container: None,
    };
    let hand_armor = glove.derived_armor_rating(SocketId::LeftHand, &mats);
    let finger_armor = glove.derived_armor_rating(SocketId::LeftIndexFinger, &mats);
    assert!((finger_armor - hand_armor * 0.125).abs() < 1e-4);
}

#[test]
fn contract_commands_events_and_snapshot_round_trip() {
    let mats = test_materials();
    let e1 = EntityId::from_u64(101);
    let e2 = EntityId::from_u64(202);
    let e3 = EntityId::from_u64(303);

    let reg_mat = RegisterMaterialCmd {
        spec: mats[&MAT_STEEL].clone(),
    };
    assert_eq!(
        RegisterMaterialCmd::decode_contract(&reg_mat.encode_contract()).unwrap(),
        reg_mat
    );

    let comp = MaterialComposition::new(vec![(MAT_STEEL, 60), (MAT_SYNTHWEAVE, 40)]).unwrap();
    let container_spec = ContainerSpec {
        name: "Courier Pack".into(),
        kind: ContainerKind::WornPack,
        max_weight_kg: 25.0,
        max_volume_l: 35.0,
        own_weight_kg: 1.4,
        own_volume_l: 4.0,
    };
    let reg_item = RegisterItemCmd {
        entity: e2,
        name: "Courier Pack".into(),
        weight_kg: 1.4,
        volume_l: 4.0,
        composition: comp.clone(),
        equipment: Some(EquipmentSpec {
            item_name: "Courier Pack".into(),
            mount_socket: SocketId::Torso,
            mount_zone: SocketZone::TorsoBack,
            anchor: SocketAnchorTier::OutermostLayerPoint,
            layer_order: 25,
            thickness: 0.12,
            weight_mult: 0.08,
            armor_mult: 0.25,
            coverage: vec![PartCoverage::new(SocketId::Torso, 45)],
            composition: comp.clone(),
            base_volume_l: 4.0,
            container: Some(container_spec.clone()),
        }),
        initial_location: EntityLocation::Placed(VoxelPos::new(1, 2, 3)),
    };
    assert_eq!(
        RegisterItemCmd::decode_contract(&reg_item.encode_contract()).unwrap(),
        reg_item
    );

    let reg_cont = RegisterContainerCmd {
        entity: e2,
        owner: Some(e1),
        spec: container_spec,
        location: EntityLocation::EquippedOn {
            wearer: e1,
            socket: SocketId::Torso,
            zone: SocketZone::TorsoBack,
        },
    };
    assert_eq!(
        RegisterContainerCmd::decode_contract(&reg_cont.encode_contract()).unwrap(),
        reg_cont
    );

    let pickup = PickUpEntityCmd {
        carrier: e1,
        item: e2,
    };
    assert_eq!(
        PickUpEntityCmd::decode_contract(&pickup.encode_contract()).unwrap(),
        pickup
    );

    let store = StoreInContainerCmd {
        actor: e1,
        item: e3,
        container: e2,
    };
    assert_eq!(
        StoreInContainerCmd::decode_contract(&store.encode_contract()).unwrap(),
        store
    );

    let drop = DropEntityCmd {
        actor: e1,
        item: e2,
        pos: VoxelPos::new(4, 5, 6),
    };
    assert_eq!(
        DropEntityCmd::decode_contract(&drop.encode_contract()).unwrap(),
        drop
    );

    let equip = EquipItemCmd {
        wearer: e1,
        item: e2,
        socket: SocketId::Torso,
        zone: SocketZone::TorsoBack,
    };
    assert_eq!(
        EquipItemCmd::decode_contract(&equip.encode_contract()).unwrap(),
        equip
    );

    let unequip = UnequipItemCmd {
        wearer: e1,
        item: e2,
    };
    assert_eq!(
        UnequipItemCmd::decode_contract(&unequip.encode_contract()).unwrap(),
        unequip
    );

    let shrink = ApplyShrinkCmd {
        item: e3,
        shrink_scale: 0.25,
    };
    assert_eq!(
        ApplyShrinkCmd::decode_contract(&shrink.encode_contract()).unwrap(),
        shrink
    );

    let ev = EntityLocationChangedEvent {
        entity: e3,
        previous: Some(EntityLocation::CarriedBy(e1)),
        current: EntityLocation::ContainedIn(e2),
    };
    assert_eq!(
        EntityLocationChangedEvent::decode_contract(&ev.encode_contract()).unwrap(),
        ev
    );

    let snap = PawnInventorySnapshot {
        pawn: e1,
        total_weight_kg: 12.5,
        max_weight_kg: 33.0,
        total_volume_l: 14.0,
        max_volume_l: 45.0,
        carried_in_hands: vec![],
        equipped: vec![ItemSummary {
            entity: e2,
            name: "Courier Pack".into(),
            location: EntityLocation::EquippedOn {
                wearer: e1,
                socket: SocketId::Torso,
                zone: SocketZone::TorsoBack,
            },
            effective_weight_kg: 1.4,
            effective_volume_l: 4.0,
            shrink_scale: 1.0,
            armor_summary: 5.0,
            composition: comp,
            is_container: true,
        }],
        containers: vec![ContainerUsage {
            container_entity: e2,
            name: "Courier Pack".into(),
            kind: ContainerKind::WornPack,
            used_weight_kg: 3.0,
            max_weight_kg: 25.0,
            used_volume_l: 6.0,
            max_volume_l: 35.0,
            item_count: 1,
        }],
        contained_items: vec![],
    };
    assert_eq!(PawnInventorySnapshot::decode(&snap.encode()).unwrap(), snap);
}
