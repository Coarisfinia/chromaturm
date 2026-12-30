//! Uniform vertical slice: `slice-disassembly` (19th workspace slice).
//!
//! Implements dynamic field disassembly & assembly (GitHub Issue #28):
//! - **No disassembly or assembly bench required** — pawns disassemble and assemble
//!   right where items/materials lie in the field via `slice-jobs` (`JobKind::Disassemble`
//!   and `JobKind::Custom(JOB_KIND_FIELD_ASSEMBLE)`).
//! - **Derived Assembly/Disassembly skill** computed dynamically from `Tempo`, organic
//!   `AssemblyXp`, operational tool implants (`WristTorch`, `PrecisionDriverFingers`,
//!   `MagneticClamp`, plus `ToolImplantBonus`), and intact hands/fingers from `slice-anatomy`.
//! - **Proportional multi-material `%` scrap yields** via `MaterialComposition::scrap_breakdown`.
//! - **Procedural kitbash tool implant** (`WristTorch`, `0..=30 HP`) attached to
//!   `RightArm::OuterSkinPoint` (`ForearmOuter`) via `SetRigAttachmentCmd`.
//! - **Stateless vertical UI panel (`FIELD CRAFT`)** docked into `slice-ui-base`.

pub mod content;
mod sim;
mod state;
pub mod ui;

#[cfg(test)]
mod tests;

pub const SLICE_ID: &str = "slice-disassembly";

pub use content::{
    ATTACHMENT_WRIST_TORCH, ELEMENT_FIELD_PATCH_KIT, ELEMENT_SCRAP_BLADE, ELEMENT_WRIST_TORCH,
    RECIPE_ASM_FIELD_PATCH_KIT, RECIPE_ASM_SCRAP_BLADE, builtin_assembly_recipes,
    builtin_disassembly_recipes, scrap_display_name, scrap_element_id, wrist_torch_attachment,
};
pub use lib_disassembly_contract::{
    ASSEMBLY_SKILL, ASSEMBLY_XP, AssemblyCompletedEvent, AssemblyIngredient, AssemblyPreview,
    AssemblyRecipe, AssemblySkillBreakdown, AssemblySkillInput, DISASSEMBLY_NAMESPACE,
    DISASSEMBLY_SUMMARY_KEY, DesignateAssembleCmd, DesignateDisassembleCmd,
    DisassemblyCompletedEvent, DisassemblyPreview, DisassemblyRecipe, DisassemblySummarySnapshot,
    HandDexterityReport, JOB_KIND_FIELD_ASSEMBLE, MAGNETIC_CLAMP_HP, PRECISION_DRIVER_FINGERS_HP,
    PawnAssemblyHudInfo, RegisterAssemblyRecipeCmd, RegisterDisassemblyRecipeCmd, ScrapYieldEntry,
    TOOL_IMPLANT_BONUS, WRIST_TORCH_HP, compute_assembly_preview, compute_disassembly_preview,
    derive_assembly_skill, derive_assembly_skill_from_stats, hand_dexterity_from_stats,
};
pub use state::DisassemblySlice;
pub use ui::{DISASSEMBLY_PANEL_ID, project_disassembly_panel};
