//! Pure shared Tier 3 / Tier 4 contract library for pawn storage, zero-clone `EntityId`
//! containers, Weight + Volume capacity, multi-material `%` composition, explicit body-part
//! coverage, and equipment stat derivation (GitHub Issue #29).
//!
//! Zero simulation or rendering dependencies — strictly pure Rust data types, deterministic
//! stat-derivation helpers, and bounds-checked binary codecs.

pub mod codec;
pub mod commands;
pub mod equipment;
pub mod materials;
pub mod storage;

#[cfg(test)]
mod tests;

use chromaturm_slice_sdk::{EntityId, TypedKey};

pub use commands::{
    ApplyShrinkCmd, DropEntityCmd, EntityLocationChangedEvent, EquipItemCmd, PickUpEntityCmd,
    RegisterContainerCmd, RegisterItemCmd, RegisterMaterialCmd, StoreInContainerCmd,
    UnequipItemCmd,
};
pub use equipment::{EquipmentSpec, socket_surface_area_m2};
pub use materials::{
    MAT_CARBON_FIBER, MAT_GOLD_ALLOY, MAT_POLYMER, MAT_STEEL, MAT_SYNTHWEAVE, MAT_TITANIUM,
    MaterialComposition, MaterialId, MaterialSpec,
};
pub use storage::{
    ContainerKind, ContainerSpec, ContainerUsage, EntityLocation, ItemSummary,
    PawnInventorySnapshot, WorldItemEntry, WorldItemsSnapshot,
};

/// Canonical Tier 3 `TypedStore` namespace owned by `slice-inventory`.
pub const INVENTORY_NAMESPACE: &str = "slice_inventory";

/// Deterministic Tier 3 [`TypedKey`] publishing `pawn`'s latest [`PawnInventorySnapshot`].
pub const fn entity_inventory_snapshot_key(pawn: EntityId) -> TypedKey<PawnInventorySnapshot> {
    TypedKey::new(INVENTORY_NAMESPACE, pawn.to_u64())
}

/// Tier 3 [`TypedKey`] publishing all world-placed items in [`WorldItemsSnapshot`].
pub const WORLD_ITEMS_SNAPSHOT_KEY: TypedKey<WorldItemsSnapshot> =
    TypedKey::new(INVENTORY_NAMESPACE, u64::MAX - 1);

pub mod presets;
