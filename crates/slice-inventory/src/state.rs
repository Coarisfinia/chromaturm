//! Tier 2 slice-owned state and deterministic binary persistence for `slice-inventory`.

use std::collections::{BTreeMap, BTreeSet};

use chromaturm_slice_sdk::{EntityId, SliceError, Snapshot};
use lib_inventory_contract::codec::{ByteReader, write_entity, write_f32, write_str};
use lib_inventory_contract::{
    ContainerSpec, ContainerUsage, EntityLocation, EquipmentSpec, ItemSummary, MaterialComposition,
    MaterialId, MaterialSpec, PawnInventorySnapshot,
};
use lib_transport_contract::CargoClass;

use crate::content::{builtin_materials, default_starter_pockets_spec};

const SNAPSHOT_VERSION: u8 = 1;
const DEFAULT_POCKETS_SALT: u64 = 0x504F_434B_0000_0000;

/// Returns the deterministic starter-pockets container `EntityId` for `pawn`.
pub const fn default_pockets_entity_id(pawn: EntityId) -> EntityId {
    EntityId::from_u64(pawn.to_u64() ^ DEFAULT_POCKETS_SALT)
}

/// Authoritative Tier 2 record for a physical item entity.
#[derive(Debug, Clone, PartialEq)]
pub struct ItemRecord {
    pub entity: EntityId,
    pub name: String,
    pub base_weight_kg: f32,
    pub base_volume_l: f32,
    pub shrink_scale: f32,
    pub composition: MaterialComposition,
    pub equipment: Option<EquipmentSpec>,
    pub location: EntityLocation,
}

/// Authoritative Tier 2 record for a storage container entity.
#[derive(Debug, Clone, PartialEq)]
pub struct ContainerRecord {
    pub entity: EntityId,
    pub owner: Option<EntityId>,
    pub spec: ContainerSpec,
    pub location: EntityLocation,
}

/// Uniform vertical slice implementing zero-clone `EntityId` storage, containers, and materials.
#[derive(Debug)]
pub struct InventorySlice {
    pub(crate) materials: BTreeMap<MaterialId, MaterialSpec>,
    pub(crate) items: BTreeMap<EntityId, ItemRecord>,
    pub(crate) containers: BTreeMap<EntityId, ContainerRecord>,
    pub(crate) pawn_default_containers: BTreeMap<EntityId, EntityId>,
    pub(crate) last_cargo_class: BTreeMap<EntityId, CargoClass>,
    pub(crate) last_focused_pawn: Option<EntityId>,
    pub(crate) last_emitted_ui_hash: Option<u64>,
    pub(crate) last_world_items_hash: Option<u64>,
}

impl Default for InventorySlice {
    fn default() -> Self {
        Self::new()
    }
}

impl InventorySlice {
    pub fn new() -> Self {
        Self {
            materials: builtin_materials(),
            items: BTreeMap::new(),
            containers: BTreeMap::new(),
            pawn_default_containers: BTreeMap::new(),
            last_cargo_class: BTreeMap::new(),
            last_focused_pawn: None,
            last_emitted_ui_hash: None,
            last_world_items_hash: None,
        }
    }

    /// Ensures `pawn` has its default starter pockets / utility sling registered.
    pub(crate) fn ensure_pawn_starter_pockets(&mut self, pawn: EntityId) -> EntityId {
        if let Some(&cid) = self.pawn_default_containers.get(&pawn) {
            return cid;
        }
        let cid = default_pockets_entity_id(pawn);
        self.pawn_default_containers.insert(pawn, cid);
        self.containers
            .entry(cid)
            .or_insert_with(|| ContainerRecord {
                entity: cid,
                owner: Some(pawn),
                spec: default_starter_pockets_spec(),
                location: EntityLocation::CarriedBy(pawn),
            });
        cid
    }

    /// Returns the effective weight (kg) of `item`, including any nested contents if `item`
    /// is itself a container, scaled by `item.shrink_scale`.
    pub(crate) fn effective_item_weight_kg(&self, item: EntityId, depth: usize) -> f32 {
        if depth > 16 {
            return 0.0;
        }
        let Some(rec) = self.items.get(&item) else {
            return self
                .containers
                .get(&item)
                .map_or(0.0, |c| c.spec.own_weight_kg);
        };
        let self_weight = match &rec.equipment {
            Some(eq) => eq.derived_weight_kg(&self.materials, rec.shrink_scale),
            None => rec.base_weight_kg * rec.shrink_scale.clamp(0.01, 1.0),
        };
        let nested: f32 = if self.containers.contains_key(&item) {
            self.items
                .values()
                .filter(|child| {
                    child.entity != item && child.location == EntityLocation::ContainedIn(item)
                })
                .map(|child| self.effective_item_weight_kg(child.entity, depth + 1))
                .sum()
        } else {
            0.0
        };
        self_weight + nested * rec.shrink_scale.clamp(0.01, 1.0)
    }

    /// Returns the effective external volume (L) of `item`, scaled by `item.shrink_scale`.
    pub(crate) fn effective_item_volume_l(&self, item: EntityId) -> f32 {
        let Some(rec) = self.items.get(&item) else {
            return self
                .containers
                .get(&item)
                .map_or(0.0, |c| c.spec.own_volume_l);
        };
        match &rec.equipment {
            Some(eq) => eq.derived_volume_l(rec.shrink_scale),
            None => rec.base_volume_l * rec.shrink_scale.clamp(0.01, 1.0),
        }
    }

    /// Computes `(used_weight_kg, used_volume_l, direct_item_count)` currently inside `container`.
    pub(crate) fn container_used_totals(&self, container: EntityId) -> (f32, f32, u32) {
        let mut weight = 0.0_f32;
        let mut volume = 0.0_f32;
        let mut count = 0_u32;
        for rec in self.items.values() {
            if rec.location == EntityLocation::ContainedIn(container) {
                weight += self.effective_item_weight_kg(rec.entity, 0);
                volume += self.effective_item_volume_l(rec.entity);
                count = count.saturating_add(1);
            }
        }
        (weight, volume, count)
    }

    /// Returns `true` if placing `item` inside `target_container` would create a cycle
    /// (e.g. storing a pack inside itself or inside a pouch already inside that pack).
    pub(crate) fn would_create_cycle(&self, item: EntityId, target_container: EntityId) -> bool {
        let mut cursor = Some(target_container);
        let mut visited = BTreeSet::new();
        while let Some(curr) = cursor {
            if curr == item {
                return true;
            }
            if !visited.insert(curr) {
                return true;
            }
            cursor = self.items.get(&curr).and_then(|rec| match rec.location {
                EntityLocation::ContainedIn(parent) => Some(parent),
                _ => None,
            });
        }
        false
    }

    /// Returns all containers currently attached to `pawn` (starter pockets, chrome implants,
    /// worn packs, or hand-carried containers).
    pub(crate) fn pawn_containers(&self, pawn: EntityId) -> Vec<EntityId> {
        let mut out = Vec::new();
        for (&cid, rec) in &self.containers {
            let owned = rec.owner == Some(pawn);
            let carried_or_equipped = match self.items.get(&cid).map(|i| i.location) {
                Some(EntityLocation::CarriedBy(c)) if c == pawn => true,
                Some(EntityLocation::EquippedOn { wearer, .. }) if wearer == pawn => true,
                _ => {
                    matches!(
                        rec.location,
                        EntityLocation::CarriedBy(c) if c == pawn
                    ) || matches!(
                        rec.location,
                        EntityLocation::EquippedOn { wearer, .. } if wearer == pawn
                    )
                }
            };
            if owned || carried_or_equipped {
                out.push(cid);
            }
        }
        out
    }

    /// Builds a compact [`ItemSummary`] for `rec`.
    pub(crate) fn summarize_item(&self, rec: &ItemRecord) -> ItemSummary {
        let armor_summary = rec
            .equipment
            .as_ref()
            .map_or(0.0, |eq| eq.peak_armor_rating(&self.materials));
        ItemSummary {
            entity: rec.entity,
            name: rec.name.clone(),
            location: rec.location,
            effective_weight_kg: self.effective_item_weight_kg(rec.entity, 0),
            effective_volume_l: self.effective_item_volume_l(rec.entity),
            shrink_scale: rec.shrink_scale,
            armor_summary,
            composition: rec.composition.clone(),
            is_container: self.containers.contains_key(&rec.entity),
        }
    }

    /// Builds a compact Tier 3 [`PawnInventorySnapshot`] for `pawn`.
    pub(crate) fn build_pawn_snapshot(&self, pawn: EntityId) -> PawnInventorySnapshot {
        let container_ids = self.pawn_containers(pawn);
        let container_set: BTreeSet<EntityId> = container_ids.iter().copied().collect();

        let mut carried_in_hands = Vec::new();
        let mut equipped = Vec::new();
        let mut contained_items = Vec::new();

        for rec in self.items.values() {
            match rec.location {
                EntityLocation::CarriedBy(c) if c == pawn => {
                    carried_in_hands.push(self.summarize_item(rec));
                }
                EntityLocation::EquippedOn { wearer, .. } if wearer == pawn => {
                    equipped.push(self.summarize_item(rec));
                }
                EntityLocation::ContainedIn(cid) if container_set.contains(&cid) => {
                    contained_items.push(self.summarize_item(rec));
                }
                _ => {}
            }
        }

        let mut containers = Vec::with_capacity(container_ids.len());
        let mut max_weight_kg = 0.0_f32;
        let mut max_volume_l = 0.0_f32;
        let mut total_volume_l = 0.0_f32;
        for cid in container_ids {
            if let Some(c) = self.containers.get(&cid) {
                let (used_w, used_v, item_count) = self.container_used_totals(cid);
                max_weight_kg += c.spec.max_weight_kg;
                max_volume_l += c.spec.max_volume_l;
                total_volume_l += used_v;
                containers.push(ContainerUsage {
                    container_entity: cid,
                    name: c.spec.name.clone(),
                    kind: c.spec.kind,
                    used_weight_kg: used_w,
                    max_weight_kg: c.spec.max_weight_kg,
                    used_volume_l: used_v,
                    max_volume_l: c.spec.max_volume_l,
                    item_count,
                });
            }
        }

        // Total carried weight = equipped items (including their nested cargo) + hands items
        // + items stored in non-item containers (like starter pockets & chrome implants).
        let mut total_weight_kg = 0.0_f32;
        for item in &equipped {
            total_weight_kg += item.effective_weight_kg;
        }
        for item in &carried_in_hands {
            total_weight_kg += item.effective_weight_kg;
        }
        for c in &containers {
            if !self.items.contains_key(&c.container_entity) {
                total_weight_kg += c.used_weight_kg;
            }
        }

        PawnInventorySnapshot {
            pawn,
            total_weight_kg,
            max_weight_kg,
            total_volume_l,
            max_volume_l,
            carried_in_hands,
            equipped,
            containers,
            contained_items,
        }
    }

    pub(crate) fn save_snapshot(&self) -> Result<Snapshot, SliceError> {
        let mut out = Vec::with_capacity(512);
        out.push(SNAPSHOT_VERSION);

        let mat_len = u32::try_from(self.materials.len()).unwrap_or(u32::MAX);
        out.extend_from_slice(&mat_len.to_le_bytes());
        for spec in self.materials.values() {
            spec.encode_into(&mut out);
        }

        let item_len = u32::try_from(self.items.len()).unwrap_or(u32::MAX);
        out.extend_from_slice(&item_len.to_le_bytes());
        for rec in self.items.values() {
            write_entity(&mut out, rec.entity);
            write_str(&mut out, &rec.name);
            write_f32(&mut out, rec.base_weight_kg);
            write_f32(&mut out, rec.base_volume_l);
            write_f32(&mut out, rec.shrink_scale);
            rec.composition.encode_into(&mut out);
            match &rec.equipment {
                Some(eq) => {
                    out.push(1);
                    eq.encode_into(&mut out);
                }
                None => out.push(0),
            }
            rec.location.encode_into(&mut out);
        }

        let cont_len = u32::try_from(self.containers.len()).unwrap_or(u32::MAX);
        out.extend_from_slice(&cont_len.to_le_bytes());
        for rec in self.containers.values() {
            write_entity(&mut out, rec.entity);
            match rec.owner {
                Some(owner) => {
                    out.push(1);
                    write_entity(&mut out, owner);
                }
                None => out.push(0),
            }
            rec.spec.encode_into(&mut out);
            rec.location.encode_into(&mut out);
        }

        let def_len = u32::try_from(self.pawn_default_containers.len()).unwrap_or(u32::MAX);
        out.extend_from_slice(&def_len.to_le_bytes());
        for (&pawn, &cid) in &self.pawn_default_containers {
            write_entity(&mut out, pawn);
            write_entity(&mut out, cid);
        }

        Ok(Snapshot::new(u32::from(SNAPSHOT_VERSION), out))
    }

    pub(crate) fn load_snapshot(&mut self, snapshot: Snapshot) -> Result<(), SliceError> {
        if snapshot.schema_version != u32::from(SNAPSHOT_VERSION) {
            return Err(SliceError::new(format!(
                "unsupported slice-inventory snapshot schema_version {}",
                snapshot.schema_version
            )));
        }
        let mut reader = ByteReader::new(&snapshot.payload);
        let version = reader
            .read_u8()
            .map_err(|e| SliceError::new(format!("slice-inventory snapshot version: {e}")))?;
        if version != SNAPSHOT_VERSION {
            return Err(SliceError::new(format!(
                "unsupported slice-inventory snapshot version {version}"
            )));
        }

        let mat_len = reader
            .read_len(2048)
            .map_err(|e| SliceError::new(format!("slice-inventory materials len: {e}")))?;
        let mut materials = BTreeMap::new();
        for _ in 0..mat_len {
            let spec = MaterialSpec::decode_from(&mut reader)
                .map_err(|e| SliceError::new(format!("slice-inventory material: {e}")))?;
            materials.insert(spec.id, spec);
        }

        let item_len = reader
            .read_len(65_536)
            .map_err(|e| SliceError::new(format!("slice-inventory items len: {e}")))?;
        let mut items = BTreeMap::new();
        for _ in 0..item_len {
            let entity = reader
                .read_entity()
                .map_err(|e| SliceError::new(format!("slice-inventory item entity: {e}")))?;
            let name = reader
                .read_str()
                .map_err(|e| SliceError::new(format!("slice-inventory item name: {e}")))?;
            let base_weight_kg = reader
                .read_finite_f32()
                .map_err(|e| SliceError::new(format!("slice-inventory item weight: {e}")))?;
            let base_volume_l = reader
                .read_finite_f32()
                .map_err(|e| SliceError::new(format!("slice-inventory item volume: {e}")))?;
            let shrink_scale = reader
                .read_finite_f32()
                .map_err(|e| SliceError::new(format!("slice-inventory item shrink: {e}")))?;
            let composition = MaterialComposition::decode_from(&mut reader)
                .map_err(|e| SliceError::new(format!("slice-inventory item comp: {e}")))?;
            let equipment = match reader
                .read_u8()
                .map_err(|e| SliceError::new(format!("slice-inventory item eq tag: {e}")))?
            {
                0 => None,
                1 => Some(
                    EquipmentSpec::decode_from(&mut reader)
                        .map_err(|e| SliceError::new(format!("slice-inventory item eq: {e}")))?,
                ),
                _ => return Err(SliceError::new("invalid equipment tag in snapshot")),
            };
            let location = EntityLocation::decode_from(&mut reader)
                .map_err(|e| SliceError::new(format!("slice-inventory item loc: {e}")))?;
            items.insert(
                entity,
                ItemRecord {
                    entity,
                    name,
                    base_weight_kg,
                    base_volume_l,
                    shrink_scale,
                    composition,
                    equipment,
                    location,
                },
            );
        }

        let cont_len = reader
            .read_len(65_536)
            .map_err(|e| SliceError::new(format!("slice-inventory containers len: {e}")))?;
        let mut containers = BTreeMap::new();
        for _ in 0..cont_len {
            let entity = reader
                .read_entity()
                .map_err(|e| SliceError::new(format!("slice-inventory cont entity: {e}")))?;
            let owner =
                match reader
                    .read_u8()
                    .map_err(|e| SliceError::new(format!("slice-inventory cont owner tag: {e}")))?
                {
                    0 => None,
                    1 => Some(reader.read_entity().map_err(|e| {
                        SliceError::new(format!("slice-inventory cont owner: {e}"))
                    })?),
                    _ => return Err(SliceError::new("invalid container owner tag in snapshot")),
                };
            let spec = ContainerSpec::decode_from(&mut reader)
                .map_err(|e| SliceError::new(format!("slice-inventory cont spec: {e}")))?;
            let location = EntityLocation::decode_from(&mut reader)
                .map_err(|e| SliceError::new(format!("slice-inventory cont loc: {e}")))?;
            containers.insert(
                entity,
                ContainerRecord {
                    entity,
                    owner,
                    spec,
                    location,
                },
            );
        }

        let def_len = reader
            .read_len(65_536)
            .map_err(|e| SliceError::new(format!("slice-inventory defaults len: {e}")))?;
        let mut pawn_default_containers = BTreeMap::new();
        for _ in 0..def_len {
            let pawn = reader
                .read_entity()
                .map_err(|e| SliceError::new(format!("slice-inventory def pawn: {e}")))?;
            let cid = reader
                .read_entity()
                .map_err(|e| SliceError::new(format!("slice-inventory def cid: {e}")))?;
            pawn_default_containers.insert(pawn, cid);
        }

        reader
            .finish()
            .map_err(|e| SliceError::new(format!("slice-inventory trailing bytes: {e}")))?;

        self.materials = materials;
        self.items = items;
        self.containers = containers;
        self.pawn_default_containers = pawn_default_containers;
        self.last_cargo_class.clear();
        self.last_focused_pawn = None;
        self.last_emitted_ui_hash = None;
        self.last_world_items_hash = None;
        Ok(())
    }
}
