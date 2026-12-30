//! Pure deterministic multi-material scrap yield & field work duration helpers.
//!
//! Built directly on top of [`MaterialComposition::scrap_breakdown`] so every
//! constituent material in an item's `%` composition yields proportional scrap,
//! and structured cleanly for transparent `#35` hover previews.

use lib_inventory_contract::{MaterialComposition, MaterialId};

use crate::skill::AssemblySkillBreakdown;

/// One material line in a [`DisassemblyPreview`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScrapYieldEntry {
    pub material_id: MaterialId,
    /// Unscaled mass of this material in the source item (`kg`).
    pub raw_mass_kg: f32,
    /// Skill-scaled recovered scrap mass (`kg`).
    pub recovered_mass_kg: f32,
    /// Rounded percentage share of the item's composition (`1..=100`).
    pub share_pct: u8,
}

/// Complete deterministic preview of a field disassembly operation (no bench required).
#[derive(Debug, Clone, PartialEq)]
pub struct DisassemblyPreview {
    pub skill: AssemblySkillBreakdown,
    pub work_ticks: u32,
    pub recovery_rate: f32,
    pub total_input_mass_kg: f32,
    pub total_recovered_mass_kg: f32,
    pub yields: Vec<ScrapYieldEntry>,
    pub xp_reward: f32,
}

/// Complete deterministic preview of a field assembly operation (no bench required).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AssemblyPreview {
    pub skill: AssemblySkillBreakdown,
    pub work_ticks: u32,
    pub quality_factor: f32,
    pub xp_reward: f32,
}

/// Computes exact multi-material scrap yields, work ticks required, and XP reward
/// for disassembling an item with `composition` and `total_mass_kg` in the field.
pub fn compute_disassembly_preview(
    composition: &MaterialComposition,
    total_mass_kg: f32,
    base_work_ticks: u32,
    skill: AssemblySkillBreakdown,
) -> DisassemblyPreview {
    let mass = total_mass_kg.max(0.0);
    let breakdown = composition.scrap_breakdown(mass);
    let recovery_rate = skill.recovery_rate.clamp(0.45, 0.95);

    let mut yields = Vec::with_capacity(breakdown.len());
    let mut total_recovered_mass_kg = 0.0_f32;

    for (material_id, raw_mass_kg) in breakdown {
        let recovered_mass_kg = (raw_mass_kg * recovery_rate * 1000.0).round() / 1000.0;
        let share_pct = if mass > 0.0 {
            ((raw_mass_kg / mass) * 100.0).round().clamp(1.0, 100.0) as u8
        } else {
            composition
                .components()
                .iter()
                .filter(|&&(id, _)| id == material_id)
                .map(|&(_, pct)| pct)
                .sum()
        };
        total_recovered_mass_kg += recovered_mass_kg;
        yields.push(ScrapYieldEntry {
            material_id,
            raw_mass_kg,
            recovered_mass_kg,
            share_pct,
        });
    }

    let work_ticks = ((base_work_ticks.max(1) as f32) / skill.speed_multiplier.max(0.25))
        .round()
        .max(1.0) as u32;
    let xp_reward = (1.5 + mass.max(0.5) * 0.4).clamp(1.5, 10.0);

    DisassemblyPreview {
        skill,
        work_ticks,
        recovery_rate,
        total_input_mass_kg: mass,
        total_recovered_mass_kg,
        yields,
        xp_reward,
    }
}

/// Computes exact work ticks, quality factor, and XP reward for assembling an item
/// in the field.
pub fn compute_assembly_preview(
    base_work_ticks: u32,
    total_material_mass_kg: f32,
    skill: AssemblySkillBreakdown,
) -> AssemblyPreview {
    let work_ticks = ((base_work_ticks.max(1) as f32) / skill.speed_multiplier.max(0.25))
        .round()
        .max(1.0) as u32;
    let xp_reward = (2.0 + total_material_mass_kg.max(0.5) * 0.5).clamp(2.0, 12.0);
    AssemblyPreview {
        skill,
        work_ticks,
        quality_factor: skill.quality_factor,
        xp_reward,
    }
}
