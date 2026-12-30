//! Pure shared Tier 3 / Tier 4 contract library for Chromaturm's dynamic field
//! disassembly & assembly system (GitHub Issue #28).
//!
//! Zero simulation or rendering dependencies — strictly pure Rust data types,
//! compile-time typed [`lib_stat_contract::StatKey`] tags, deterministic derived
//! Assembly/Disassembly skill & multi-material scrap yield formulas, and
//! bounds-checked binary codecs.

pub mod codec;
pub mod commands;
pub mod recipes;
pub mod skill;
pub mod tags;
pub mod yields;

#[cfg(test)]
mod tests;

use chromaturm_slice_sdk::TypedKey;

pub use commands::{
    AssemblyCompletedEvent, DesignateAssembleCmd, DesignateDisassembleCmd,
    DisassemblyCompletedEvent, DisassemblySummarySnapshot, PawnAssemblyHudInfo,
    RegisterAssemblyRecipeCmd, RegisterDisassemblyRecipeCmd,
};
pub use recipes::{AssemblyIngredient, AssemblyRecipe, DisassemblyRecipe};
pub use skill::{
    AssemblySkillBreakdown, AssemblySkillInput, HandDexterityReport, MAGNETIC_CLAMP_BONUS,
    PRECISION_DRIVER_FINGERS_BONUS, WRIST_TORCH_BONUS, derive_assembly_skill,
    derive_assembly_skill_from_stats, hand_dexterity_from_stats,
};
pub use tags::{
    ASSEMBLY_SKILL, ASSEMBLY_XP, AssemblySkill, AssemblyXp, MAGNETIC_CLAMP_HP, MagneticClampHp,
    PRECISION_DRIVER_FINGERS_HP, PrecisionDriverFingersHp, TOOL_IMPLANT_BONUS, ToolImplantBonus,
    WRIST_TORCH_HP, WristTorchHp,
};
pub use yields::{
    AssemblyPreview, DisassemblyPreview, ScrapYieldEntry, compute_assembly_preview,
    compute_disassembly_preview,
};

/// Canonical Tier 3 `TypedStore` namespace owned by `slice-disassembly`.
pub const DISASSEMBLY_NAMESPACE: &str = "slice_disassembly";

/// Custom [`lib_jobs_contract::JobKind::Custom`] discriminant for field assembly jobs.
pub const JOB_KIND_FIELD_ASSEMBLE: u32 = 0x4153_4D01;

/// Tier 3 `TypedKey` storing the live [`DisassemblySummarySnapshot`] published by
/// `slice-disassembly`.
pub const DISASSEMBLY_SUMMARY_KEY: TypedKey<DisassemblySummarySnapshot> =
    TypedKey::new(DISASSEMBLY_NAMESPACE, 1);
