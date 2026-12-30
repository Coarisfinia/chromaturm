//! Built-in element IDs, material compositions, and container specs for `slice-vending`.

use lib_inventory_contract::{
    ContainerKind, ContainerSpec, MAT_GOLD_ALLOY, MAT_POLYMER, MAT_STEEL, MaterialComposition,
};

/// Element ID for a derelict pre-megablock Ancient Vending Machine.
pub const ELEMENT_ANCIENT_VENDING_MACHINE: &str = "slice_vending:ancient_vending_machine";

/// Element ID for an active Living Megacorp Vending Machine.
pub const ELEMENT_LIVING_MEGACORP_VENDING_MACHINE: &str =
    "slice_vending:living_megacorp_vending_machine";

/// Default chassis volume (liters) for inventory container & universal carry registration.
pub const VENDING_CHASSIS_VOLUME_L: f32 = 120.0;

/// Multi-material composition of a standard vending machine chassis (70% steel, 20% polymer,
/// 10% gold-alloy control circuitry).
pub fn vending_chassis_composition() -> MaterialComposition {
    MaterialComposition::new(vec![
        (MAT_STEEL, 70),
        (MAT_POLYMER, 20),
        (MAT_GOLD_ALLOY, 10),
    ])
    .expect("vending chassis composition sums to 100%")
}

/// Multi-material composition of a standard packaged vending stock item.
pub fn stock_item_composition() -> MaterialComposition {
    MaterialComposition::new(vec![(MAT_POLYMER, 80), (MAT_STEEL, 20)])
        .expect("stock item composition sums to 100%")
}

/// Container specification for a vending machine's internal stock bay.
pub fn vending_container_spec() -> ContainerSpec {
    ContainerSpec {
        kind: ContainerKind::WorldContainer,
        name: "Vending Stock Bay".into(),
        max_weight_kg: 100.0,
        max_volume_l: 100.0,
        own_weight_kg: 0.0,
        own_volume_l: 0.0,
    }
}
