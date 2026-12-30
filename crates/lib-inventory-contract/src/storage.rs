//! Zero-clone `EntityId` location model (`EntityLocation`), Weight + Volume `ContainerSpec`,
//! and compact Tier 3 `PawnInventorySnapshot`.

use chromaturm_slice_sdk::{CodecError, EntityId, SchemaTyped, VoxelPos};
use lib_render_desc::{SocketId, SocketZone};

use crate::codec::{ByteReader, MAX_VEC_LEN, write_entity, write_f32, write_str, write_voxel_pos};
use crate::materials::MaterialComposition;

/// Zero-clone location/attachment state of any physical entity in Chromaturm.
///
/// Entities NEVER clone or change `EntityId` when picked up, stored inside containers,
/// dropped onto the floor, or equipped onto a pawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EntityLocation {
    /// Resting in the world at `VoxelPos`.
    Placed(VoxelPos),
    /// Held directly in a pawn's hands (universal carry of *anything*, including heavy props
    /// like vending machines, severed body parts, or loaded containers).
    CarriedBy(EntityId),
    /// Stored inside another container entity (containers are themselves `EntityId`s).
    ContainedIn(EntityId),
    /// Equipped on a pawn's procedural rig socket + directional zone.
    EquippedOn {
        wearer: EntityId,
        socket: SocketId,
        zone: SocketZone,
    },
}

impl EntityLocation {
    pub fn encode_into(&self, out: &mut Vec<u8>) {
        match *self {
            Self::Placed(pos) => {
                out.push(0);
                write_voxel_pos(out, pos);
            }
            Self::CarriedBy(carrier) => {
                out.push(1);
                write_entity(out, carrier);
            }
            Self::ContainedIn(container) => {
                out.push(2);
                write_entity(out, container);
            }
            Self::EquippedOn {
                wearer,
                socket,
                zone,
            } => {
                out.push(3);
                write_entity(out, wearer);
                out.push(socket.as_u8());
                out.push(zone.as_u8());
            }
        }
    }

    pub fn decode_from(reader: &mut ByteReader<'_>) -> Result<Self, CodecError> {
        match reader.read_u8()? {
            0 => Ok(Self::Placed(reader.read_voxel_pos()?)),
            1 => Ok(Self::CarriedBy(reader.read_entity()?)),
            2 => Ok(Self::ContainedIn(reader.read_entity()?)),
            3 => {
                let wearer = reader.read_entity()?;
                let socket = SocketId::from_u8(reader.read_u8()?).ok_or(
                    CodecError::InvalidValue("unknown SocketId in EntityLocation"),
                )?;
                let zone = SocketZone::from_u8(reader.read_u8()?).ok_or(
                    CodecError::InvalidValue("unknown SocketZone in EntityLocation"),
                )?;
                Ok(Self::EquippedOn {
                    wearer,
                    socket,
                    zone,
                })
            }
            _ => Err(CodecError::InvalidValue(
                "unknown EntityLocation discriminant",
            )),
        }
    }
}

/// Semantic category of a storage container.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[repr(u8)]
pub enum ContainerKind {
    /// Built-in starter pockets / utility sling every pawn receives automatically.
    #[default]
    DefaultPockets = 0,
    /// Worn equipment container (e.g. `CourierPack` mounted on `TorsoBack`).
    WornPack = 1,
    /// Cyberware storage upgrade (e.g. `SubdermalStashCavity`, `MagLockDermalPads`).
    ChromeImplant = 2,
    /// World-placed or portable crate/container entity.
    WorldContainer = 3,
}

impl ContainerKind {
    pub const fn as_u8(self) -> u8 {
        self as u8
    }

    pub const fn from_u8(raw: u8) -> Result<Self, CodecError> {
        match raw {
            0 => Ok(Self::DefaultPockets),
            1 => Ok(Self::WornPack),
            2 => Ok(Self::ChromeImplant),
            3 => Ok(Self::WorldContainer),
            _ => Err(CodecError::InvalidValue(
                "unknown ContainerKind discriminant",
            )),
        }
    }
}

/// Weight (`kg`) + Volume (`L`) storage capacity descriptor (zero grid Tetris).
#[derive(Debug, Clone, PartialEq)]
pub struct ContainerSpec {
    pub name: String,
    pub kind: ContainerKind,
    /// Maximum cargo weight in kilograms (`kg`).
    pub max_weight_kg: f32,
    /// Maximum cargo volume in liters (`L`).
    pub max_volume_l: f32,
    /// Empty weight of the container itself (`kg`).
    pub own_weight_kg: f32,
    /// External volume occupied by the container itself (`L`).
    pub own_volume_l: f32,
}

impl ContainerSpec {
    pub fn encode_into(&self, out: &mut Vec<u8>) {
        write_str(out, &self.name);
        out.push(self.kind.as_u8());
        write_f32(out, self.max_weight_kg);
        write_f32(out, self.max_volume_l);
        write_f32(out, self.own_weight_kg);
        write_f32(out, self.own_volume_l);
    }

    pub fn decode_from(reader: &mut ByteReader<'_>) -> Result<Self, CodecError> {
        let name = reader.read_str()?;
        let kind = ContainerKind::from_u8(reader.read_u8()?)?;
        let max_weight_kg = reader.read_finite_f32()?;
        let max_volume_l = reader.read_finite_f32()?;
        let own_weight_kg = reader.read_finite_f32()?;
        let own_volume_l = reader.read_finite_f32()?;
        if max_weight_kg < 0.0 || max_volume_l < 0.0 || own_weight_kg < 0.0 || own_volume_l < 0.0 {
            return Err(CodecError::InvalidValue(
                "container capacities and dimensions must be non-negative",
            ));
        }
        Ok(Self {
            name,
            kind,
            max_weight_kg,
            max_volume_l,
            own_weight_kg,
            own_volume_l,
        })
    }
}

/// Compact summary of one tracked item inside a [`PawnInventorySnapshot`].
#[derive(Debug, Clone, PartialEq)]
pub struct ItemSummary {
    pub entity: EntityId,
    pub name: String,
    pub location: EntityLocation,
    pub effective_weight_kg: f32,
    pub effective_volume_l: f32,
    pub shrink_scale: f32,
    pub armor_summary: f32,
    pub composition: MaterialComposition,
    pub is_container: bool,
}

impl ItemSummary {
    pub fn encode_into(&self, out: &mut Vec<u8>) {
        write_entity(out, self.entity);
        write_str(out, &self.name);
        self.location.encode_into(out);
        write_f32(out, self.effective_weight_kg);
        write_f32(out, self.effective_volume_l);
        write_f32(out, self.shrink_scale);
        write_f32(out, self.armor_summary);
        self.composition.encode_into(out);
        out.push(u8::from(self.is_container));
    }

    pub fn decode_from(reader: &mut ByteReader<'_>) -> Result<Self, CodecError> {
        Ok(Self {
            entity: reader.read_entity()?,
            name: reader.read_str()?,
            location: EntityLocation::decode_from(reader)?,
            effective_weight_kg: reader.read_finite_f32()?,
            effective_volume_l: reader.read_finite_f32()?,
            shrink_scale: reader.read_finite_f32()?,
            armor_summary: reader.read_finite_f32()?,
            composition: MaterialComposition::decode_from(reader)?,
            is_container: reader.read_bool()?,
        })
    }
}

/// Live Weight + Volume usage summary for one container accessible to a pawn.
#[derive(Debug, Clone, PartialEq)]
pub struct ContainerUsage {
    pub container_entity: EntityId,
    pub name: String,
    pub kind: ContainerKind,
    pub used_weight_kg: f32,
    pub max_weight_kg: f32,
    pub used_volume_l: f32,
    pub max_volume_l: f32,
    pub item_count: u32,
}

impl ContainerUsage {
    pub fn encode_into(&self, out: &mut Vec<u8>) {
        write_entity(out, self.container_entity);
        write_str(out, &self.name);
        out.push(self.kind.as_u8());
        write_f32(out, self.used_weight_kg);
        write_f32(out, self.max_weight_kg);
        write_f32(out, self.used_volume_l);
        write_f32(out, self.max_volume_l);
        out.extend_from_slice(&self.item_count.to_le_bytes());
    }

    pub fn decode_from(reader: &mut ByteReader<'_>) -> Result<Self, CodecError> {
        Ok(Self {
            container_entity: reader.read_entity()?,
            name: reader.read_str()?,
            kind: ContainerKind::from_u8(reader.read_u8()?)?,
            used_weight_kg: reader.read_finite_f32()?,
            max_weight_kg: reader.read_finite_f32()?,
            used_volume_l: reader.read_finite_f32()?,
            max_volume_l: reader.read_finite_f32()?,
            item_count: reader.read_u32()?,
        })
    }
}

/// Compact Tier 3 read-only snapshot of a pawn's Weight + Volume storage & equipment.
#[derive(Debug, Clone, PartialEq)]
pub struct PawnInventorySnapshot {
    pub pawn: EntityId,
    pub total_weight_kg: f32,
    pub max_weight_kg: f32,
    pub total_volume_l: f32,
    pub max_volume_l: f32,
    pub carried_in_hands: Vec<ItemSummary>,
    pub equipped: Vec<ItemSummary>,
    pub containers: Vec<ContainerUsage>,
    pub contained_items: Vec<ItemSummary>,
}

impl SchemaTyped for PawnInventorySnapshot {
    const SCHEMA_NAME: &'static str = "chromaturm:lib_inventory_contract/pawn_inventory:v1";

    fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(256);
        write_entity(&mut out, self.pawn);
        write_f32(&mut out, self.total_weight_kg);
        write_f32(&mut out, self.max_weight_kg);
        write_f32(&mut out, self.total_volume_l);
        write_f32(&mut out, self.max_volume_l);
        encode_items(&self.carried_in_hands, &mut out);
        encode_items(&self.equipped, &mut out);
        let c_len = u32::try_from(self.containers.len()).unwrap_or(u32::MAX);
        out.extend_from_slice(&c_len.to_le_bytes());
        for c in &self.containers {
            c.encode_into(&mut out);
        }
        encode_items(&self.contained_items, &mut out);
        out
    }

    fn decode(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut reader = ByteReader::new(bytes);
        let pawn = reader.read_entity()?;
        let total_weight_kg = reader.read_finite_f32()?;
        let max_weight_kg = reader.read_finite_f32()?;
        let total_volume_l = reader.read_finite_f32()?;
        let max_volume_l = reader.read_finite_f32()?;
        let carried_in_hands = decode_items(&mut reader)?;
        let equipped = decode_items(&mut reader)?;
        let c_len = reader.read_len(MAX_VEC_LEN)?;
        let mut containers = Vec::with_capacity(c_len);
        for _ in 0..c_len {
            containers.push(ContainerUsage::decode_from(&mut reader)?);
        }
        let contained_items = decode_items(&mut reader)?;
        reader.finish()?;
        Ok(Self {
            pawn,
            total_weight_kg,
            max_weight_kg,
            total_volume_l,
            max_volume_l,
            carried_in_hands,
            equipped,
            containers,
            contained_items,
        })
    }
}

fn encode_items(items: &[ItemSummary], out: &mut Vec<u8>) {
    let len = u32::try_from(items.len()).unwrap_or(u32::MAX);
    out.extend_from_slice(&len.to_le_bytes());
    for item in items {
        item.encode_into(out);
    }
}

fn decode_items(reader: &mut ByteReader<'_>) -> Result<Vec<ItemSummary>, CodecError> {
    let len = reader.read_len(MAX_VEC_LEN)?;
    let mut items = Vec::with_capacity(len);
    for _ in 0..len {
        items.push(ItemSummary::decode_from(reader)?);
    }
    Ok(items)
}

/// Compact summary of one world-placed (`EntityLocation::Placed`) item in [`WorldItemsSnapshot`].
#[derive(Debug, Clone, PartialEq)]
pub struct WorldItemEntry {
    pub entity: EntityId,
    pub name: String,
    pub pos: VoxelPos,
    pub effective_weight_kg: f32,
    pub effective_volume_l: f32,
    pub shrink_scale: f32,
    pub is_container: bool,
}

impl WorldItemEntry {
    pub fn encode_into(&self, out: &mut Vec<u8>) {
        write_entity(out, self.entity);
        write_str(out, &self.name);
        write_voxel_pos(out, self.pos);
        write_f32(out, self.effective_weight_kg);
        write_f32(out, self.effective_volume_l);
        write_f32(out, self.shrink_scale);
        out.push(u8::from(self.is_container));
    }

    pub fn decode_from(reader: &mut ByteReader<'_>) -> Result<Self, CodecError> {
        Ok(Self {
            entity: reader.read_entity()?,
            name: reader.read_str()?,
            pos: reader.read_voxel_pos()?,
            effective_weight_kg: reader.read_finite_f32()?,
            effective_volume_l: reader.read_finite_f32()?,
            shrink_scale: reader.read_finite_f32()?,
            is_container: reader.read_bool()?,
        })
    }
}

/// Compact Tier 3 read-only snapshot of all world-placed items published by `slice-inventory`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct WorldItemsSnapshot {
    pub items: Vec<WorldItemEntry>,
}

impl SchemaTyped for WorldItemsSnapshot {
    const SCHEMA_NAME: &'static str = "chromaturm:lib_inventory_contract/world_items:v1";

    fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(4 + self.items.len() * 48);
        let len = u32::try_from(self.items.len().min(MAX_VEC_LEN)).unwrap_or(0);
        out.extend_from_slice(&len.to_le_bytes());
        for item in self.items.iter().take(MAX_VEC_LEN) {
            item.encode_into(&mut out);
        }
        out
    }

    fn decode(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut reader = ByteReader::new(bytes);
        let len = reader.read_len(MAX_VEC_LEN)?;
        let mut items = Vec::with_capacity(len);
        for _ in 0..len {
            items.push(WorldItemEntry::decode_from(&mut reader)?);
        }
        reader.finish()?;
        Ok(Self { items })
    }
}
