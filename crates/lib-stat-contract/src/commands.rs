use chromaturm_slice_sdk::{CodecError, EntityId, SliceContractCommand, fnv1a_64_str};

use crate::anatomy::BodyPartId;
use crate::codec::{ByteReader, write_entity, write_f32, write_opt_u32, write_stat_id, write_str};
use crate::{StatDefinition, StatId, StatKey, StatTag};

// =============================================================================
// Tier 4 Contract Commands (handled by `slice-pawn-stats`)
// =============================================================================

/// Registers (or updates) a stat definition in `slice-pawn-stats`.
#[derive(Debug, Clone, PartialEq)]
pub struct RegisterStatCmd(pub StatDefinition);

impl RegisterStatCmd {
    /// Strongly typed constructor binding this registration to `key`.
    pub fn for_key<S: StatTag>(
        key: StatKey<S>,
        display_name: impl Into<String>,
        min_value: f32,
        max_value: f32,
        default_value: f32,
        decay_per_tick: f32,
        owner_slice: impl Into<String>,
    ) -> Self {
        Self(StatDefinition::for_key(
            key,
            display_name,
            min_value,
            max_value,
            default_value,
            decay_per_tick,
            owner_slice,
        ))
    }

    /// Strongly typed constructor binding this registration to a [`BodyPartId`].
    pub fn for_body_part(part: BodyPartId, owner_slice: impl Into<String>) -> Self {
        Self(StatDefinition::for_body_part(part, owner_slice))
    }

    /// Attaches an optional parent [`StatId`] for hierarchical anatomy/cyberware topology.
    pub fn with_parent_stat(mut self, parent_stat_id: Option<StatId>) -> Self {
        self.0 = self.0.with_parent_stat(parent_stat_id);
        self
    }

    /// Configures optional low/critical/high threshold crossings.
    pub fn with_thresholds(
        mut self,
        low: Option<f32>,
        critical: Option<f32>,
        high: Option<f32>,
    ) -> Self {
        self.0 = self.0.with_thresholds(low, critical, high);
        self
    }

    /// Attaches free-form grouping tags (UI/debug metadata only).
    pub fn with_tags<I, T>(mut self, tags: I) -> Self
    where
        I: IntoIterator<Item = T>,
        T: Into<String>,
    {
        self.0 = self.0.with_tags(tags);
        self
    }

    /// Sets the transparent player-facing description surfaced in live `(?)` docs popovers.
    pub fn with_description(mut self, description: impl Into<String>) -> Self {
        self.0 = self.0.with_description(description);
        self
    }

    /// Sets transparent cross-stat influence notes surfaced in live `(?)` docs popovers.
    pub fn with_influences<I, T>(mut self, influences: I) -> Self
    where
        I: IntoIterator<Item = T>,
        T: Into<String>,
    {
        self.0 = self.0.with_influences(influences);
        self
    }
}

impl SliceContractCommand for RegisterStatCmd {
    const INTERFACE_ID: &'static str = "chromaturm:pawn-stats/register-stat@0.2.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:pawn-stats/register-stat@0.2.0|RegisterStatCmd(StatDefinition:v5:stat_id_u64+docs+parent_stat)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(72);
        self.0.encode_bytes(&mut out);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut reader = ByteReader::new(bytes);
        let def = StatDefinition::decode_from(&mut reader)?;
        reader.finish()?;
        Ok(Self(def))
    }
}

/// Cleanly unregisters a stat owned by `owner_slice` from `slice-pawn-stats`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnregisterStatCmd {
    pub stat_id: StatId,
    pub owner_slice: String,
}

impl UnregisterStatCmd {
    /// Strongly typed constructor bound to `key`.
    pub fn new<S: StatTag>(key: StatKey<S>, owner_slice: impl Into<String>) -> Self {
        Self {
            stat_id: key.id(),
            owner_slice: owner_slice.into(),
        }
    }

    /// Strongly typed constructor bound to a [`BodyPartId`].
    pub fn for_body_part(part: BodyPartId, owner_slice: impl Into<String>) -> Self {
        Self {
            stat_id: part.stat_id(),
            owner_slice: owner_slice.into(),
        }
    }
}

impl SliceContractCommand for UnregisterStatCmd {
    const INTERFACE_ID: &'static str = "chromaturm:pawn-stats/unregister-stat@0.2.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:pawn-stats/unregister-stat@0.2.0|UnregisterStatCmd(stat_id:u64,owner_slice:str)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(12 + self.owner_slice.len());
        write_stat_id(&mut out, self.stat_id);
        write_str(&mut out, &self.owner_slice);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut reader = ByteReader::new(bytes);
        let stat_id = reader.read_stat_id()?;
        let owner_slice = reader.read_non_empty_str()?;
        reader.finish()?;
        Ok(Self {
            stat_id,
            owner_slice,
        })
    }
}

/// Adjusts an entity's base value for `stat_id` by `delta` (clamped to `[min_value, max_value]`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ModifyStatCmd {
    pub entity: EntityId,
    pub stat_id: StatId,
    pub delta: f32,
}

impl ModifyStatCmd {
    /// Strongly typed constructor bound to `key`.
    pub const fn new<S: StatTag>(entity: EntityId, key: StatKey<S>, delta: f32) -> Self {
        Self {
            entity,
            stat_id: key.id(),
            delta,
        }
    }

    /// Strongly typed constructor bound to a [`BodyPartId`].
    pub const fn for_body_part(entity: EntityId, part: BodyPartId, delta: f32) -> Self {
        Self {
            entity,
            stat_id: part.stat_id(),
            delta,
        }
    }
}

impl SliceContractCommand for ModifyStatCmd {
    const INTERFACE_ID: &'static str = "chromaturm:pawn-stats/modify-stat@0.2.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:pawn-stats/modify-stat@0.2.0|ModifyStatCmd(entity:u64,stat_id:u64,delta:f32)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(20);
        write_entity(&mut out, self.entity);
        write_stat_id(&mut out, self.stat_id);
        write_f32(&mut out, self.delta);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut reader = ByteReader::new(bytes);
        let entity = reader.read_entity()?;
        let stat_id = reader.read_stat_id()?;
        let delta = reader.read_finite_f32()?;
        reader.finish()?;
        Ok(Self {
            entity,
            stat_id,
            delta,
        })
    }
}

/// Sets an entity's base value for `stat_id` to `value` (clamped to `[min_value, max_value]`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SetStatCmd {
    pub entity: EntityId,
    pub stat_id: StatId,
    pub value: f32,
}

impl SetStatCmd {
    /// Strongly typed constructor bound to `key`.
    pub const fn new<S: StatTag>(entity: EntityId, key: StatKey<S>, value: f32) -> Self {
        Self {
            entity,
            stat_id: key.id(),
            value,
        }
    }

    /// Strongly typed constructor bound to a [`BodyPartId`].
    pub const fn for_body_part(entity: EntityId, part: BodyPartId, value: f32) -> Self {
        Self {
            entity,
            stat_id: part.stat_id(),
            value,
        }
    }
}

impl SliceContractCommand for SetStatCmd {
    const INTERFACE_ID: &'static str = "chromaturm:pawn-stats/set-stat@0.2.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:pawn-stats/set-stat@0.2.0|SetStatCmd(entity:u64,stat_id:u64,value:f32)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(20);
        write_entity(&mut out, self.entity);
        write_stat_id(&mut out, self.stat_id);
        write_f32(&mut out, self.value);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut reader = ByteReader::new(bytes);
        let entity = reader.read_entity()?;
        let stat_id = reader.read_stat_id()?;
        let value = reader.read_finite_f32()?;
        reader.finish()?;
        Ok(Self {
            entity,
            stat_id,
            value,
        })
    }
}

/// Applies or updates a named modifier on `(entity, stat_id)` owned by `owner_slice`.
///
/// Effective ceiling = `(max_value + sum(modifiers.max_delta)).max(min_value)`.
/// Effective stat value = `(base_value + sum(modifiers.flat_delta)).clamp(min_value, effective_max)`.
/// - `max_delta: 0.0` (default) preserves the stat's base `max_value` ceiling.
/// - `max_delta > 0.0` raises the ceiling (e.g. enabling 30+ values on a `0..=30` baseline).
/// - `ttl_ticks: None` creates a permanent modifier until explicitly removed or `owner_slice` is unmounted.
/// - `ttl_ticks: Some(n)` expires automatically after `n` simulation ticks.
#[derive(Debug, Clone, PartialEq)]
pub struct ApplyStatModifierCmd {
    pub entity: EntityId,
    pub stat_id: StatId,
    pub modifier_id: String,
    pub flat_delta: f32,
    pub max_delta: f32,
    pub ttl_ticks: Option<u32>,
    pub owner_slice: String,
}

impl ApplyStatModifierCmd {
    /// Strongly typed constructor bound to `key` (defaults `max_delta` to `0.0`).
    pub fn new<S: StatTag>(
        entity: EntityId,
        key: StatKey<S>,
        modifier_id: impl Into<String>,
        flat_delta: f32,
        ttl_ticks: Option<u32>,
        owner_slice: impl Into<String>,
    ) -> Self {
        Self {
            entity,
            stat_id: key.id(),
            modifier_id: modifier_id.into(),
            flat_delta,
            max_delta: 0.0,
            ttl_ticks,
            owner_slice: owner_slice.into(),
        }
    }

    /// Configures an additive ceiling adjustment (`max_delta`) applied to the stat's `max_value`
    /// while this modifier is active.
    pub const fn with_max_delta(mut self, max_delta: f32) -> Self {
        self.max_delta = max_delta;
        self
    }
}

impl SliceContractCommand for ApplyStatModifierCmd {
    const INTERFACE_ID: &'static str = "chromaturm:pawn-stats/apply-stat-modifier@0.2.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:pawn-stats/apply-stat-modifier@0.2.0|ApplyStatModifierCmd(entity:u64,stat_id:u64,modifier_id:str,flat_delta:f32,max_delta:f32,ttl_ticks:opt_u32,owner_slice:str)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(36 + self.modifier_id.len() + self.owner_slice.len());
        write_entity(&mut out, self.entity);
        write_stat_id(&mut out, self.stat_id);
        write_str(&mut out, &self.modifier_id);
        write_f32(&mut out, self.flat_delta);
        write_f32(&mut out, self.max_delta);
        write_opt_u32(&mut out, self.ttl_ticks);
        write_str(&mut out, &self.owner_slice);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut reader = ByteReader::new(bytes);
        let entity = reader.read_entity()?;
        let stat_id = reader.read_stat_id()?;
        let modifier_id = reader.read_non_empty_str()?;
        let flat_delta = reader.read_finite_f32()?;
        let max_delta = reader.read_finite_f32()?;
        let ttl_ticks = reader.read_opt_u32()?;
        let owner_slice = reader.read_non_empty_str()?;
        reader.finish()?;
        Ok(Self {
            entity,
            stat_id,
            modifier_id,
            flat_delta,
            max_delta,
            ttl_ticks,
            owner_slice,
        })
    }
}

/// Removes a named modifier owned by `owner_slice` from `(entity, stat_id)`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoveStatModifierCmd {
    pub entity: EntityId,
    pub stat_id: StatId,
    pub modifier_id: String,
    pub owner_slice: String,
}

impl RemoveStatModifierCmd {
    /// Strongly typed constructor bound to `key`.
    pub fn new<S: StatTag>(
        entity: EntityId,
        key: StatKey<S>,
        modifier_id: impl Into<String>,
        owner_slice: impl Into<String>,
    ) -> Self {
        Self {
            entity,
            stat_id: key.id(),
            modifier_id: modifier_id.into(),
            owner_slice: owner_slice.into(),
        }
    }
}

impl SliceContractCommand for RemoveStatModifierCmd {
    const INTERFACE_ID: &'static str = "chromaturm:pawn-stats/remove-stat-modifier@0.2.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:pawn-stats/remove-stat-modifier@0.2.0|RemoveStatModifierCmd(entity:u64,stat_id:u64,modifier_id:str,owner_slice:str)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(24 + self.modifier_id.len() + self.owner_slice.len());
        write_entity(&mut out, self.entity);
        write_stat_id(&mut out, self.stat_id);
        write_str(&mut out, &self.modifier_id);
        write_str(&mut out, &self.owner_slice);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut reader = ByteReader::new(bytes);
        let entity = reader.read_entity()?;
        let stat_id = reader.read_stat_id()?;
        let modifier_id = reader.read_non_empty_str()?;
        let owner_slice = reader.read_non_empty_str()?;
        reader.finish()?;
        Ok(Self {
            entity,
            stat_id,
            modifier_id,
            owner_slice,
        })
    }
}
