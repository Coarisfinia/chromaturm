//! Tier 4 typed contract commands and events for `slice-provenance`.

use chromaturm_slice_sdk::{
    CodecError, EntityId, SliceContractCommand, SliceContractEvent, fnv1a_64_str,
};
use lib_stat_contract::BodyPartId;

use crate::codec::{
    ByteReader, write_entity, write_f32, write_opt_body_part, write_opt_entity, write_opt_str,
    write_opt_u64, write_str,
};

use crate::types::{ProvenanceEntry, ProvenanceEventKind};

/// Tier 4 command explicitly assigning a persistent display name & archetype to `entity`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssignEntityNameCmd {
    pub entity: EntityId,
    pub display_name: String,
    pub archetype: String,
}

impl AssignEntityNameCmd {
    pub fn new(
        entity: EntityId,
        display_name: impl Into<String>,
        archetype: impl Into<String>,
    ) -> Self {
        Self {
            entity,
            display_name: display_name.into(),
            archetype: archetype.into(),
        }
    }
}

impl SliceContractCommand for AssignEntityNameCmd {
    const INTERFACE_ID: &'static str = "chromaturm:provenance/assign-name@0.1.0";
    const SCHEMA_HASH: u64 =
        fnv1a_64_str("chromaturm:provenance/assign-name@0.1.0|AssignEntityNameCmd(ent,name,arch)");

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(24 + self.display_name.len());
        write_entity(&mut out, self.entity);
        write_str(&mut out, &self.display_name);
        crate::naming::write_pool(&mut out, &self.archetype);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let entity = r.read_entity()?;
        let display_name = r.read_str()?;
        let archetype = crate::naming::read_pool(&mut r)?;
        r.finish()?;
        Ok(Self {
            entity,
            display_name,
            archetype,
        })
    }
}

/// Tier 4 command requesting deterministic cyberpunk name generation for `entity`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GenerateEntityNameCmd {
    pub entity: EntityId,
    pub archetype: String,
    pub corp_hint: Option<String>,
}

impl GenerateEntityNameCmd {
    pub fn new(entity: EntityId, archetype: impl Into<String>) -> Self {
        Self {
            entity,
            archetype: archetype.into(),
            corp_hint: None,
        }
    }

    pub fn with_corp_hint(mut self, corp: impl Into<String>) -> Self {
        self.corp_hint = Some(corp.into());
        self
    }
}

impl SliceContractCommand for GenerateEntityNameCmd {
    const INTERFACE_ID: &'static str = "chromaturm:provenance/generate-name@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:provenance/generate-name@0.1.0|GenerateEntityNameCmd(ent,arch,corp)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(32);
        write_entity(&mut out, self.entity);
        crate::naming::write_pool(&mut out, &self.archetype);
        write_opt_str(&mut out, self.corp_hint.as_deref());
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let entity = r.read_entity()?;
        let archetype = crate::naming::read_pool(&mut r)?;
        let corp_hint = r.read_opt_str()?;
        r.finish()?;
        Ok(Self {
            entity,
            archetype,
            corp_hint,
        })
    }
}

/// Tier 4 command appending a structured provenance history entry to `target`'s lineage.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordProvenanceCmd {
    pub target: EntityId,
    pub kind: ProvenanceEventKind,
    pub actor_id: Option<EntityId>,
    pub actor_name_override: Option<String>,
    pub target_part: Option<BodyPartId>,
    pub detail: String,
    pub tick_override: Option<u64>,
}

impl RecordProvenanceCmd {
    pub fn new(target: EntityId, kind: ProvenanceEventKind, detail: impl Into<String>) -> Self {
        Self {
            target,
            kind,
            actor_id: None,
            actor_name_override: None,
            target_part: None,
            detail: detail.into(),
            tick_override: None,
        }
    }

    pub const fn with_actor(mut self, actor: EntityId) -> Self {
        self.actor_id = Some(actor);
        self
    }

    pub fn with_actor_name(mut self, name: impl Into<String>) -> Self {
        self.actor_name_override = Some(name.into());
        self
    }

    pub const fn with_part(mut self, part: BodyPartId) -> Self {
        self.target_part = Some(part);
        self
    }

    pub const fn with_tick(mut self, tick: u64) -> Self {
        self.tick_override = Some(tick);
        self
    }
}

impl SliceContractCommand for RecordProvenanceCmd {
    const INTERFACE_ID: &'static str = "chromaturm:provenance/record-entry@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:provenance/record-entry@0.1.0|RecordProvenanceCmd(tgt,kind,actor,aname,part,det,tick)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(64);
        write_entity(&mut out, self.target);
        out.push(self.kind.as_u8());
        write_opt_entity(&mut out, self.actor_id);
        write_opt_str(&mut out, self.actor_name_override.as_deref());
        write_opt_body_part(&mut out, self.target_part);
        write_str(&mut out, &self.detail);
        write_opt_u64(&mut out, self.tick_override);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let target = r.read_entity()?;
        let kind = ProvenanceEventKind::from_u8(r.read_u8()?)?;
        let actor_id = r.read_opt_entity()?;
        let actor_name_override = r.read_opt_str()?;
        let target_part = r.read_opt_body_part()?;
        let detail = r.read_str()?;
        let tick_override = r.read_opt_u64()?;
        r.finish()?;
        Ok(Self {
            target,
            kind,
            actor_id,
            actor_name_override,
            target_part,
            detail,
            tick_override,
        })
    }
}

/// Tier 4 event emitted whenever `slice-provenance` appends a new [`ProvenanceEntry`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProvenanceRecordedEvent {
    pub target: EntityId,
    pub entry: ProvenanceEntry,
}

impl SliceContractEvent for ProvenanceRecordedEvent {
    const INTERFACE_ID: &'static str = "chromaturm:provenance/entry-recorded@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:provenance/entry-recorded@0.1.0|ProvenanceRecordedEvent(tgt,entry)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(64);
        write_entity(&mut out, self.target);
        self.entry.encode_into(&mut out);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let target = r.read_entity()?;
        let entry = ProvenanceEntry::decode_from(&mut r)?;
        r.finish()?;
        Ok(Self { target, entry })
    }
}

/// Tier 4 command bolting a salvaged mechanical part (or on-the-spot field-disassembled
/// drone/turret/machine) directly onto a pawn's missing anatomical socket (**no surgery bench**).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JuryRigPartCmd {
    pub pawn: EntityId,
    pub target_part: BodyPartId,
    pub salvage_entity: EntityId,
    /// When `true`, field-disassembles a broken drone/turret/machine on the spot before bolting.
    pub disassemble_source: bool,
    pub salvage_label_override: Option<String>,
}

impl JuryRigPartCmd {
    pub fn new(pawn: EntityId, target_part: BodyPartId, salvage_entity: EntityId) -> Self {
        Self {
            pawn,
            target_part,
            salvage_entity,
            disassemble_source: false,
            salvage_label_override: None,
        }
    }

    pub const fn with_field_disassembly(mut self, disassemble_source: bool) -> Self {
        self.disassemble_source = disassemble_source;
        self
    }

    pub fn with_salvage_label(mut self, label: impl Into<String>) -> Self {
        self.salvage_label_override = Some(label.into());
        self
    }
}

impl SliceContractCommand for JuryRigPartCmd {
    const INTERFACE_ID: &'static str = "chromaturm:provenance/jury-rig-part@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:provenance/jury-rig-part@0.1.0|JuryRigPartCmd(pawn,part,salvage,disasm,label)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(48);
        write_entity(&mut out, self.pawn);
        out.push(self.target_part.as_u8());
        write_entity(&mut out, self.salvage_entity);
        out.push(u8::from(self.disassemble_source));
        write_opt_str(&mut out, self.salvage_label_override.as_deref());
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let pawn = r.read_entity()?;
        let target_part = r.read_body_part()?;
        let salvage_entity = r.read_entity()?;
        let disassemble_source = r.read_bool()?;
        let salvage_label_override = r.read_opt_str()?;
        r.finish()?;
        Ok(Self {
            pawn,
            target_part,
            salvage_entity,
            disassemble_source,
            salvage_label_override,
        })
    }
}

/// Tier 4 event emitted when a field jury-rig installation succeeds.
#[derive(Debug, Clone, PartialEq)]
pub struct JuryRigCompletedEvent {
    pub pawn: EntityId,
    pub target_part: BodyPartId,
    pub salvage_entity: EntityId,
    pub salvage_name: String,
    pub restored_hp: f32,
    pub stability_penalty: f32,
}

impl SliceContractEvent for JuryRigCompletedEvent {
    const INTERFACE_ID: &'static str = "chromaturm:provenance/jury-rig-completed@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:provenance/jury-rig-completed@0.1.0|JuryRigCompletedEvent(pawn,part,salv,name,hp,stab)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(56);
        write_entity(&mut out, self.pawn);
        out.push(self.target_part.as_u8());
        write_entity(&mut out, self.salvage_entity);
        write_str(&mut out, &self.salvage_name);
        write_f32(&mut out, self.restored_hp);
        write_f32(&mut out, self.stability_penalty);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let pawn = r.read_entity()?;
        let target_part = r.read_body_part()?;
        let salvage_entity = r.read_entity()?;
        let salvage_name = r.read_str()?;
        let restored_hp = r.read_finite_f32()?;
        let stability_penalty = r.read_finite_f32()?;
        r.finish()?;
        Ok(Self {
            pawn,
            target_part,
            salvage_entity,
            salvage_name,
            restored_hp,
            stability_penalty,
        })
    }
}

/// Reason a [`JuryRigPartCmd`] was safely rejected by `slice-provenance`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum JuryRigRejectReason {
    PawnNotFound = 0,
    PartAlreadyIntact = 1,
    SocketAlreadyJuryRigged = 2,
    SalvageEntityMissing = 3,
    SalvageAlreadyInstalled = 4,
    PartNotRigSocket = 5,
    ParentPartMissing = 6,
}

impl JuryRigRejectReason {
    pub const fn as_u8(self) -> u8 {
        self as u8
    }

    pub const fn from_u8(raw: u8) -> Result<Self, CodecError> {
        match raw {
            0 => Ok(Self::PawnNotFound),
            1 => Ok(Self::PartAlreadyIntact),
            2 => Ok(Self::SocketAlreadyJuryRigged),
            3 => Ok(Self::SalvageEntityMissing),
            4 => Ok(Self::SalvageAlreadyInstalled),
            5 => Ok(Self::PartNotRigSocket),
            6 => Ok(Self::ParentPartMissing),
            _ => Err(CodecError::InvalidValue("unknown JuryRigRejectReason")),
        }
    }
}

/// Tier 4 event emitted when a [`JuryRigPartCmd`] is rejected by a safety guard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct JuryRigRejectedEvent {
    pub pawn: EntityId,
    pub target_part: BodyPartId,
    pub salvage_entity: EntityId,
    pub reason: JuryRigRejectReason,
}

impl SliceContractEvent for JuryRigRejectedEvent {
    const INTERFACE_ID: &'static str = "chromaturm:provenance/jury-rig-rejected@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:provenance/jury-rig-rejected@0.1.0|JuryRigRejectedEvent(pawn,part,salv,reason)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(18);
        write_entity(&mut out, self.pawn);
        out.push(self.target_part.as_u8());
        write_entity(&mut out, self.salvage_entity);
        out.push(self.reason.as_u8());
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let pawn = r.read_entity()?;
        let target_part = r.read_body_part()?;
        let salvage_entity = r.read_entity()?;
        let reason = JuryRigRejectReason::from_u8(r.read_u8()?)?;
        r.finish()?;
        Ok(Self {
            pawn,
            target_part,
            salvage_entity,
            reason,
        })
    }
}
