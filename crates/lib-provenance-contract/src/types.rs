//! Core provenance lineage, jury-rigging records, and Tier 3 `TypedStore` snapshot types.

use chromaturm_slice_sdk::{CodecError, EntityId, SchemaTyped, TypedKey, fnv1a_64_str};
use lib_stat_contract::BodyPartId;

use crate::codec::{
    ByteReader, MAX_VEC_LEN, write_entity, write_f32, write_opt_body_part, write_opt_entity,
    write_str,
};
use crate::naming::{EntityArchetype, format_cyberpunk_day};

/// Canonical Tier 3 `TypedStore` namespace owned by `slice-provenance`.
pub const PROVENANCE_NAMESPACE: &str = "slice_provenance";

/// Maximum provenance history entries retained per entity (ring-safe bounded growth).
pub const MAX_PROVENANCE_ENTRIES_PER_ENTITY: usize = 32;

/// Global summary snapshot key published by `slice-provenance` for HUD & telemetry consumers.
pub const PROVENANCE_SUMMARY_KEY: TypedKey<ProvenanceSummarySnapshot> =
    TypedKey::new(PROVENANCE_NAMESPACE, 1);

/// Per-entity provenance snapshot key (`TypedStore` namespace `slice_provenance`).
pub const fn entity_provenance_key(entity: EntityId) -> TypedKey<EntityProvenanceSnapshot> {
    TypedKey::new(
        PROVENANCE_NAMESPACE,
        entity.to_u64() ^ 0x5052_4F56_0000_0000,
    )
}

/// Structured category for a single [`ProvenanceEntry`] in an entity's lineage.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
#[repr(u8)]
pub enum ProvenanceEventKind {
    #[default]
    Manufactured = 0,
    PickedUp = 1,
    Repaired = 2,
    Removed = 3,
    Damaged = 4,
    Shot = 5,
    Salvaged = 6,
    Reinstalled = 7,
    JuryRigged = 8,
    Custom = 9,
}

impl ProvenanceEventKind {
    pub const fn as_u8(self) -> u8 {
        self as u8
    }

    pub const fn from_u8(raw: u8) -> Result<Self, CodecError> {
        match raw {
            0 => Ok(Self::Manufactured),
            1 => Ok(Self::PickedUp),
            2 => Ok(Self::Repaired),
            3 => Ok(Self::Removed),
            4 => Ok(Self::Damaged),
            5 => Ok(Self::Shot),
            6 => Ok(Self::Salvaged),
            7 => Ok(Self::Reinstalled),
            8 => Ok(Self::JuryRigged),
            9 => Ok(Self::Custom),
            _ => Err(CodecError::InvalidValue("unknown ProvenanceEventKind")),
        }
    }

    pub const fn tag_label(self) -> &'static str {
        match self {
            Self::Manufactured => "MFR",
            Self::PickedUp => "PICKUP",
            Self::Repaired => "REPAIR",
            Self::Removed => "REMOVE",
            Self::Damaged => "DMG",
            Self::Shot => "SHOT",
            Self::Salvaged => "SALVAGE",
            Self::Reinstalled => "INSTALL",
            Self::JuryRigged => "JURY-RIG",
            Self::Custom => "EVENT",
        }
    }
}

/// One structured, actor-despawn-safe provenance history entry.
///
/// Stores BOTH `actor_id: Option<EntityId>` and the cached `actor_display_name: String`
/// so historical entries remain 100% readable even after the actor is destroyed or scrapped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProvenanceEntry {
    pub tick: u64,
    pub kind: ProvenanceEventKind,
    pub actor_id: Option<EntityId>,
    pub actor_display_name: String,
    pub target_part: Option<BodyPartId>,
    pub detail: String,
}

impl ProvenanceEntry {
    /// Renders this entry into a natural cyberpunk chronicle line with its tick-derived day,
    /// e.g. `"Fibblecorp Security Drone Herbert shot this arm on day 3z5"`.
    pub fn format_line(&self) -> String {
        if self.detail.contains(" on day ") {
            return self.detail.clone();
        }
        let day = format_cyberpunk_day(self.tick);
        let prepend_actor = !self.actor_display_name.is_empty()
            && !self.detail.starts_with(&self.actor_display_name)
            && matches!(
                self.kind,
                ProvenanceEventKind::Shot
                    | ProvenanceEventKind::Damaged
                    | ProvenanceEventKind::Repaired
                    | ProvenanceEventKind::PickedUp
                    | ProvenanceEventKind::Removed
                    | ProvenanceEventKind::Reinstalled
                    | ProvenanceEventKind::Manufactured
            );
        if prepend_actor {
            format!("{} {} on {day}", self.actor_display_name, self.detail)
        } else {
            format!("{} on {day}", self.detail)
        }
    }

    pub fn encode_into(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&self.tick.to_le_bytes());
        out.push(self.kind.as_u8());
        write_opt_entity(out, self.actor_id);
        write_str(out, &self.actor_display_name);
        write_opt_body_part(out, self.target_part);
        write_str(out, &self.detail);
    }

    pub fn decode_from(r: &mut ByteReader<'_>) -> Result<Self, CodecError> {
        let tick = r.read_u64()?;
        let kind = ProvenanceEventKind::from_u8(r.read_u8()?)?;
        let actor_id = r.read_opt_entity()?;
        let actor_display_name = r.read_str()?;
        let target_part = r.read_opt_body_part()?;
        let detail = r.read_str()?;
        Ok(Self {
            tick,
            kind,
            actor_id,
            actor_display_name,
            target_part,
            detail,
        })
    }
}

/// Active field jury-rigging installation record on a pawn's anatomical socket.
#[derive(Debug, Clone, PartialEq)]
pub struct JuryRigRecord {
    pub pawn: EntityId,
    pub part: BodyPartId,
    pub salvage_entity: EntityId,
    pub salvage_name: String,
    pub installed_tick: u64,
    pub restored_hp: f32,
    pub stability_penalty: f32,
}

impl JuryRigRecord {
    pub fn encode_into(&self, out: &mut Vec<u8>) {
        write_entity(out, self.pawn);
        out.push(self.part.as_u8());
        write_entity(out, self.salvage_entity);
        write_str(out, &self.salvage_name);
        out.extend_from_slice(&self.installed_tick.to_le_bytes());
        write_f32(out, self.restored_hp);
        write_f32(out, self.stability_penalty);
    }

    pub fn decode_from(r: &mut ByteReader<'_>) -> Result<Self, CodecError> {
        let pawn = r.read_entity()?;
        let part = r.read_body_part()?;
        let salvage_entity = r.read_entity()?;
        let salvage_name = r.read_str()?;
        let installed_tick = r.read_u64()?;
        let restored_hp = r.read_finite_f32()?;
        let stability_penalty = r.read_finite_f32()?;
        Ok(Self {
            pawn,
            part,
            salvage_entity,
            salvage_name,
            installed_tick,
            restored_hp,
            stability_penalty,
        })
    }
}

/// Per-entity Tier 3 read-only provenance & jury-rig snapshot.
#[derive(Debug, Clone, PartialEq)]
pub struct EntityProvenanceSnapshot {
    pub entity: EntityId,
    pub display_name: String,
    pub archetype: EntityArchetype,
    pub total_recorded: u32,
    pub entries: Vec<ProvenanceEntry>,
    pub jury_rigged_parts: Vec<JuryRigRecord>,
}

impl SchemaTyped for EntityProvenanceSnapshot {
    const SCHEMA_NAME: &'static str = "chromaturm:provenance/entity-snapshot@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:provenance/entity-snapshot@0.1.0|entity,name,arch,total,entries,rigs",
    );

    fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(64 + self.entries.len() * 48);
        write_entity(&mut out, self.entity);
        write_str(&mut out, &self.display_name);
        out.push(self.archetype.as_u8());
        out.extend_from_slice(&self.total_recorded.to_le_bytes());
        let entry_len = u32::try_from(self.entries.len().min(MAX_VEC_LEN)).unwrap_or(0);
        out.extend_from_slice(&entry_len.to_le_bytes());
        for entry in self.entries.iter().take(MAX_VEC_LEN) {
            entry.encode_into(&mut out);
        }
        let rig_len = u32::try_from(self.jury_rigged_parts.len().min(MAX_VEC_LEN)).unwrap_or(0);
        out.extend_from_slice(&rig_len.to_le_bytes());
        for rig in self.jury_rigged_parts.iter().take(MAX_VEC_LEN) {
            rig.encode_into(&mut out);
        }
        out
    }

    fn decode(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let entity = r.read_entity()?;
        let display_name = r.read_str()?;
        let archetype = EntityArchetype::from_u8(r.read_u8()?)?;
        let total_recorded = r.read_u32()?;
        let entry_len = r.read_len(MAX_VEC_LEN)?;
        let mut entries = Vec::with_capacity(entry_len);
        for _ in 0..entry_len {
            entries.push(ProvenanceEntry::decode_from(&mut r)?);
        }
        let rig_len = r.read_len(MAX_VEC_LEN)?;
        let mut jury_rigged_parts = Vec::with_capacity(rig_len);
        for _ in 0..rig_len {
            jury_rigged_parts.push(JuryRigRecord::decode_from(&mut r)?);
        }
        r.finish()?;
        Ok(Self {
            entity,
            display_name,
            archetype,
            total_recorded,
            entries,
            jury_rigged_parts,
        })
    }
}

/// Compact global Tier 3 summary snapshot published at [`PROVENANCE_SUMMARY_KEY`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ProvenanceSummarySnapshot {
    pub named_entities: u32,
    pub tracked_lineages: u32,
    pub total_history_entries: u64,
    pub active_jury_rigs: u32,
    pub rejected_jury_rigs: u32,
    pub focused_entity: Option<EntityId>,
    pub focused_name: String,
    pub focused_recent_lines: Vec<String>,
    pub focused_jury_rigs: Vec<JuryRigRecord>,
}

impl SchemaTyped for ProvenanceSummarySnapshot {
    const SCHEMA_NAME: &'static str = "chromaturm:provenance/summary-snapshot@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:provenance/summary-snapshot@0.1.0|named,tracked,entries,rigs,rej,focus,name,lines,frigs",
    );

    fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(128);
        out.extend_from_slice(&self.named_entities.to_le_bytes());
        out.extend_from_slice(&self.tracked_lineages.to_le_bytes());
        out.extend_from_slice(&self.total_history_entries.to_le_bytes());
        out.extend_from_slice(&self.active_jury_rigs.to_le_bytes());
        out.extend_from_slice(&self.rejected_jury_rigs.to_le_bytes());
        write_opt_entity(&mut out, self.focused_entity);
        write_str(&mut out, &self.focused_name);
        let line_len = u32::try_from(self.focused_recent_lines.len().min(MAX_VEC_LEN)).unwrap_or(0);
        out.extend_from_slice(&line_len.to_le_bytes());
        for line in self.focused_recent_lines.iter().take(MAX_VEC_LEN) {
            write_str(&mut out, line);
        }
        let rig_len = u32::try_from(self.focused_jury_rigs.len().min(MAX_VEC_LEN)).unwrap_or(0);
        out.extend_from_slice(&rig_len.to_le_bytes());
        for rig in self.focused_jury_rigs.iter().take(MAX_VEC_LEN) {
            rig.encode_into(&mut out);
        }
        out
    }

    fn decode(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let named_entities = r.read_u32()?;
        let tracked_lineages = r.read_u32()?;
        let total_history_entries = r.read_u64()?;
        let active_jury_rigs = r.read_u32()?;
        let rejected_jury_rigs = r.read_u32()?;
        let focused_entity = r.read_opt_entity()?;
        let focused_name = r.read_str()?;
        let line_len = r.read_len(MAX_VEC_LEN)?;
        let mut focused_recent_lines = Vec::with_capacity(line_len);
        for _ in 0..line_len {
            focused_recent_lines.push(r.read_str()?);
        }
        let rig_len = r.read_len(MAX_VEC_LEN)?;
        let mut focused_jury_rigs = Vec::with_capacity(rig_len);
        for _ in 0..rig_len {
            focused_jury_rigs.push(JuryRigRecord::decode_from(&mut r)?);
        }
        r.finish()?;
        Ok(Self {
            named_entities,
            tracked_lineages,
            total_history_entries,
            active_jury_rigs,
            rejected_jury_rigs,
            focused_entity,
            focused_name,
            focused_recent_lines,
            focused_jury_rigs,
        })
    }
}
