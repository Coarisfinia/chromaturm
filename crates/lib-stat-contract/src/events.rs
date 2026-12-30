use chromaturm_slice_sdk::{CodecError, EntityId, SchemaTyped, SliceContractEvent, fnv1a_64_str};

use crate::anatomy::BodyPartId;
use crate::codec::{ByteReader, write_entity, write_f32, write_stat_id};
use crate::{MAX_SNAPSHOT_ENTRIES, StatId, StatKey, StatTag, StatThresholdKind};

// =============================================================================
// Tier 4 Contract Events (published by `slice-pawn-stats`)
// =============================================================================

/// Published on the Central Event Bus whenever a pawn's effective stat value changes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StatChangedEvent {
    pub entity: EntityId,
    pub stat_id: StatId,
    pub old_value: f32,
    pub new_value: f32,
    pub normalized: f32,
}

impl StatChangedEvent {
    /// Returns `true` if this event refers to the stat identified by `key`.
    pub const fn is<S: StatTag>(&self, key: StatKey<S>) -> bool {
        self.stat_id.as_u64() == key.id().as_u64()
    }
}

impl SliceContractEvent for StatChangedEvent {
    const INTERFACE_ID: &'static str = "chromaturm:pawn-stats/stat-changed@0.2.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:pawn-stats/stat-changed@0.2.0|StatChangedEvent(entity:u64,stat_id:u64,old:f32,new:f32,norm:f32)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(28);
        write_entity(&mut out, self.entity);
        write_stat_id(&mut out, self.stat_id);
        write_f32(&mut out, self.old_value);
        write_f32(&mut out, self.new_value);
        write_f32(&mut out, self.normalized);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut reader = ByteReader::new(bytes);
        let entity = reader.read_entity()?;
        let stat_id = reader.read_stat_id()?;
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
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StatThresholdCrossedEvent {
    pub entity: EntityId,
    pub stat_id: StatId,
    pub threshold: StatThresholdKind,
    pub value: f32,
}

impl StatThresholdCrossedEvent {
    /// Returns `true` if this event refers to the stat identified by `key`.
    pub const fn is<S: StatTag>(&self, key: StatKey<S>) -> bool {
        self.stat_id.as_u64() == key.id().as_u64()
    }
}

impl SliceContractEvent for StatThresholdCrossedEvent {
    const INTERFACE_ID: &'static str = "chromaturm:pawn-stats/stat-threshold-crossed@0.2.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:pawn-stats/stat-threshold-crossed@0.2.0|StatThresholdCrossedEvent(entity:u64,stat_id:u64,threshold:u8,value:f32)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(21);
        write_entity(&mut out, self.entity);
        write_stat_id(&mut out, self.stat_id);
        out.push(self.threshold.as_u8());
        write_f32(&mut out, self.value);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut reader = ByteReader::new(bytes);
        let entity = reader.read_entity()?;
        let stat_id = reader.read_stat_id()?;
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
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StatEntrySnapshot {
    pub stat_id: StatId,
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
    /// Looks up a stat entry by compile-time typed [`StatKey`].
    pub fn get<S: StatTag>(&self, key: StatKey<S>) -> Option<&StatEntrySnapshot> {
        self.get_by_id(key.id())
    }

    /// Looks up a stat entry by raw [`StatId`].
    pub fn get_by_id(&self, stat_id: StatId) -> Option<&StatEntrySnapshot> {
        self.entries.iter().find(|e| e.stat_id == stat_id)
    }

    /// Returns the live effective value for `key`, if registered.
    pub fn effective<S: StatTag>(&self, key: StatKey<S>) -> Option<f32> {
        self.get(key).map(|e| e.effective_value)
    }

    /// Returns the live effective durability HP for `part`, if registered.
    pub fn effective_body_part(&self, part: BodyPartId) -> Option<f32> {
        self.get_by_id(part.stat_id()).map(|e| e.effective_value)
    }

    /// Returns the live base value (before modifiers) for `key`, if registered.
    pub fn base<S: StatTag>(&self, key: StatKey<S>) -> Option<f32> {
        self.get(key).map(|e| e.base_value)
    }
}

impl SchemaTyped for StatTableSnapshot {
    const SCHEMA_NAME: &'static str = "chromaturm:lib_stat_contract/stat_table_snapshot:v2";

    fn encode(&self) -> Vec<u8> {
        let count = u32::try_from(self.entries.len()).unwrap_or(u32::MAX);
        let mut out = Vec::with_capacity(4 + self.entries.len() * 22);
        out.extend_from_slice(&count.to_le_bytes());
        for entry in &self.entries {
            write_stat_id(&mut out, entry.stat_id);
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
            let stat_id = reader.read_stat_id()?;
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
