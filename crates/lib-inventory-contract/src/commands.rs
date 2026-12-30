//! Tier 4 typed contract commands and events for `slice-inventory`.

use chromaturm_slice_sdk::{
    CodecError, EntityId, SliceContractCommand, SliceContractEvent, VoxelPos, fnv1a_64_str,
};
use lib_render_desc::{SocketId, SocketZone};

use crate::codec::{ByteReader, write_entity, write_f32, write_str, write_voxel_pos};
use crate::equipment::EquipmentSpec;
use crate::materials::{MaterialComposition, MaterialSpec};
use crate::storage::{ContainerSpec, EntityLocation};

/// Tier 4 command registering or updating a [`MaterialSpec`] in `slice-inventory`.
#[derive(Debug, Clone, PartialEq)]
pub struct RegisterMaterialCmd {
    pub spec: MaterialSpec,
}

impl SliceContractCommand for RegisterMaterialCmd {
    const INTERFACE_ID: &'static str = "chromaturm:inventory/register-material@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:inventory/register-material@0.1.0|RegisterMaterialCmd(spec:MaterialSpec)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(64);
        self.spec.encode_into(&mut out);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut reader = ByteReader::new(bytes);
        let spec = MaterialSpec::decode_from(&mut reader)?;
        reader.finish()?;
        Ok(Self { spec })
    }
}

/// Tier 4 command registering physical/material/equipment metadata for an existing `EntityId`
/// (zero-clone: attaches metadata to the live universe-scoped entity).
#[derive(Debug, Clone, PartialEq)]
pub struct RegisterItemCmd {
    pub entity: EntityId,
    pub name: String,
    pub weight_kg: f32,
    pub volume_l: f32,
    pub composition: MaterialComposition,
    pub equipment: Option<EquipmentSpec>,
    pub initial_location: EntityLocation,
}

impl SliceContractCommand for RegisterItemCmd {
    const INTERFACE_ID: &'static str = "chromaturm:inventory/register-item@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:inventory/register-item@0.1.0|RegisterItemCmd(entity,name,weight,vol,comp,equip,loc)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(128);
        write_entity(&mut out, self.entity);
        write_str(&mut out, &self.name);
        write_f32(&mut out, self.weight_kg);
        write_f32(&mut out, self.volume_l);
        self.composition.encode_into(&mut out);
        match &self.equipment {
            Some(eq) => {
                out.push(1);
                eq.encode_into(&mut out);
            }
            None => out.push(0),
        }
        self.initial_location.encode_into(&mut out);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut reader = ByteReader::new(bytes);
        let entity = reader.read_entity()?;
        let name = reader.read_str()?;
        let weight_kg = reader.read_finite_f32()?;
        let volume_l = reader.read_finite_f32()?;
        if weight_kg < 0.0 || volume_l < 0.0 {
            return Err(CodecError::InvalidValue(
                "item weight and volume must be non-negative",
            ));
        }
        let composition = MaterialComposition::decode_from(&mut reader)?;
        let equipment = match reader.read_u8()? {
            0 => None,
            1 => Some(EquipmentSpec::decode_from(&mut reader)?),
            _ => return Err(CodecError::InvalidValue("invalid equipment option tag")),
        };
        let initial_location = EntityLocation::decode_from(&mut reader)?;
        reader.finish()?;
        Ok(Self {
            entity,
            name,
            weight_kg,
            volume_l,
            composition,
            equipment,
            initial_location,
        })
    }
}

/// Tier 4 command registering a container entity (starter pockets, worn pack, chrome implant,
/// or world crate) with Weight + Volume capacity.
#[derive(Debug, Clone, PartialEq)]
pub struct RegisterContainerCmd {
    pub entity: EntityId,
    pub owner: Option<EntityId>,
    pub spec: ContainerSpec,
    pub location: EntityLocation,
}

impl SliceContractCommand for RegisterContainerCmd {
    const INTERFACE_ID: &'static str = "chromaturm:inventory/register-container@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:inventory/register-container@0.1.0|RegisterContainerCmd(entity,owner,spec,loc)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(96);
        write_entity(&mut out, self.entity);
        match self.owner {
            Some(owner) => {
                out.push(1);
                write_entity(&mut out, owner);
            }
            None => out.push(0),
        }
        self.spec.encode_into(&mut out);
        self.location.encode_into(&mut out);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut reader = ByteReader::new(bytes);
        let entity = reader.read_entity()?;
        let owner = match reader.read_u8()? {
            0 => None,
            1 => Some(reader.read_entity()?),
            _ => return Err(CodecError::InvalidValue("invalid owner option tag")),
        };
        let spec = ContainerSpec::decode_from(&mut reader)?;
        let location = EntityLocation::decode_from(&mut reader)?;
        reader.finish()?;
        Ok(Self {
            entity,
            owner,
            spec,
            location,
        })
    }
}

/// Tier 4 command picking up *any* entity directly into a pawn's hands (`EntityLocation::CarriedBy`)
/// while preserving its exact `EntityId` (zero-clone!).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PickUpEntityCmd {
    pub carrier: EntityId,
    pub item: EntityId,
}

impl SliceContractCommand for PickUpEntityCmd {
    const INTERFACE_ID: &'static str = "chromaturm:inventory/pick-up-entity@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:inventory/pick-up-entity@0.1.0|PickUpEntityCmd(carrier:u64,item:u64)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(16);
        write_entity(&mut out, self.carrier);
        write_entity(&mut out, self.item);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut reader = ByteReader::new(bytes);
        let carrier = reader.read_entity()?;
        let item = reader.read_entity()?;
        reader.finish()?;
        Ok(Self { carrier, item })
    }
}

/// Tier 4 command storing `item` inside `container` (`EntityLocation::ContainedIn(container)`),
/// validating Weight + Volume capacity and rejecting container cycles.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StoreInContainerCmd {
    pub actor: EntityId,
    pub item: EntityId,
    pub container: EntityId,
}

impl SliceContractCommand for StoreInContainerCmd {
    const INTERFACE_ID: &'static str = "chromaturm:inventory/store-in-container@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:inventory/store-in-container@0.1.0|StoreInContainerCmd(actor:u64,item:u64,container:u64)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(24);
        write_entity(&mut out, self.actor);
        write_entity(&mut out, self.item);
        write_entity(&mut out, self.container);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut reader = ByteReader::new(bytes);
        let actor = reader.read_entity()?;
        let item = reader.read_entity()?;
        let container = reader.read_entity()?;
        reader.finish()?;
        Ok(Self {
            actor,
            item,
            container,
        })
    }
}

/// Tier 4 command dropping `item` onto `pos` (`EntityLocation::Placed(pos)`), keeping any
/// nested items inside `item` (if `item` is a container) intact with their exact `EntityId`s.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DropEntityCmd {
    pub actor: EntityId,
    pub item: EntityId,
    pub pos: VoxelPos,
}

impl SliceContractCommand for DropEntityCmd {
    const INTERFACE_ID: &'static str = "chromaturm:inventory/drop-entity@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:inventory/drop-entity@0.1.0|DropEntityCmd(actor:u64,item:u64,pos:VoxelPos)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(28);
        write_entity(&mut out, self.actor);
        write_entity(&mut out, self.item);
        write_voxel_pos(&mut out, self.pos);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut reader = ByteReader::new(bytes);
        let actor = reader.read_entity()?;
        let item = reader.read_entity()?;
        let pos = reader.read_voxel_pos()?;
        reader.finish()?;
        Ok(Self { actor, item, pos })
    }
}

/// Tier 4 command equipping `item` onto `(wearer, socket, zone)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EquipItemCmd {
    pub wearer: EntityId,
    pub item: EntityId,
    pub socket: SocketId,
    pub zone: SocketZone,
}

impl SliceContractCommand for EquipItemCmd {
    const INTERFACE_ID: &'static str = "chromaturm:inventory/equip-item@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:inventory/equip-item@0.1.0|EquipItemCmd(wearer:u64,item:u64,socket:u8,zone:u8)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(18);
        write_entity(&mut out, self.wearer);
        write_entity(&mut out, self.item);
        out.push(self.socket.as_u8());
        out.push(self.zone.as_u8());
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut reader = ByteReader::new(bytes);
        let wearer = reader.read_entity()?;
        let item = reader.read_entity()?;
        let socket = SocketId::from_u8(reader.read_u8()?)
            .ok_or(CodecError::InvalidValue("unknown SocketId"))?;
        let zone = SocketZone::from_u8(reader.read_u8()?)
            .ok_or(CodecError::InvalidValue("unknown SocketZone"))?;
        reader.finish()?;
        Ok(Self {
            wearer,
            item,
            socket,
            zone,
        })
    }
}

/// Tier 4 command unequipping `item` from `wearer` back into `CarriedBy(wearer)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnequipItemCmd {
    pub wearer: EntityId,
    pub item: EntityId,
}

impl SliceContractCommand for UnequipItemCmd {
    const INTERFACE_ID: &'static str = "chromaturm:inventory/unequip-item@0.1.0";
    const SCHEMA_HASH: u64 =
        fnv1a_64_str("chromaturm:inventory/unequip-item@0.1.0|UnequipItemCmd(wearer:u64,item:u64)");

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(16);
        write_entity(&mut out, self.wearer);
        write_entity(&mut out, self.item);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut reader = ByteReader::new(bytes);
        let wearer = reader.read_entity()?;
        let item = reader.read_entity()?;
        reader.finish()?;
        Ok(Self { wearer, item })
    }
}

/// Tier 4 command applying a late-game shrinking device compression factor (`0.01..=1.0`)
/// to `item` while preserving its exact `EntityId`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ApplyShrinkCmd {
    pub item: EntityId,
    pub shrink_scale: f32,
}

impl SliceContractCommand for ApplyShrinkCmd {
    const INTERFACE_ID: &'static str = "chromaturm:inventory/apply-shrink@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:inventory/apply-shrink@0.1.0|ApplyShrinkCmd(item:u64,shrink_scale:f32)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(12);
        write_entity(&mut out, self.item);
        write_f32(&mut out, self.shrink_scale);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut reader = ByteReader::new(bytes);
        let item = reader.read_entity()?;
        let shrink_scale = reader.read_finite_f32()?;
        if !(0.01..=1.0).contains(&shrink_scale) {
            return Err(CodecError::InvalidValue(
                "shrink_scale must be within 0.01..=1.0",
            ));
        }
        reader.finish()?;
        Ok(Self { item, shrink_scale })
    }
}

/// Tier 4 event emitted whenever an entity changes its zero-clone [`EntityLocation`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EntityLocationChangedEvent {
    pub entity: EntityId,
    pub previous: Option<EntityLocation>,
    pub current: EntityLocation,
}

impl SliceContractEvent for EntityLocationChangedEvent {
    const INTERFACE_ID: &'static str = "chromaturm:inventory/entity-location-changed@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:inventory/entity-location-changed@0.1.0|EntityLocationChangedEvent(entity,prev,curr)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(32);
        write_entity(&mut out, self.entity);
        match self.previous {
            Some(prev) => {
                out.push(1);
                prev.encode_into(&mut out);
            }
            None => out.push(0),
        }
        self.current.encode_into(&mut out);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut reader = ByteReader::new(bytes);
        let entity = reader.read_entity()?;
        let previous = match reader.read_u8()? {
            0 => None,
            1 => Some(EntityLocation::decode_from(&mut reader)?),
            _ => return Err(CodecError::InvalidValue("invalid previous option tag")),
        };
        let current = EntityLocation::decode_from(&mut reader)?;
        reader.finish()?;
        Ok(Self {
            entity,
            previous,
            current,
        })
    }
}
