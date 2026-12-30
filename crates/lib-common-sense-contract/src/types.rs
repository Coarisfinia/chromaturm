//! Strictly typed data structures and Tier 3 snapshots for Pawn Common Sense AI.

use chromaturm_slice_sdk::{CodecError, SchemaTyped, TypedKey};
use lib_jobs_contract::JobKind;

use crate::codec::{ByteReader, write_f32, write_opt_str, write_str};

/// Canonical Tier 3 `TypedStore` namespace owned by `slice-common-sense`.
pub const COMMON_SENSE_NAMESPACE: &str = "slice_common_sense";

/// Tier 3 `TypedKey` storing the live [`CommonSenseSummarySnapshot`].
pub const COMMON_SENSE_SUMMARY_KEY: TypedKey<CommonSenseSummarySnapshot> =
    TypedKey::new(COMMON_SENSE_NAMESPACE, 1);

/// Custom `JobKind::Custom(_)` code for opportunistic pocket-fill pre-task sub-jobs.
pub const JOB_KIND_POCKET_FILL: u32 = 3401;

/// Custom `JobKind::Custom(_)` code for automatic tool-prep (Shrink Ray) pre-task sub-jobs.
pub const JOB_KIND_SHRINK_PREP: u32 = 3402;

/// Custom `JobKind::Custom(_)` code for slice-registered custom opportunity rule sub-jobs.
pub const JOB_KIND_CUSTOM_OPPORTUNITY: u32 = 3403;

/// Active tile hazard classification blocking opportunistic pawn detours.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
#[repr(u8)]
pub enum HazardKind {
    #[default]
    None = 0,
    AcidPool = 1,
    HighVoltage = 2,
    ThermalVent = 3,
    ToxicGas = 4,
    CombatZone = 5,
}

impl HazardKind {
    pub const fn as_u8(self) -> u8 {
        self as u8
    }

    pub const fn from_u8(raw: u8) -> Result<Self, CodecError> {
        match raw {
            0 => Ok(Self::None),
            1 => Ok(Self::AcidPool),
            2 => Ok(Self::HighVoltage),
            3 => Ok(Self::ThermalVent),
            4 => Ok(Self::ToxicGas),
            5 => Ok(Self::CombatZone),
            _ => Err(CodecError::InvalidValue("unknown HazardKind discriminant")),
        }
    }
}

/// Deterministic configuration parameters for `slice-common-sense`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CommonSenseConfig {
    /// Maximum search radius `N` (voxels) for opportunistic pocket-fill loot.
    pub search_radius: f32,
    /// Maximum extra loot items a pawn pockets ahead of a single heavy haul.
    pub max_pocket_items_per_haul: u8,
    /// Minimum item weight (kg) to classify a haul target as bulky.
    pub bulky_weight_threshold_kg: f32,
    /// Minimum item volume (L) to classify a haul target as bulky.
    pub bulky_volume_threshold_l: f32,
    /// Default target `shrink_scale` applied by the late-game Shrink Ray (`0.05..=0.95`).
    pub shrink_ray_target_scale: f32,
    /// When `true`, opportunistic detours strictly require tiles revealed from fog-of-war.
    pub require_revealed_fog: bool,
    /// When `true`, opportunistic detours strictly exclude active hazard tiles.
    pub require_safe_tiles: bool,
}

impl Default for CommonSenseConfig {
    fn default() -> Self {
        Self {
            search_radius: 6.0,
            max_pocket_items_per_haul: 4,
            bulky_weight_threshold_kg: 20.0,
            bulky_volume_threshold_l: 30.0,
            shrink_ray_target_scale: 0.25,
            require_revealed_fog: true,
            require_safe_tiles: true,
        }
    }
}

impl CommonSenseConfig {
    pub fn sanitized(mut self) -> Self {
        self.search_radius = self.search_radius.clamp(0.5, 32.0);
        self.max_pocket_items_per_haul = self.max_pocket_items_per_haul.min(16);
        self.bulky_weight_threshold_kg = self.bulky_weight_threshold_kg.max(1.0);
        self.bulky_volume_threshold_l = self.bulky_volume_threshold_l.max(1.0);
        self.shrink_ray_target_scale = self.shrink_ray_target_scale.clamp(0.05, 0.95);
        self
    }

    pub fn encode_into(&self, out: &mut Vec<u8>) {
        write_f32(out, self.search_radius);
        out.push(self.max_pocket_items_per_haul);
        write_f32(out, self.bulky_weight_threshold_kg);
        write_f32(out, self.bulky_volume_threshold_l);
        write_f32(out, self.shrink_ray_target_scale);
        out.push(u8::from(self.require_revealed_fog));
        out.push(u8::from(self.require_safe_tiles));
    }

    pub fn decode_from(reader: &mut ByteReader<'_>) -> Result<Self, CodecError> {
        let cfg = Self {
            search_radius: reader.read_finite_f32()?,
            max_pocket_items_per_haul: reader.read_u8()?,
            bulky_weight_threshold_kg: reader.read_finite_f32()?,
            bulky_volume_threshold_l: reader.read_finite_f32()?,
            shrink_ray_target_scale: reader.read_finite_f32()?,
            require_revealed_fog: reader.read_bool()?,
            require_safe_tiles: reader.read_bool()?,
        };
        Ok(cfg.sanitized())
    }
}

/// Slice-extensible declarative opportunity rule evaluated on `PreTaskOpportunityEvent`.
///
/// Any slice can register a typed rule with `slice-common-sense` that respects
/// fog-of-war visibility, tile safety, and `search_radius` bounds without touching `core-sim`.
#[derive(Debug, Clone, PartialEq)]
pub struct OpportunityRuleSpec {
    pub rule_id: String,
    pub owner_slice: String,
    pub match_job_kind: JobKind,
    pub search_radius: f32,
    pub require_visible: bool,
    pub require_safe: bool,
    pub required_target_tag: Option<String>,
    pub sub_job_kind: JobKind,
    pub sub_job_title: String,
    pub work_ticks: u32,
}

impl OpportunityRuleSpec {
    pub fn encode_into(&self, out: &mut Vec<u8>) {
        write_str(out, &self.rule_id);
        write_str(out, &self.owner_slice);
        self.match_job_kind.encode_into(out);
        write_f32(out, self.search_radius.clamp(0.5, 32.0));
        out.push(u8::from(self.require_visible));
        out.push(u8::from(self.require_safe));
        write_opt_str(out, self.required_target_tag.as_deref());
        self.sub_job_kind.encode_into(out);
        write_str(out, &self.sub_job_title);
        out.extend_from_slice(&self.work_ticks.max(1).to_le_bytes());
    }

    pub fn decode_from(reader: &mut ByteReader<'_>) -> Result<Self, CodecError> {
        let rule_id = reader.read_str()?;
        let owner_slice = reader.read_str()?;
        let mut cursor = reader.cursor();
        let match_job_kind = JobKind::decode_from(reader.bytes(), &mut cursor)?;
        reader.set_cursor(cursor);
        let search_radius = reader.read_finite_f32()?.clamp(0.5, 32.0);
        let require_visible = reader.read_bool()?;
        let require_safe = reader.read_bool()?;
        let required_target_tag = reader.read_opt_str()?;
        let mut cursor = reader.cursor();
        let sub_job_kind = JobKind::decode_from(reader.bytes(), &mut cursor)?;
        reader.set_cursor(cursor);
        let sub_job_title = reader.read_str()?;
        let work_ticks = reader.read_u32()?.max(1);
        Ok(Self {
            rule_id,
            owner_slice,
            match_job_kind,
            search_radius,
            require_visible,
            require_safe,
            required_target_tag,
            sub_job_kind,
            sub_job_title,
            work_ticks,
        })
    }
}

/// Compact Tier 3 read-only telemetry snapshot published by `slice-common-sense`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CommonSenseSummarySnapshot {
    pub pocket_fills_queued: u32,
    pub pocket_fills_completed: u32,
    pub shrink_preps_queued: u32,
    pub shrink_preps_completed: u32,
    pub custom_rules_registered: u32,
    pub custom_rules_triggered: u32,
    pub active_hazard_tiles: u32,
    pub fog_blocked_candidates: u32,
    pub hazard_blocked_candidates: u32,
    pub capacity_blocked_candidates: u32,
    pub search_radius: f32,
    pub require_revealed_fog: bool,
    pub require_safe_tiles: bool,
}

impl Default for CommonSenseSummarySnapshot {
    fn default() -> Self {
        let cfg = CommonSenseConfig::default();
        Self {
            pocket_fills_queued: 0,
            pocket_fills_completed: 0,
            shrink_preps_queued: 0,
            shrink_preps_completed: 0,
            custom_rules_registered: 0,
            custom_rules_triggered: 0,
            active_hazard_tiles: 0,
            fog_blocked_candidates: 0,
            hazard_blocked_candidates: 0,
            capacity_blocked_candidates: 0,
            search_radius: cfg.search_radius,
            require_revealed_fog: cfg.require_revealed_fog,
            require_safe_tiles: cfg.require_safe_tiles,
        }
    }
}

impl SchemaTyped for CommonSenseSummarySnapshot {
    const SCHEMA_NAME: &'static str = "chromaturm:lib_common_sense_contract/summary:v1";

    fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(46);
        out.extend_from_slice(&self.pocket_fills_queued.to_le_bytes());
        out.extend_from_slice(&self.pocket_fills_completed.to_le_bytes());
        out.extend_from_slice(&self.shrink_preps_queued.to_le_bytes());
        out.extend_from_slice(&self.shrink_preps_completed.to_le_bytes());
        out.extend_from_slice(&self.custom_rules_registered.to_le_bytes());
        out.extend_from_slice(&self.custom_rules_triggered.to_le_bytes());
        out.extend_from_slice(&self.active_hazard_tiles.to_le_bytes());
        out.extend_from_slice(&self.fog_blocked_candidates.to_le_bytes());
        out.extend_from_slice(&self.hazard_blocked_candidates.to_le_bytes());
        out.extend_from_slice(&self.capacity_blocked_candidates.to_le_bytes());
        write_f32(&mut out, self.search_radius);
        out.push(u8::from(self.require_revealed_fog));
        out.push(u8::from(self.require_safe_tiles));
        out
    }

    fn decode(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let snap = Self {
            pocket_fills_queued: r.read_u32()?,
            pocket_fills_completed: r.read_u32()?,
            shrink_preps_queued: r.read_u32()?,
            shrink_preps_completed: r.read_u32()?,
            custom_rules_registered: r.read_u32()?,
            custom_rules_triggered: r.read_u32()?,
            active_hazard_tiles: r.read_u32()?,
            fog_blocked_candidates: r.read_u32()?,
            hazard_blocked_candidates: r.read_u32()?,
            capacity_blocked_candidates: r.read_u32()?,
            search_radius: r.read_finite_f32()?,
            require_revealed_fog: r.read_bool()?,
            require_safe_tiles: r.read_bool()?,
        };
        r.finish()?;
        Ok(snap)
    }
}
