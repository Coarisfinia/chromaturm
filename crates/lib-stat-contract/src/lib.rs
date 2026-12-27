//! Pure shared Tier 3 / Tier 4 contract library for Chromaturm's abstract pawn stats ledger.
//!
//! Completely domain-agnostic by design: knows nothing about specific stat names or categories.
//! Supports arbitrary numeric stats with optional free-form grouping `tags`, base values,
//! optional threshold crossings, and named/TTL modifiers.

use chromaturm_slice_sdk::{
    CodecError, EntityId, SchemaTyped, SliceContractCommand, SliceContractEvent, TypedKey,
    fnv1a_64_str,
};

/// Canonical Tier 3 `TypedStore` namespace owned by `slice-pawn-stats`.
pub const PAWN_STATS_NAMESPACE: &str = "slice_pawn_stats";

/// Maximum UTF-8 byte length permitted for stat/modifier/slice/tag identifiers on the wire.
pub const MAX_IDENTIFIER_LEN: usize = 1024;

/// Maximum number of free-form tags permitted on a single [`StatDefinition`].
pub const MAX_STAT_TAGS: usize = 64;

/// Maximum number of stat entries permitted in a single [`StatTableSnapshot`].
pub const MAX_SNAPSHOT_ENTRIES: usize = 4096;

/// Returns the Tier 3 read-only [`TypedKey`] publishing `entity`'s live [`StatTableSnapshot`].
///
/// Generational [`EntityId`]s have `generation >= 1` in the upper 32 bits, so `entity.to_u64()`
/// never collides with low reserved summary keys.
pub const fn entity_stat_snapshot_key(entity: EntityId) -> TypedKey<StatTableSnapshot> {
    TypedKey::new(PAWN_STATS_NAMESPACE, entity.to_u64())
}

/// Threshold transition emitted when a stat's effective value crosses a configured boundary.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u8)]
pub enum StatThresholdKind {
    Low = 0,
    Critical = 1,
    High = 2,
    Recovered = 3,
}

impl StatThresholdKind {
    pub const fn as_u8(self) -> u8 {
        self as u8
    }

    pub const fn from_u8(raw: u8) -> Result<Self, CodecError> {
        match raw {
            0 => Ok(Self::Low),
            1 => Ok(Self::Critical),
            2 => Ok(Self::High),
            3 => Ok(Self::Recovered),
            _ => Err(CodecError::InvalidValue(
                "unknown StatThresholdKind discriminant",
            )),
        }
    }
}

/// Purely abstract, domain-agnostic schema for a single pawn stat registered with `slice-pawn-stats`.
#[derive(Debug, Clone, PartialEq)]
pub struct StatDefinition {
    pub stat_id: String,
    pub display_name: String,
    pub min_value: f32,
    pub max_value: f32,
    pub default_value: f32,
    /// Signed per-tick base drain rate clamped to `[min_value, max_value]`:
    /// positive drains toward `min_value`, negative regenerates toward `max_value`, `0.0` is static.
    pub decay_per_tick: f32,
    pub low_threshold: Option<f32>,
    pub critical_threshold: Option<f32>,
    pub high_threshold: Option<f32>,
    pub owner_slice: String,
    /// Optional free-form tags (e.g. for UI grouping or filtering); `slice-pawn-stats` assigns no semantics to them.
    pub tags: Vec<String>,
}

impl StatDefinition {
    /// Validates invariants required for safe deterministic simulation.
    pub fn validate(&self) -> Result<(), CodecError> {
        if self.stat_id.is_empty() || self.stat_id.len() > MAX_IDENTIFIER_LEN {
            return Err(CodecError::InvalidValue(
                "StatDefinition stat_id must be non-empty and within length bounds",
            ));
        }
        if self.display_name.len() > MAX_IDENTIFIER_LEN {
            return Err(CodecError::InvalidValue(
                "StatDefinition display_name exceeds length bounds",
            ));
        }
        if self.owner_slice.is_empty() || self.owner_slice.len() > MAX_IDENTIFIER_LEN {
            return Err(CodecError::InvalidValue(
                "StatDefinition owner_slice must be non-empty and within length bounds",
            ));
        }
        if self.tags.len() > MAX_STAT_TAGS {
            return Err(CodecError::InvalidValue(
                "StatDefinition tags count exceeds maximum",
            ));
        }
        if self
            .tags
            .iter()
            .any(|t| t.is_empty() || t.len() > MAX_IDENTIFIER_LEN)
        {
            return Err(CodecError::InvalidValue(
                "StatDefinition tags must be non-empty and within length bounds",
            ));
        }
        if !self.min_value.is_finite()
            || !self.max_value.is_finite()
            || !self.default_value.is_finite()
            || !self.decay_per_tick.is_finite()
        {
            return Err(CodecError::InvalidValue(
                "StatDefinition numeric bounds/defaults/decay must be finite",
            ));
        }
        if self.min_value > self.max_value {
            return Err(CodecError::InvalidValue(
                "StatDefinition min_value must be <= max_value",
            ));
        }
        if self.low_threshold.is_some_and(|v| !v.is_finite())
            || self.critical_threshold.is_some_and(|v| !v.is_finite())
            || self.high_threshold.is_some_and(|v| !v.is_finite())
        {
            return Err(CodecError::InvalidValue(
                "StatDefinition thresholds must be finite when set",
            ));
        }
        Ok(())
    }

    /// Clamps `value` to `[self.min_value, self.max_value]`.
    pub fn clamp(&self, value: f32) -> f32 {
        value.clamp(self.min_value, self.max_value)
    }

    /// Normalizes `value` into `[0.0, 1.0]` relative to `[min_value, max_value]`.
    pub fn normalize(&self, value: f32) -> f32 {
        let span = self.max_value - self.min_value;
        if span <= f32::EPSILON {
            if value >= self.max_value { 1.0 } else { 0.0 }
        } else {
            ((value - self.min_value) / span).clamp(0.0, 1.0)
        }
    }

    /// Encodes this definition into canonical wire bytes.
    pub fn encode_bytes(&self, out: &mut Vec<u8>) {
        write_str(out, &self.stat_id);
        write_str(out, &self.display_name);
        write_f32(out, self.min_value);
        write_f32(out, self.max_value);
        write_f32(out, self.default_value);
        write_f32(out, self.decay_per_tick);
        write_opt_f32(out, self.low_threshold);
        write_opt_f32(out, self.critical_threshold);
        write_opt_f32(out, self.high_threshold);
        write_str(out, &self.owner_slice);
        let tag_count = u32::try_from(self.tags.len()).unwrap_or(u32::MAX);
        out.extend_from_slice(&tag_count.to_le_bytes());
        for tag in &self.tags {
            write_str(out, tag);
        }
    }

    /// Decodes a `StatDefinition` from a [`ByteReader`].
    pub fn decode_from(reader: &mut ByteReader<'_>) -> Result<Self, CodecError> {
        let stat_id = reader.read_str()?;
        let display_name = reader.read_str()?;
        let min_value = reader.read_finite_f32()?;
        let max_value = reader.read_finite_f32()?;
        let default_value = reader.read_finite_f32()?;
        let decay_per_tick = reader.read_finite_f32()?;
        let low_threshold = reader.read_opt_finite_f32()?;
        let critical_threshold = reader.read_opt_finite_f32()?;
        let high_threshold = reader.read_opt_finite_f32()?;
        let owner_slice = reader.read_str()?;
        let tag_count = reader.read_u32()? as usize;
        if tag_count > MAX_STAT_TAGS {
            return Err(CodecError::InvalidValue(
                "StatDefinition tags count exceeds maximum",
            ));
        }
        let mut tags = Vec::with_capacity(tag_count);
        for _ in 0..tag_count {
            tags.push(reader.read_non_empty_str()?);
        }
        let def = Self {
            stat_id,
            display_name,
            min_value,
            max_value,
            default_value,
            decay_per_tick,
            low_threshold,
            critical_threshold,
            high_threshold,
            owner_slice,
            tags,
        };
        def.validate()?;
        Ok(def)
    }
}

// =============================================================================
// Tier 4 Contract Commands (handled by `slice-pawn-stats`)
// =============================================================================

/// Registers (or updates) a stat definition in `slice-pawn-stats`.
#[derive(Debug, Clone, PartialEq)]
pub struct RegisterStatCmd(pub StatDefinition);

impl SliceContractCommand for RegisterStatCmd {
    const INTERFACE_ID: &'static str = "chromaturm:pawn-stats/register-stat@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:pawn-stats/register-stat@0.1.0|RegisterStatCmd(StatDefinition:v2)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(64);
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
    pub stat_id: String,
    pub owner_slice: String,
}

impl SliceContractCommand for UnregisterStatCmd {
    const INTERFACE_ID: &'static str = "chromaturm:pawn-stats/unregister-stat@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:pawn-stats/unregister-stat@0.1.0|UnregisterStatCmd(stat_id:str,owner_slice:str)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(8 + self.stat_id.len() + self.owner_slice.len());
        write_str(&mut out, &self.stat_id);
        write_str(&mut out, &self.owner_slice);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut reader = ByteReader::new(bytes);
        let stat_id = reader.read_non_empty_str()?;
        let owner_slice = reader.read_non_empty_str()?;
        reader.finish()?;
        Ok(Self {
            stat_id,
            owner_slice,
        })
    }
}

/// Adjusts an entity's base value for `stat_id` by `delta` (clamped to `[min_value, max_value]`).
#[derive(Debug, Clone, PartialEq)]
pub struct ModifyStatCmd {
    pub entity: EntityId,
    pub stat_id: String,
    pub delta: f32,
}

impl SliceContractCommand for ModifyStatCmd {
    const INTERFACE_ID: &'static str = "chromaturm:pawn-stats/modify-stat@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:pawn-stats/modify-stat@0.1.0|ModifyStatCmd(entity:u64,stat_id:str,delta:f32)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(16 + self.stat_id.len());
        write_entity(&mut out, self.entity);
        write_str(&mut out, &self.stat_id);
        write_f32(&mut out, self.delta);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut reader = ByteReader::new(bytes);
        let entity = reader.read_entity()?;
        let stat_id = reader.read_non_empty_str()?;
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
#[derive(Debug, Clone, PartialEq)]
pub struct SetStatCmd {
    pub entity: EntityId,
    pub stat_id: String,
    pub value: f32,
}

impl SliceContractCommand for SetStatCmd {
    const INTERFACE_ID: &'static str = "chromaturm:pawn-stats/set-stat@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:pawn-stats/set-stat@0.1.0|SetStatCmd(entity:u64,stat_id:str,value:f32)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(16 + self.stat_id.len());
        write_entity(&mut out, self.entity);
        write_str(&mut out, &self.stat_id);
        write_f32(&mut out, self.value);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut reader = ByteReader::new(bytes);
        let entity = reader.read_entity()?;
        let stat_id = reader.read_non_empty_str()?;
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
/// Effective stat value = `(base_value + sum(modifiers.flat_delta)).clamp(min_value, max_value)`.
/// - `ttl_ticks: None` creates a permanent modifier until explicitly removed or `owner_slice` is unmounted.
/// - `ttl_ticks: Some(n)` expires automatically after `n` simulation ticks.
#[derive(Debug, Clone, PartialEq)]
pub struct ApplyStatModifierCmd {
    pub entity: EntityId,
    pub stat_id: String,
    pub modifier_id: String,
    pub flat_delta: f32,
    pub ttl_ticks: Option<u32>,
    pub owner_slice: String,
}

impl SliceContractCommand for ApplyStatModifierCmd {
    const INTERFACE_ID: &'static str = "chromaturm:pawn-stats/apply-stat-modifier@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:pawn-stats/apply-stat-modifier@0.1.0|ApplyStatModifierCmd(entity:u64,stat_id:str,modifier_id:str,flat_delta:f32,ttl_ticks:opt_u32,owner_slice:str)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(
            24 + self.stat_id.len() + self.modifier_id.len() + self.owner_slice.len(),
        );
        write_entity(&mut out, self.entity);
        write_str(&mut out, &self.stat_id);
        write_str(&mut out, &self.modifier_id);
        write_f32(&mut out, self.flat_delta);
        write_opt_u32(&mut out, self.ttl_ticks);
        write_str(&mut out, &self.owner_slice);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut reader = ByteReader::new(bytes);
        let entity = reader.read_entity()?;
        let stat_id = reader.read_non_empty_str()?;
        let modifier_id = reader.read_non_empty_str()?;
        let flat_delta = reader.read_finite_f32()?;
        let ttl_ticks = reader.read_opt_u32()?;
        let owner_slice = reader.read_non_empty_str()?;
        reader.finish()?;
        Ok(Self {
            entity,
            stat_id,
            modifier_id,
            flat_delta,
            ttl_ticks,
            owner_slice,
        })
    }
}

/// Removes a named modifier owned by `owner_slice` from `(entity, stat_id)`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoveStatModifierCmd {
    pub entity: EntityId,
    pub stat_id: String,
    pub modifier_id: String,
    pub owner_slice: String,
}

impl SliceContractCommand for RemoveStatModifierCmd {
    const INTERFACE_ID: &'static str = "chromaturm:pawn-stats/remove-stat-modifier@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:pawn-stats/remove-stat-modifier@0.1.0|RemoveStatModifierCmd(entity:u64,stat_id:str,modifier_id:str,owner_slice:str)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(
            20 + self.stat_id.len() + self.modifier_id.len() + self.owner_slice.len(),
        );
        write_entity(&mut out, self.entity);
        write_str(&mut out, &self.stat_id);
        write_str(&mut out, &self.modifier_id);
        write_str(&mut out, &self.owner_slice);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut reader = ByteReader::new(bytes);
        let entity = reader.read_entity()?;
        let stat_id = reader.read_non_empty_str()?;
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

// =============================================================================
// Tier 4 Contract Events (published by `slice-pawn-stats`)
// =============================================================================

/// Published on the Central Event Bus whenever a pawn's effective stat value changes.
#[derive(Debug, Clone, PartialEq)]
pub struct StatChangedEvent {
    pub entity: EntityId,
    pub stat_id: String,
    pub old_value: f32,
    pub new_value: f32,
    pub normalized: f32,
}

impl SliceContractEvent for StatChangedEvent {
    const INTERFACE_ID: &'static str = "chromaturm:pawn-stats/stat-changed@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:pawn-stats/stat-changed@0.1.0|StatChangedEvent(entity:u64,stat_id:str,old:f32,new:f32,norm:f32)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(24 + self.stat_id.len());
        write_entity(&mut out, self.entity);
        write_str(&mut out, &self.stat_id);
        write_f32(&mut out, self.old_value);
        write_f32(&mut out, self.new_value);
        write_f32(&mut out, self.normalized);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut reader = ByteReader::new(bytes);
        let entity = reader.read_entity()?;
        let stat_id = reader.read_non_empty_str()?;
        let old_value = reader.read_finite_f32()?;
        let new_value = reader.read_finite_f32()?;
        let normalized = reader.read_finite_f32()?;
        reader.finish()?;
        Ok(Self {
            entity,
            stat_id,
            old_value,
            new_value,
            normalized,
        })
    }
}

/// Published on the Central Event Bus when a pawn's effective stat value crosses a threshold.
#[derive(Debug, Clone, PartialEq)]
pub struct StatThresholdCrossedEvent {
    pub entity: EntityId,
    pub stat_id: String,
    pub threshold: StatThresholdKind,
    pub value: f32,
}

impl SliceContractEvent for StatThresholdCrossedEvent {
    const INTERFACE_ID: &'static str = "chromaturm:pawn-stats/stat-threshold-crossed@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:pawn-stats/stat-threshold-crossed@0.1.0|StatThresholdCrossedEvent(entity:u64,stat_id:str,threshold:u8,value:f32)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(17 + self.stat_id.len());
        write_entity(&mut out, self.entity);
        write_str(&mut out, &self.stat_id);
        out.push(self.threshold.as_u8());
        write_f32(&mut out, self.value);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut reader = ByteReader::new(bytes);
        let entity = reader.read_entity()?;
        let stat_id = reader.read_non_empty_str()?;
        let threshold = StatThresholdKind::from_u8(reader.read_u8()?)?;
        let value = reader.read_finite_f32()?;
        reader.finish()?;
        Ok(Self {
            entity,
            stat_id,
            threshold,
            value,
        })
    }
}

// =============================================================================
// Tier 3 TypedStore Read-Only Snapshot
// =============================================================================

/// Single stat entry published in an entity's read-only [`StatTableSnapshot`].
#[derive(Debug, Clone, PartialEq)]
pub struct StatEntrySnapshot {
    pub stat_id: String,
    pub base_value: f32,
    pub effective_value: f32,
    pub normalized: f32,
    pub active_modifier_count: u16,
}

/// Read-only snapshot of all live stats on one pawn, published under [`entity_stat_snapshot_key`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct StatTableSnapshot {
    pub entries: Vec<StatEntrySnapshot>,
}

impl StatTableSnapshot {
    /// Looks up a stat entry by `stat_id`.
    pub fn get(&self, stat_id: &str) -> Option<&StatEntrySnapshot> {
        self.entries.iter().find(|e| e.stat_id == stat_id)
    }

    /// Returns the live effective value of `stat_id`, if registered.
    pub fn value(&self, stat_id: &str) -> Option<f32> {
        self.get(stat_id).map(|e| e.effective_value)
    }

    /// Returns the live base value (before modifiers) of `stat_id`, if registered.
    pub fn base_value(&self, stat_id: &str) -> Option<f32> {
        self.get(stat_id).map(|e| e.base_value)
    }
}

impl SchemaTyped for StatTableSnapshot {
    const SCHEMA_NAME: &'static str = "chromaturm:lib_stat_contract/stat_table_snapshot:v1";

    fn encode(&self) -> Vec<u8> {
        let count = u32::try_from(self.entries.len()).unwrap_or(u32::MAX);
        let mut out = Vec::with_capacity(4 + self.entries.len() * 24);
        out.extend_from_slice(&count.to_le_bytes());
        for entry in &self.entries {
            write_str(&mut out, &entry.stat_id);
            write_f32(&mut out, entry.base_value);
            write_f32(&mut out, entry.effective_value);
            write_f32(&mut out, entry.normalized);
            out.extend_from_slice(&entry.active_modifier_count.to_le_bytes());
        }
        out
    }

    fn decode(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut reader = ByteReader::new(bytes);
        let count = reader.read_u32()? as usize;
        if count > MAX_SNAPSHOT_ENTRIES {
            return Err(CodecError::InvalidValue(
                "StatTableSnapshot entry count exceeds limit",
            ));
        }
        let mut entries = Vec::with_capacity(count);
        for _ in 0..count {
            let stat_id = reader.read_non_empty_str()?;
            let base_value = reader.read_finite_f32()?;
            let effective_value = reader.read_finite_f32()?;
            let normalized = reader.read_finite_f32()?;
            let active_modifier_count = reader.read_u16()?;
            entries.push(StatEntrySnapshot {
                stat_id,
                base_value,
                effective_value,
                normalized,
                active_modifier_count,
            });
        }
        reader.finish()?;
        Ok(Self { entries })
    }
}

// =============================================================================
// Bounds-checked wire codec helpers
// =============================================================================

fn write_entity(out: &mut Vec<u8>, entity: EntityId) {
    out.extend_from_slice(&entity.to_u64().to_le_bytes());
}

fn write_f32(out: &mut Vec<u8>, value: f32) {
    out.extend_from_slice(&value.to_le_bytes());
}

fn write_opt_f32(out: &mut Vec<u8>, value: Option<f32>) {
    match value {
        Some(v) => {
            out.push(1);
            write_f32(out, v);
        }
        None => out.push(0),
    }
}

fn write_opt_u32(out: &mut Vec<u8>, value: Option<u32>) {
    match value {
        Some(v) => {
            out.push(1);
            out.extend_from_slice(&v.to_le_bytes());
        }
        None => out.push(0),
    }
}

fn write_str(out: &mut Vec<u8>, s: &str) {
    let len = u32::try_from(s.len()).unwrap_or(u32::MAX);
    out.extend_from_slice(&len.to_le_bytes());
    out.extend_from_slice(s.as_bytes());
}

/// Bounds-checked sequential wire reader shared across contract types and snapshots.
#[derive(Debug)]
pub struct ByteReader<'a> {
    bytes: &'a [u8],
    offset: usize,
}

impl<'a> ByteReader<'a> {
    pub const fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, offset: 0 }
    }

    pub fn read_slice(&mut self, len: usize) -> Result<&'a [u8], CodecError> {
        let end = self
            .offset
            .checked_add(len)
            .ok_or(CodecError::UnexpectedEof)?;
        if end > self.bytes.len() {
            return Err(CodecError::UnexpectedEof);
        }
        let slice = &self.bytes[self.offset..end];
        self.offset = end;
        Ok(slice)
    }

    pub fn read_u8(&mut self) -> Result<u8, CodecError> {
        Ok(self.read_slice(1)?[0])
    }

    pub fn read_u16(&mut self) -> Result<u16, CodecError> {
        let b = self.read_slice(2)?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }

    pub fn read_u32(&mut self) -> Result<u32, CodecError> {
        let b = self.read_slice(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    pub fn read_u64(&mut self) -> Result<u64, CodecError> {
        let b = self.read_slice(8)?;
        Ok(u64::from_le_bytes([
            b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7],
        ]))
    }

    pub fn read_entity(&mut self) -> Result<EntityId, CodecError> {
        Ok(EntityId::from_u64(self.read_u64()?))
    }

    pub fn read_finite_f32(&mut self) -> Result<f32, CodecError> {
        let b = self.read_slice(4)?;
        let v = f32::from_le_bytes([b[0], b[1], b[2], b[3]]);
        if !v.is_finite() {
            return Err(CodecError::InvalidValue("float must be finite"));
        }
        Ok(v)
    }

    pub fn read_opt_finite_f32(&mut self) -> Result<Option<f32>, CodecError> {
        match self.read_u8()? {
            0 => Ok(None),
            1 => Ok(Some(self.read_finite_f32()?)),
            _ => Err(CodecError::InvalidValue("Option tag must be 0 or 1")),
        }
    }

    pub fn read_opt_u32(&mut self) -> Result<Option<u32>, CodecError> {
        match self.read_u8()? {
            0 => Ok(None),
            1 => Ok(Some(self.read_u32()?)),
            _ => Err(CodecError::InvalidValue("Option tag must be 0 or 1")),
        }
    }

    pub fn read_str(&mut self) -> Result<String, CodecError> {
        let len = self.read_u32()? as usize;
        if len > MAX_IDENTIFIER_LEN {
            return Err(CodecError::InvalidValue("string exceeds maximum length"));
        }
        let raw = self.read_slice(len)?;
        std::str::from_utf8(raw)
            .map(ToOwned::to_owned)
            .map_err(|_| CodecError::InvalidUtf8)
    }

    pub fn read_non_empty_str(&mut self) -> Result<String, CodecError> {
        let s = self.read_str()?;
        if s.is_empty() {
            return Err(CodecError::InvalidValue("identifier must not be empty"));
        }
        Ok(s)
    }

    pub fn finish(&self) -> Result<(), CodecError> {
        if self.offset != self.bytes.len() {
            return Err(CodecError::TrailingBytes);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chromaturm_slice_sdk::ContractError;

    fn sample_def() -> StatDefinition {
        StatDefinition {
            stat_id: "stat_alpha".into(),
            display_name: "Alpha Metric".into(),
            min_value: 1.0,
            max_value: 20.0,
            default_value: 10.0,
            decay_per_tick: 0.0,
            low_threshold: None,
            critical_threshold: None,
            high_threshold: Some(18.0),
            owner_slice: "slice-alpha".into(),
            tags: vec!["ui:primary".into(), "combat".into()],
        }
    }

    #[test]
    fn register_and_unregister_stat_cmd_roundtrip_and_bounds() {
        let cmd = RegisterStatCmd(sample_def());
        let env = cmd.to_envelope();
        assert_eq!(env.decode::<RegisterStatCmd>().unwrap(), cmd);

        // Truncated & trailing bytes rejected.
        let mut bytes = cmd.encode_contract();
        assert_eq!(
            RegisterStatCmd::decode_contract(&bytes[..bytes.len() - 1]),
            Err(CodecError::UnexpectedEof)
        );
        bytes.push(0xAA);
        assert_eq!(
            RegisterStatCmd::decode_contract(&bytes),
            Err(CodecError::TrailingBytes)
        );

        // Invalid min > max rejected.
        let mut bad = sample_def();
        bad.min_value = 30.0;
        let bad_bytes = RegisterStatCmd(bad).encode_contract();
        assert!(matches!(
            RegisterStatCmd::decode_contract(&bad_bytes),
            Err(CodecError::InvalidValue(_))
        ));

        let unreg = UnregisterStatCmd {
            stat_id: "stat_alpha".into(),
            owner_slice: "slice-alpha".into(),
        };
        let env = unreg.to_envelope();
        assert_eq!(env.decode::<UnregisterStatCmd>().unwrap(), unreg);
        let mut u_bytes = unreg.encode_contract();
        u_bytes.push(1);
        assert_eq!(
            UnregisterStatCmd::decode_contract(&u_bytes),
            Err(CodecError::TrailingBytes)
        );
    }

    #[test]
    fn modify_set_and_modifier_commands_roundtrip_and_reject_corrupt() {
        let entity = EntityId::new(9, 3);

        let modify = ModifyStatCmd {
            entity,
            stat_id: "stat_alpha".into(),
            delta: -12.5,
        };
        assert_eq!(
            modify.to_envelope().decode::<ModifyStatCmd>().unwrap(),
            modify
        );
        let nan_bytes = ModifyStatCmd {
            entity,
            stat_id: "stat_alpha".into(),
            delta: f32::NAN,
        }
        .encode_contract();
        assert!(matches!(
            ModifyStatCmd::decode_contract(&nan_bytes),
            Err(CodecError::InvalidValue(_))
        ));

        let set = SetStatCmd {
            entity,
            stat_id: "stat_beta".into(),
            value: 14.0,
        };
        assert_eq!(set.to_envelope().decode::<SetStatCmd>().unwrap(), set);

        let apply_temp = ApplyStatModifierCmd {
            entity,
            stat_id: "stat_beta".into(),
            modifier_id: "boost_temp".into(),
            flat_delta: 4.0,
            ttl_ticks: Some(15),
            owner_slice: "slice-boost".into(),
        };
        assert_eq!(
            apply_temp
                .to_envelope()
                .decode::<ApplyStatModifierCmd>()
                .unwrap(),
            apply_temp
        );

        let apply_perm = ApplyStatModifierCmd {
            entity,
            stat_id: "stat_alpha".into(),
            modifier_id: "implant_perm".into(),
            flat_delta: 5.0,
            ttl_ticks: None,
            owner_slice: "slice-implant".into(),
        };
        assert_eq!(
            apply_perm
                .to_envelope()
                .decode::<ApplyStatModifierCmd>()
                .unwrap(),
            apply_perm
        );

        let remove = RemoveStatModifierCmd {
            entity,
            stat_id: "stat_alpha".into(),
            modifier_id: "implant_perm".into(),
            owner_slice: "slice-implant".into(),
        };
        assert_eq!(
            remove
                .to_envelope()
                .decode::<RemoveStatModifierCmd>()
                .unwrap(),
            remove
        );
    }

    #[test]
    fn stat_events_and_table_snapshot_roundtrip_and_schema_isolation() {
        let entity = EntityId::new(2, 5);

        let changed = StatChangedEvent {
            entity,
            stat_id: "stat_beta".into(),
            old_value: 30.6,
            new_value: 30.0,
            normalized: 0.30,
        };
        let env = changed.to_envelope();
        assert_eq!(env.decode::<StatChangedEvent>().unwrap(), changed);
        let mut tampered = env;
        tampered.schema_hash ^= 1;
        assert!(matches!(
            tampered.decode::<StatChangedEvent>(),
            Err(ContractError::SchemaMismatch { .. })
        ));

        let crossed = StatThresholdCrossedEvent {
            entity,
            stat_id: "stat_beta".into(),
            threshold: StatThresholdKind::Low,
            value: 30.0,
        };
        assert_eq!(
            crossed
                .to_envelope()
                .decode::<StatThresholdCrossedEvent>()
                .unwrap(),
            crossed
        );

        let snap = StatTableSnapshot {
            entries: vec![
                StatEntrySnapshot {
                    stat_id: "stat_alpha".into(),
                    base_value: 10.0,
                    effective_value: 14.0,
                    normalized: 13.0 / 19.0,
                    active_modifier_count: 1,
                },
                StatEntrySnapshot {
                    stat_id: "stat_beta".into(),
                    base_value: 75.0,
                    effective_value: 75.0,
                    normalized: 0.75,
                    active_modifier_count: 0,
                },
            ],
        };
        let encoded = snap.encode();
        let decoded = StatTableSnapshot::decode(&encoded).unwrap();
        assert_eq!(decoded, snap);
        assert_eq!(decoded.value("stat_alpha"), Some(14.0));
        assert_eq!(decoded.base_value("stat_alpha"), Some(10.0));
        assert_eq!(decoded.value("missing"), None);

        let key = entity_stat_snapshot_key(entity);
        assert_eq!(key.namespace, PAWN_STATS_NAMESPACE);
        assert_eq!(key.id, entity.to_u64());
        assert_eq!(key.schema_hash, StatTableSnapshot::SCHEMA_HASH);
    }

    #[test]
    fn stat_definition_clamp_and_normalize() {
        let def = sample_def();
        assert_eq!(def.clamp(-5.0), 1.0);
        assert_eq!(def.clamp(99.0), 20.0);
        assert!((def.normalize(1.0) - 0.0).abs() < 1e-6);
        assert!((def.normalize(20.0) - 1.0).abs() < 1e-6);
        assert!((def.normalize(10.5) - 0.5).abs() < 1e-6);
    }
}
