//! Orders identify an entity or a point in the target room.
use std::collections::BTreeSet;

use chromaturm_slice_sdk::{
    CodecError, EntityId, SchemaTyped, SliceContractCommand, TypedKey, Vec3, fnv1a_64_str,
};
use serde::{Deserialize, Serialize};

/// Canonical Tier 3 `TypedStore` namespace owned by `slice-combat`.
pub const COMBAT_NAMESPACE: &str = "slice_combat";

/// Tier 3 key publishing currently engaged combatants for HUD & callout overlays.
pub const ACTIVE_COMBATANTS_KEY: TypedKey<ActiveCombatantsSnapshot> =
    TypedKey::new(COMBAT_NAMESPACE, 1);

/// Snapshot of entities currently engaged in active room combat or alert contact.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActiveCombatantsSnapshot {
    pub entities: BTreeSet<EntityId>,
}

impl SchemaTyped for ActiveCombatantsSnapshot {
    const SCHEMA_NAME: &'static str = "slice_combat:ActiveCombatantsSnapshot:v1";
    const SCHEMA_HASH: u64 = fnv1a_64_str("combat:v1:active_combatants(entities)");

    fn encode(&self) -> Vec<u8> {
        postcard::to_allocvec(self).expect("serializable ActiveCombatantsSnapshot")
    }

    fn decode(bytes: &[u8]) -> Result<Self, CodecError> {
        let (snap, tail) = postcard::take_from_bytes::<Self>(bytes)
            .map_err(|_| CodecError::InvalidValue("ActiveCombatantsSnapshot"))?;
        if !tail.is_empty() {
            return Err(CodecError::InvalidValue("ActiveCombatantsSnapshot"));
        }
        Ok(snap)
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Stance {
    #[default]
    Assist,
    Hold,
    Flee,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Order {
    TakePosition,
    Lethal,
    Subdue,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum Target {
    Entity(EntityId),
    Room(Vec3),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum CombatCmd {
    Stance {
        pawns: Vec<EntityId>,
        stance: Stance,
    },
    Order {
        pawns: Vec<EntityId>,
        target: Target,
        order: Order,
    },
}
impl SliceContractCommand for CombatCmd {
    const INTERFACE_ID: &'static str = "chromaturm:combat/order@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str("combat:v1:stance(ids,stance)|order(ids,target,order)");
    fn encode_contract(&self) -> Vec<u8> {
        postcard::to_allocvec(self).expect("serializable order")
    }
    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let (cmd, tail) = postcard::take_from_bytes::<Self>(bytes)
            .map_err(|_| CodecError::InvalidValue("combat order"))?;
        if !tail.is_empty()
            || matches!(cmd,Self::Order{target:Target::Room(p),..} if !p.distance(Vec3::ZERO).is_finite())
        {
            return Err(CodecError::InvalidValue("combat target"));
        }
        Ok(cmd)
    }
}
