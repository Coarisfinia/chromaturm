//! Tier 4 typed contract commands and events for `slice-common-sense`.

use chromaturm_slice_sdk::{
    CodecError, EntityId, SliceContractCommand, SliceContractEvent, VoxelPos, fnv1a_64_str,
};
use lib_jobs_contract::JobId;

use crate::codec::{
    ByteReader, write_entity, write_f32, write_opt_entity, write_opt_voxel, write_str, write_voxel,
};
use crate::types::{CommonSenseConfig, HazardKind, OpportunityRuleSpec};

/// Tier 4 command updating `slice-common-sense` runtime search radius & safety policy.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ConfigureCommonSenseCmd {
    pub config: CommonSenseConfig,
}

impl SliceContractCommand for ConfigureCommonSenseCmd {
    const INTERFACE_ID: &'static str = "chromaturm:common-sense/configure@0.1.0";
    const SCHEMA_HASH: u64 =
        fnv1a_64_str("chromaturm:common-sense/configure@0.1.0|ConfigureCommonSenseCmd(config)");

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(24);
        self.config.encode_into(&mut out);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let config = CommonSenseConfig::decode_from(&mut r)?;
        r.finish()?;
        Ok(Self { config })
    }
}

/// Tier 4 command marking or clearing an active hazard tile that blocks opportunistic detours.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SetHazardTileCmd {
    pub pos: VoxelPos,
    pub kind: HazardKind,
    pub active: bool,
}

impl SliceContractCommand for SetHazardTileCmd {
    const INTERFACE_ID: &'static str = "chromaturm:common-sense/set-hazard-tile@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:common-sense/set-hazard-tile@0.1.0|SetHazardTileCmd(pos,kind,active)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(14);
        write_voxel(&mut out, self.pos);
        out.push(self.kind.as_u8());
        out.push(u8::from(self.active));
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let pos = r.read_voxel()?;
        let kind = HazardKind::from_u8(r.read_u8()?)?;
        let active = r.read_bool()?;
        r.finish()?;
        Ok(Self { pos, kind, active })
    }
}

/// Tier 4 command registering an entity as a specialized shrink-prep tool (e.g. Shrink Ray).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RegisterPrepToolCmd {
    pub item_entity: EntityId,
    pub shrink_scale: f32,
}

impl SliceContractCommand for RegisterPrepToolCmd {
    const INTERFACE_ID: &'static str = "chromaturm:common-sense/register-prep-tool@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:common-sense/register-prep-tool@0.1.0|RegisterPrepToolCmd(item,scale)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(12);
        write_entity(&mut out, self.item_entity);
        write_f32(&mut out, self.shrink_scale.clamp(0.05, 0.95));
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let item_entity = r.read_entity()?;
        let shrink_scale = r.read_finite_f32()?;
        if !(0.05..=0.95).contains(&shrink_scale) {
            return Err(CodecError::InvalidValue(
                "prep tool shrink_scale must be within 0.05..=0.95",
            ));
        }
        r.finish()?;
        Ok(Self {
            item_entity,
            shrink_scale,
        })
    }
}

/// Tier 4 command registering a slice-extensible opportunistic pre-task rule.
#[derive(Debug, Clone, PartialEq)]
pub struct RegisterOpportunityRuleCmd {
    pub spec: OpportunityRuleSpec,
}

impl SliceContractCommand for RegisterOpportunityRuleCmd {
    const INTERFACE_ID: &'static str = "chromaturm:common-sense/register-rule@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:common-sense/register-rule@0.1.0|RegisterOpportunityRuleCmd(spec)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(96);
        self.spec.encode_into(&mut out);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let spec = OpportunityRuleSpec::decode_from(&mut r)?;
        r.finish()?;
        Ok(Self { spec })
    }
}

/// Tier 4 command unregistering a slice-extensible opportunistic pre-task rule.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnregisterOpportunityRuleCmd {
    pub rule_id: String,
}

impl SliceContractCommand for UnregisterOpportunityRuleCmd {
    const INTERFACE_ID: &'static str = "chromaturm:common-sense/unregister-rule@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:common-sense/unregister-rule@0.1.0|UnregisterOpportunityRuleCmd(rule_id)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(32);
        write_str(&mut out, &self.rule_id);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let rule_id = r.read_str()?;
        r.finish()?;
        Ok(Self { rule_id })
    }
}

/// Tier 4 event emitted when a pawn completes an opportunistic pocket-fill ahead of a heavy haul.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OpportunisticPocketFillEvent {
    pub pawn: EntityId,
    pub parent_job_id: JobId,
    pub sub_job_id: JobId,
    pub item: EntityId,
    pub container: EntityId,
    pub weight_kg: f32,
    pub volume_l: f32,
}

impl SliceContractEvent for OpportunisticPocketFillEvent {
    const INTERFACE_ID: &'static str = "chromaturm:common-sense/pocket-fill@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:common-sense/pocket-fill@0.1.0|OpportunisticPocketFillEvent(pawn,parent,sub,item,cont,w,v)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(48);
        write_entity(&mut out, self.pawn);
        out.extend_from_slice(&self.parent_job_id.to_u64().to_le_bytes());
        out.extend_from_slice(&self.sub_job_id.to_u64().to_le_bytes());
        write_entity(&mut out, self.item);
        write_entity(&mut out, self.container);
        write_f32(&mut out, self.weight_kg);
        write_f32(&mut out, self.volume_l);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let pawn = r.read_entity()?;
        let parent_job_id = JobId::new(r.read_u64()?);
        let sub_job_id = JobId::new(r.read_u64()?);
        let item = r.read_entity()?;
        let container = r.read_entity()?;
        let weight_kg = r.read_finite_f32()?;
        let volume_l = r.read_finite_f32()?;
        r.finish()?;
        Ok(Self {
            pawn,
            parent_job_id,
            sub_job_id,
            item,
            container,
            weight_kg,
            volume_l,
        })
    }
}

/// Tier 4 event emitted when an automatic tool-prep sub-job (e.g. Shrink Ray) finishes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ToolPrepExecutedEvent {
    pub pawn: EntityId,
    pub parent_job_id: JobId,
    pub sub_job_id: JobId,
    pub target_entity: EntityId,
    pub tool_entity: EntityId,
    pub applied_shrink_scale: f32,
}

impl SliceContractEvent for ToolPrepExecutedEvent {
    const INTERFACE_ID: &'static str = "chromaturm:common-sense/tool-prep-executed@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:common-sense/tool-prep-executed@0.1.0|ToolPrepExecutedEvent(pawn,parent,sub,target,tool,scale)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(44);
        write_entity(&mut out, self.pawn);
        out.extend_from_slice(&self.parent_job_id.to_u64().to_le_bytes());
        out.extend_from_slice(&self.sub_job_id.to_u64().to_le_bytes());
        write_entity(&mut out, self.target_entity);
        write_entity(&mut out, self.tool_entity);
        write_f32(&mut out, self.applied_shrink_scale);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let pawn = r.read_entity()?;
        let parent_job_id = JobId::new(r.read_u64()?);
        let sub_job_id = JobId::new(r.read_u64()?);
        let target_entity = r.read_entity()?;
        let tool_entity = r.read_entity()?;
        let applied_shrink_scale = r.read_finite_f32()?;
        r.finish()?;
        Ok(Self {
            pawn,
            parent_job_id,
            sub_job_id,
            target_entity,
            tool_entity,
            applied_shrink_scale,
        })
    }
}

/// Tier 4 event emitted when a slice-registered [`OpportunityRuleSpec`] queues a pre-task sub-job.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpportunityRuleTriggeredEvent {
    pub rule_id: String,
    pub pawn: EntityId,
    pub parent_job_id: JobId,
    pub sub_job_id: JobId,
    pub target_entity: Option<EntityId>,
    pub target_voxel: Option<VoxelPos>,
}

impl SliceContractEvent for OpportunityRuleTriggeredEvent {
    const INTERFACE_ID: &'static str = "chromaturm:common-sense/rule-triggered@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:common-sense/rule-triggered@0.1.0|OpportunityRuleTriggeredEvent(rule,pawn,parent,sub,ent,vox)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(64);
        write_str(&mut out, &self.rule_id);
        write_entity(&mut out, self.pawn);
        out.extend_from_slice(&self.parent_job_id.to_u64().to_le_bytes());
        out.extend_from_slice(&self.sub_job_id.to_u64().to_le_bytes());
        write_opt_entity(&mut out, self.target_entity);
        write_opt_voxel(&mut out, self.target_voxel);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let rule_id = r.read_str()?;
        let pawn = r.read_entity()?;
        let parent_job_id = JobId::new(r.read_u64()?);
        let sub_job_id = JobId::new(r.read_u64()?);
        let target_entity = r.read_opt_entity()?;
        let target_voxel = r.read_opt_voxel()?;
        r.finish()?;
        Ok(Self {
            rule_id,
            pawn,
            parent_job_id,
            sub_job_id,
            target_entity,
            target_voxel,
        })
    }
}
