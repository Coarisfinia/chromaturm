//! Built-in material definitions, render palette slots, equipment presets, chrome storage
//! upgrades, and pure-Rust procedural rig `AttachmentDesc` projection for `slice-inventory`.

use std::collections::BTreeMap;

use chromaturm_slice_sdk::EntityId;
use lib_inventory_contract::{
    ContainerKind, ContainerSpec, EquipmentSpec, MAT_CARBON_FIBER, MAT_GOLD_ALLOY, MAT_POLYMER,
    MAT_STEEL, MAT_SYNTHWEAVE, MAT_TITANIUM, MaterialComposition, MaterialId, MaterialSpec,
};
use lib_render_desc::{
    AttachmentDesc, MaterialDef, MaterialId as RenderMaterialId, PartCoverage, PrimitiveDesc,
    PrimitiveShape, SocketAnchorTier, SocketId, SocketZone, SurfacePattern,
};

/// Render palette material IDs owned by `slice-inventory`.
pub const MAT_BALLISTIC_STEEL: RenderMaterialId = 14;
pub const MAT_SYNTHWEAVE_FABRIC: RenderMaterialId = 15;
pub const MAT_COURIER_PACK: RenderMaterialId = 16;
pub const MAT_TACTICAL_GLOVE: RenderMaterialId = 17;

/// Canonical element IDs registered by `slice-inventory`.
pub const ELEMENT_COURIER_PACK: &str = "slice_inventory:courier_pack";
pub const ELEMENT_BALLISTIC_VEST: &str = "slice_inventory:ballistic_vest";
pub const ELEMENT_FINGERLESS_GLOVES: &str = "slice_inventory:fingerless_gloves";
pub const ELEMENT_CYBER_EARRING: &str = "slice_inventory:cyber_earring";
pub const ELEMENT_SUBDERMAL_STASH_CAVITY: &str = "slice_inventory:subdermal_stash_cavity";
pub const ELEMENT_MAG_LOCK_DERMAL_PADS: &str = "slice_inventory:mag_lock_dermal_pads";

/// Returns data-driven [`MaterialDef`] descriptors owned by `slice-inventory`.
pub fn material_defs() -> Vec<(RenderMaterialId, MaterialDef)> {
    vec![
        (
            MAT_BALLISTIC_STEEL,
            MaterialDef {
                albedo: [0.22, 0.27, 0.34],
                emissive_rgb: [0.06, 0.65, 0.90],
                emissive_strength: 0.22,
                roughness: 0.28,
                specular: 0.84,
                shininess: 72.0,
                pattern: SurfacePattern::BrushedSteel,
                neon_white_mix: 0.0,
            },
        ),
        (
            MAT_SYNTHWEAVE_FABRIC,
            MaterialDef {
                albedo: [0.14, 0.18, 0.24],
                emissive_rgb: [0.0, 0.0, 0.0],
                emissive_strength: 0.0,
                roughness: 0.72,
                specular: 0.28,
                shininess: 20.0,
                pattern: SurfacePattern::Plain,
                neon_white_mix: 0.0,
            },
        ),
        (
            MAT_COURIER_PACK,
            MaterialDef {
                albedo: [0.82, 0.44, 0.08],
                emissive_rgb: [1.0, 0.56, 0.10],
                emissive_strength: 0.55,
                roughness: 0.38,
                specular: 0.58,
                shininess: 40.0,
                pattern: SurfacePattern::BrushedSteel,
                neon_white_mix: 0.0,
            },
        ),
        (
            MAT_TACTICAL_GLOVE,
            MaterialDef {
                albedo: [0.18, 0.20, 0.26],
                emissive_rgb: [0.08, 0.82, 0.96],
                emissive_strength: 0.18,
                roughness: 0.52,
                specular: 0.42,
                shininess: 32.0,
                pattern: SurfacePattern::Plain,
                neon_white_mix: 0.0,
            },
        ),
    ]
}

/// Returns the built-in physical/armor material registry seeded by `slice-inventory`.
pub fn builtin_materials() -> BTreeMap<MaterialId, MaterialSpec> {
    let specs = [
        MaterialSpec {
            id: MAT_STEEL,
            name: "Steel".into(),
            density_kg_per_m3: 7850.0,
            armor_factor: 1.00,
            acid_resistance: 0.55,
            base_rgb: [0.48, 0.52, 0.58],
            metallic: 0.90,
            render_material: MAT_BALLISTIC_STEEL,
        },
        MaterialSpec {
            id: MAT_SYNTHWEAVE,
            name: "Synthweave".into(),
            density_kg_per_m3: 1150.0,
            armor_factor: 0.45,
            acid_resistance: 0.82,
            base_rgb: [0.16, 0.20, 0.28],
            metallic: 0.12,
            render_material: MAT_SYNTHWEAVE_FABRIC,
        },
        MaterialSpec {
            id: MAT_TITANIUM,
            name: "Titanium".into(),
            density_kg_per_m3: 4500.0,
            armor_factor: 1.25,
            acid_resistance: 0.90,
            base_rgb: [0.62, 0.66, 0.72],
            metallic: 0.95,
            render_material: MAT_BALLISTIC_STEEL,
        },
        MaterialSpec {
            id: MAT_POLYMER,
            name: "Polymer".into(),
            density_kg_per_m3: 1200.0,
            armor_factor: 0.30,
            acid_resistance: 0.92,
            base_rgb: [0.80, 0.44, 0.10],
            metallic: 0.10,
            render_material: MAT_COURIER_PACK,
        },
        MaterialSpec {
            id: MAT_CARBON_FIBER,
            name: "Carbon Fiber".into(),
            density_kg_per_m3: 1600.0,
            armor_factor: 0.85,
            acid_resistance: 0.88,
            base_rgb: [0.14, 0.15, 0.18],
            metallic: 0.35,
            render_material: MAT_TACTICAL_GLOVE,
        },
        MaterialSpec {
            id: MAT_GOLD_ALLOY,
            name: "Gold Alloy".into(),
            density_kg_per_m3: 15500.0,
            armor_factor: 0.20,
            acid_resistance: 0.98,
            base_rgb: [0.95, 0.78, 0.24],
            metallic: 0.98,
            render_material: MAT_COURIER_PACK,
        },
    ];
    specs.into_iter().map(|s| (s.id, s)).collect()
}

/// Starter pockets / utility sling automatically granted to every spawned pawn.
pub fn default_starter_pockets_spec() -> ContainerSpec {
    ContainerSpec {
        name: "Utility Sling & Pockets".into(),
        kind: ContainerKind::DefaultPockets,
        max_weight_kg: 12.0,
        max_volume_l: 14.0,
        own_weight_kg: 0.0,
        own_volume_l: 0.0,
    }
}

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

/// Chrome storage upgrade: concealed internal `SubdermalStashCavity`.
pub fn subdermal_stash_cavity_spec() -> ContainerSpec {
    ContainerSpec {
        name: "Subdermal Stash Cavity".into(),
        kind: ContainerKind::ChromeImplant,
        max_weight_kg: 4.5,
        max_volume_l: 3.5,
        own_weight_kg: 0.4,
        own_volume_l: 0.0,
    }
}

/// Chrome storage upgrade: external magnetic `MagLockDermalPads`.
pub fn mag_lock_dermal_pads_spec() -> ContainerSpec {
    ContainerSpec {
        name: "Mag-Lock Dermal Pads".into(),
        kind: ContainerKind::ChromeImplant,
        max_weight_kg: 16.0,
        max_volume_l: 12.0,
        own_weight_kg: 0.8,
        own_volume_l: 0.5,
    }
}

/// Returns the deterministic procedural rig `attachment_id` for an equipped item entity.
pub fn rig_attachment_id_for_item(item: EntityId) -> String {
    format!("slice_inventory:item_{:x}", item.to_u64())
}

/// Projects an [`EquipmentSpec`] into a pure-Rust [`AttachmentDesc`] for `slice-anatomy`
/// using its exact `(mount_socket, mount_zone, anchor, layer_order, thickness, coverage)`.
pub fn equipment_to_rig_attachment(
    item: EntityId,
    spec: &EquipmentSpec,
    materials: &BTreeMap<MaterialId, MaterialSpec>,
) -> AttachmentDesc {
    let dominant = spec.composition.dominant_material();
    let mat_id = materials
        .get(&dominant)
        .map_or(MAT_BALLISTIC_STEEL, |m| m.render_material);

    let mut att = AttachmentDesc::new(
        rig_attachment_id_for_item(item),
        spec.mount_socket,
        spec.anchor,
    )
    .with_zone(spec.mount_zone)
    .with_stack_layer(spec.layer_order, spec.thickness);

    for cov in &spec.coverage {
        att = att.with_coverage(cov.socket, cov.coverage_pct);
    }

    let primitives = match (spec.mount_socket, spec.mount_zone) {
        (SocketId::Torso, SocketZone::TorsoBack) => vec![
            // Main courier pack shell sitting flush behind TorsoBack.
            PrimitiveDesc::new(
                PrimitiveShape::Box,
                [0.36, 0.44, spec.thickness.max(0.10)],
                MAT_COURIER_PACK,
            )
            .with_offset([0.0, 0.02, -(spec.thickness.max(0.10) * 0.5)]),
            // Top neon courier status strip.
            PrimitiveDesc::new(PrimitiveShape::Box, [0.28, 0.05, 0.03], MAT_BALLISTIC_STEEL)
                .with_offset([0.0, 0.18, -(spec.thickness.max(0.10) + 0.015)])
                .with_emissive([1.0, 0.58, 0.12]),
        ],
        (SocketId::Torso, SocketZone::TorsoFront) => vec![
            // Armored chest plate sitting cleanly on TorsoFront.
            PrimitiveDesc::new(
                PrimitiveShape::Box,
                [0.42, 0.36, spec.thickness.max(0.025)],
                mat_id,
            )
            .with_offset([0.0, 0.04, spec.thickness.max(0.025) * 0.5]),
            // Cyan ballistic status bar across upper sternum.
            PrimitiveDesc::new(
                PrimitiveShape::Box,
                [0.24, 0.035, 0.018],
                MAT_BALLISTIC_STEEL,
            )
            .with_offset([0.0, 0.14, spec.thickness.max(0.025) + 0.008])
            .with_emissive([0.08, 0.85, 1.0]),
        ],
        (SocketId::LeftHand | SocketId::RightHand, _) => vec![
            PrimitiveDesc::new(PrimitiveShape::Box, [0.13, 0.11, 0.13], MAT_TACTICAL_GLOVE)
                .with_offset([0.0, 0.0, 0.0]),
        ],
        (SocketId::LeftEar | SocketId::RightEar, _) => vec![
            PrimitiveDesc::new(PrimitiveShape::Cylinder, [0.018, 0.032, 0.018], mat_id)
                .with_offset([0.0, -0.02, 0.0])
                .with_emissive([0.95, 0.78, 0.24]),
        ],
        _ => vec![
            PrimitiveDesc::new(
                PrimitiveShape::Box,
                [0.14, 0.14, spec.thickness.max(0.03)],
                mat_id,
            )
            .with_offset([0.0, 0.0, 0.0]),
        ],
    };

    att.with_primitives(primitives)
}
