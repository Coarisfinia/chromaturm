use crate::*;
use lib_render_desc::*;
/// Worn `CourierPack` mounted on `TorsoBack` (`60% Polymer + 40% Synthweave`).
pub fn courier_pack_equipment_spec() -> EquipmentSpec {
    let comp = MaterialComposition::new(vec![(MAT_POLYMER, 60), (MAT_SYNTHWEAVE, 40)])
        .expect("60+40 == 100");
    EquipmentSpec {
        item_name: "Courier Pack".into(),
        mount_socket: SocketId::Torso,
        mount_zone: SocketZone::TorsoBack,
        anchor: SocketAnchorTier::OutermostLayerPoint,
        layer_order: 25,
        thickness: 0.14,
        weight_mult: 0.025,
        armor_mult: 0.15,
        coverage: vec![PartCoverage::new(SocketId::Torso, 35)],
        composition: comp,
        base_volume_l: 4.5,
        container: Some(ContainerSpec {
            name: "Courier Pack".into(),
            kind: ContainerKind::WornPack,
            max_weight_kg: 28.0,
            max_volume_l: 36.0,
            own_weight_kg: 1.4,
            own_volume_l: 4.5,
        }),
    }
}

/// Multi-material `BallisticVest` (`60% Steel + 40% Synthweave`) mounted on `TorsoFront`.
pub fn ballistic_vest_equipment_spec() -> EquipmentSpec {
    let comp = MaterialComposition::new(vec![(MAT_STEEL, 60), (MAT_SYNTHWEAVE, 40)])
        .expect("60+40 == 100");
    EquipmentSpec {
        item_name: "Ballistic Vest".into(),
        mount_socket: SocketId::Torso,
        mount_zone: SocketZone::TorsoFront,
        anchor: SocketAnchorTier::OutermostLayerPoint,
        layer_order: 20,
        thickness: 0.030,
        weight_mult: 0.06,
        armor_mult: 1.45,
        coverage: vec![PartCoverage::new(SocketId::Torso, 85)],
        composition: comp,
        base_volume_l: 7.0,
        container: None,
    }
}

/// Equal-thickness `PaddedJacket` (`100% Synthweave`) contrasting with `BallisticVest`.
pub fn padded_jacket_equipment_spec() -> EquipmentSpec {
    EquipmentSpec {
        item_name: "Padded Jacket".into(),
        mount_socket: SocketId::Torso,
        mount_zone: SocketZone::TorsoFront,
        anchor: SocketAnchorTier::OutermostLayerPoint,
        layer_order: 10,
        thickness: 0.030,
        weight_mult: 0.04,
        armor_mult: 0.35,
        coverage: vec![PartCoverage::new(SocketId::Torso, 85)],
        composition: MaterialComposition::pure(MAT_SYNTHWEAVE),
        base_volume_l: 7.0,
        container: None,
    }
}

/// `FingerlessGloves` with explicit `10%` coverage per finger and `75%` hand coverage.
pub fn fingerless_gloves_equipment_spec() -> EquipmentSpec {
    let comp = MaterialComposition::new(vec![(MAT_SYNTHWEAVE, 70), (MAT_CARBON_FIBER, 30)])
        .expect("70+30 == 100");
    EquipmentSpec {
        item_name: "Fingerless Gloves".into(),
        mount_socket: SocketId::RightHand,
        mount_zone: SocketZone::Default,
        anchor: SocketAnchorTier::OuterSkinPoint,
        layer_order: 15,
        thickness: 0.008,
        weight_mult: 0.30,
        armor_mult: 0.75,
        coverage: vec![
            PartCoverage::new(SocketId::RightHand, 75),
            PartCoverage::new(SocketId::RightThumb, 10),
            PartCoverage::new(SocketId::RightIndexFinger, 10),
            PartCoverage::new(SocketId::RightMiddleFinger, 10),
            PartCoverage::new(SocketId::RightRingFinger, 10),
            PartCoverage::new(SocketId::RightPinkyFinger, 10),
        ],
        composition: comp,
        base_volume_l: 0.5,
        container: None,
    }
}

/// `CyberEarring` with explicit `0%` armor coverage on `LeftEar` (never inferred).
pub fn cyber_earring_equipment_spec() -> EquipmentSpec {
    EquipmentSpec {
        item_name: "Cyber Earring".into(),
        mount_socket: SocketId::LeftEar,
        mount_zone: SocketZone::Default,
        anchor: SocketAnchorTier::OuterSkinPoint,
        layer_order: 5,
        thickness: 0.004,
        weight_mult: 1.0,
        armor_mult: 1.0,
        coverage: vec![PartCoverage::new(SocketId::LeftEar, 0)],
        composition: MaterialComposition::pure(MAT_GOLD_ALLOY),
        base_volume_l: 0.005,
        container: None,
    }
}
