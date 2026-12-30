//! Pure deterministic probability curves & hover-preview helpers for vending machine
//! hacking and dynamic field disassembly (GitHub Issue #35).
//!
//! Zero RNG and zero simulation state — both the HUD hover preview and `slice-vending`'s
//! seeded execution consume these exact same [`VendingHackPreview`] and
//! [`VendingDisassemblyPreview`] structs so displayed odds always match actual roll odds.

use chromaturm_slice_sdk::CodecError;
use lib_disassembly_contract::{
    AssemblySkillBreakdown, AssemblySkillInput, derive_assembly_skill,
    derive_assembly_skill_from_stats,
};
use lib_stat_contract::StatTableSnapshot;
use lib_stat_contract::tags::{BANDWIDTH, TEMPO};

use crate::codec::{ByteReader, write_f32};
use crate::tags::HACKING_CHROME_BONUS;
use crate::types::{HackOutcome, VendingMachineKind};

/// Default structural mass (kg) of a standard vending machine chassis for scrap yield.
pub const DEFAULT_VENDING_CHASSIS_KG: f32 = 64.0;

const DEFAULT_BANDWIDTH: f32 = 15.0;
const DEFAULT_TEMPO: f32 = 15.0;

/// Pure inputs to the deterministic vending hack probability curve.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VendingHackInput {
    pub bandwidth: f32,
    pub hacking_chrome_bonus: f32,
    pub kind: VendingMachineKind,
    pub paid_item_count: u32,
}

impl Default for VendingHackInput {
    fn default() -> Self {
        Self {
            bandwidth: DEFAULT_BANDWIDTH,
            hacking_chrome_bonus: 0.0,
            kind: VendingMachineKind::Ancient,
            paid_item_count: 4,
        }
    }
}

/// Deterministic hover/designation odds for hacking a vending machine.
///
/// Invariant: `crit_fail_pct + fail_pct + partial_success_pct + full_success_pct == 100`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VendingHackPreview {
    /// Percentage chance `[0..=100]` of `HackOutcome::CriticalFail` (permanent lockout).
    pub crit_fail_pct: u8,
    /// Percentage chance `[0..=100]` of `HackOutcome::Fail` (1-day timed lockout).
    pub fail_pct: u8,
    /// Percentage chance `[0..=100]` of `HackOutcome::PartialSuccess` (`N` random items set to 0).
    pub partial_success_pct: u8,
    /// Percentage chance `[0..=100]` of `HackOutcome::FullSuccess` (all items set to 0).
    pub full_success_pct: u8,
    /// Number of paid items that become price `0` on `HackOutcome::PartialSuccess`.
    pub partial_free_count: u32,
    /// Percentage chance `[0..=100]` of triggering megacorp retaliation (`0` for Ancient machines).
    pub retaliation_pct: u8,
}

impl VendingHackPreview {
    pub fn encode_into(&self, out: &mut Vec<u8>) {
        out.push(self.crit_fail_pct);
        out.push(self.fail_pct);
        out.push(self.partial_success_pct);
        out.push(self.full_success_pct);
        out.extend_from_slice(&self.partial_free_count.to_le_bytes());
        out.push(self.retaliation_pct);
    }

    pub fn decode_from(r: &mut ByteReader<'_>) -> Result<Self, CodecError> {
        let crit_fail_pct = r.read_u8()?;
        let fail_pct = r.read_u8()?;
        let partial_success_pct = r.read_u8()?;
        let full_success_pct = r.read_u8()?;
        let partial_free_count = r.read_u32()?;
        let retaliation_pct = r.read_u8()?;
        if u16::from(crit_fail_pct)
            + u16::from(fail_pct)
            + u16::from(partial_success_pct)
            + u16::from(full_success_pct)
            != 100
        {
            return Err(CodecError::InvalidValue(
                "VendingHackPreview percentages must sum to 100",
            ));
        }
        if retaliation_pct > 100 {
            return Err(CodecError::InvalidValue("retaliation_pct exceeds 100"));
        }
        Ok(Self {
            crit_fail_pct,
            fail_pct,
            partial_success_pct,
            full_success_pct,
            partial_free_count,
            retaliation_pct,
        })
    }
}

/// Computes exact deterministic hack outcome percentages scaled by `Bandwidth` + hacking chrome.
pub fn compute_vending_hack_chances(input: VendingHackInput) -> VendingHackPreview {
    let score = input.bandwidth.max(0.0) + input.hacking_chrome_bonus.clamp(0.0, 30.0);
    let difficulty_penalty = match input.kind {
        VendingMachineKind::Ancient => 0.0,
        VendingMachineKind::LivingMegacorp => 5.0,
    };
    let effective = (score - difficulty_penalty).clamp(0.0, 45.0);

    let crit_fail_pct = (25.0 - effective * 0.55).round().clamp(2.0, 25.0) as u8;
    let full_success_pct = (5.0 + effective * 1.6).round().clamp(5.0, 75.0) as u8;
    let raw_partial = (20.0 + effective * 0.5).round().clamp(15.0, 40.0) as u8;
    let remaining_after_crit_full = 100u8
        .saturating_sub(crit_fail_pct)
        .saturating_sub(full_success_pct);
    let partial_success_pct = raw_partial.min(remaining_after_crit_full);
    let fail_pct = remaining_after_crit_full.saturating_sub(partial_success_pct);

    let partial_free_count = if input.paid_item_count == 0 {
        0
    } else if input.paid_item_count == 1 {
        1
    } else {
        // Scales from 1 item up to ~half the paid stock as hacking skill increases.
        let fraction = (0.30 + (effective / 45.0) * 0.30).clamp(0.30, 0.60);
        let scaled = ((input.paid_item_count as f32) * fraction).round() as u32;
        scaled.clamp(1, input.paid_item_count - 1)
    };

    let retaliation_pct = match input.kind {
        VendingMachineKind::Ancient => 0,
        VendingMachineKind::LivingMegacorp => {
            (55.0 - effective * 0.9).round().clamp(15.0, 65.0) as u8
        }
    };

    VendingHackPreview {
        crit_fail_pct,
        fail_pct,
        partial_success_pct,
        full_success_pct,
        partial_free_count,
        retaliation_pct,
    }
}

/// Computes [`VendingHackPreview`] directly from a pawn's live [`StatTableSnapshot`].
pub fn compute_vending_hack_chances_from_stats(
    stats: Option<&StatTableSnapshot>,
    kind: VendingMachineKind,
    paid_item_count: u32,
) -> VendingHackPreview {
    let bandwidth = stats
        .and_then(|s| s.effective(BANDWIDTH))
        .unwrap_or(DEFAULT_BANDWIDTH);
    let hacking_chrome_bonus = stats
        .and_then(|s| s.effective(HACKING_CHROME_BONUS))
        .unwrap_or(0.0)
        .max(0.0);
    compute_vending_hack_chances(VendingHackInput {
        bandwidth,
        hacking_chrome_bonus,
        kind,
        paid_item_count,
    })
}

/// Maps a uniform deterministic roll in `0..100` to its [`HackOutcome`] using `preview`.
pub const fn roll_hack_outcome(preview: &VendingHackPreview, roll_0_to_99: u8) -> HackOutcome {
    let r = roll_0_to_99 % 100;
    let fail_end = preview.crit_fail_pct.saturating_add(preview.fail_pct);
    let partial_end = fail_end.saturating_add(preview.partial_success_pct);
    if r < preview.crit_fail_pct {
        HackOutcome::CriticalFail
    } else if r < fail_end {
        HackOutcome::Fail
    } else if r < partial_end {
        HackOutcome::PartialSuccess
    } else {
        HackOutcome::FullSuccess
    }
}

/// Pure inputs to the deterministic vending field disassembly probability curve.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VendingDisassemblyInput {
    pub skill_input: AssemblySkillInput,
    pub kind: VendingMachineKind,
    pub chassis_weight_kg: f32,
}

impl Default for VendingDisassemblyInput {
    fn default() -> Self {
        Self {
            skill_input: AssemblySkillInput::default(),
            kind: VendingMachineKind::Ancient,
            chassis_weight_kg: DEFAULT_VENDING_CHASSIS_KG,
        }
    }
}

/// Exact deterministic hover/designation preview for field-disassembling a vending machine.
///
/// Outcomes are **co-occurring and independent**:
/// - `blow_up_pct`: strictly `0%` for any healthy vanilla pawn; only becomes non-zero (rare)
///   when severely under-statted (critically impaired `Tempo`/`AssemblySkill` or missing
///   hands/fingers).
/// - `free_items_pct`: strictly `0%` for a vanilla pawn (zero `AssemblyXp` and zero tool
///   implants); increases with `AssemblyXp` + tool implants.
/// - `burn_items_pct`: per-item chance that a contained stock item is destroyed during teardown
///   (`100%` for a vanilla pawn; drops as `free_items_pct` rises).
/// - `scrap_kg`: guaranteed multi-material chassis hardware scrap recovered.
/// - `retaliation_pct`: `0%` for Ancient machines; non-zero for Living Megacorp machines.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VendingDisassemblyPreview {
    pub blow_up_pct: u8,
    pub burn_items_pct: u8,
    pub free_items_pct: u8,
    pub scrap_kg: f32,
    pub retaliation_pct: u8,
}

impl VendingDisassemblyPreview {
    pub fn encode_into(&self, out: &mut Vec<u8>) {
        out.push(self.blow_up_pct);
        out.push(self.burn_items_pct);
        out.push(self.free_items_pct);
        write_f32(out, self.scrap_kg);
        out.push(self.retaliation_pct);
    }

    pub fn decode_from(r: &mut ByteReader<'_>) -> Result<Self, CodecError> {
        let blow_up_pct = r.read_u8()?;
        let burn_items_pct = r.read_u8()?;
        let free_items_pct = r.read_u8()?;
        let scrap_kg = r.read_finite_f32()?;
        let retaliation_pct = r.read_u8()?;
        if blow_up_pct > 100
            || burn_items_pct > 100
            || free_items_pct > 100
            || retaliation_pct > 100
        {
            return Err(CodecError::InvalidValue(
                "VendingDisassemblyPreview percentage exceeds 100",
            ));
        }
        if scrap_kg < 0.0 {
            return Err(CodecError::InvalidValue("scrap_kg must be non-negative"));
        }
        Ok(Self {
            blow_up_pct,
            burn_items_pct,
            free_items_pct,
            scrap_kg,
            retaliation_pct,
        })
    }
}

/// Computes exact deterministic field-disassembly odds for any vending machine.
///
/// Enforces the two strict Issue #35 stat-gated invariants:
/// 1. `blow_up_pct == 0` for any healthy vanilla pawn (non-zero only when severely under-statted:
///    `effective_skill < 6.0`, `tempo < 8.0`, `intact_hands < 2`, or `intact_fingers < 6`).
/// 2. `free_items_pct == 0` and `burn_items_pct == 100` for any vanilla pawn without
///    `AssemblyXp` or tool implants.
pub fn compute_vending_disassembly_chances(
    input: VendingDisassemblyInput,
) -> VendingDisassemblyPreview {
    let breakdown = derive_assembly_skill(input.skill_input);
    compute_vending_disassembly_from_breakdown(
        input.skill_input.tempo,
        breakdown,
        input.kind,
        input.chassis_weight_kg,
    )
}

/// Computes [`VendingDisassemblyPreview`] directly from a pawn's live [`StatTableSnapshot`].
pub fn compute_vending_disassembly_chances_from_stats(
    stats: Option<&StatTableSnapshot>,
    kind: VendingMachineKind,
    chassis_weight_kg: f32,
) -> VendingDisassemblyPreview {
    let (tempo, breakdown) = match stats {
        Some(s) => (
            s.effective(TEMPO).unwrap_or(DEFAULT_TEMPO),
            derive_assembly_skill_from_stats(s),
        ),
        None => (
            DEFAULT_TEMPO,
            derive_assembly_skill(AssemblySkillInput::default()),
        ),
    };
    compute_vending_disassembly_from_breakdown(tempo, breakdown, kind, chassis_weight_kg)
}

fn compute_vending_disassembly_from_breakdown(
    tempo: f32,
    breakdown: AssemblySkillBreakdown,
    kind: VendingMachineKind,
    chassis_weight_kg: f32,
) -> VendingDisassemblyPreview {
    // 1. Blow-up chance: strictly 0% for healthy vanilla pawns; rare (1..=25%) only when
    //    severely under-statted or missing hands/fingers.
    let skill_deficit = (6.0 - breakdown.effective_skill).max(0.0);
    let tempo_deficit = (8.0 - tempo.max(0.0)).max(0.0);
    let hand_deficit = f32::from(2u8.saturating_sub(breakdown.dexterity.intact_hands)) * 4.0
        + f32::from(6u8.saturating_sub(breakdown.dexterity.intact_fingers)) * 0.8;
    let total_deficit = skill_deficit * 1.5 + tempo_deficit * 0.8 + hand_deficit;
    let blow_up_pct = if total_deficit <= 0.0 {
        0
    } else {
        total_deficit.round().clamp(1.0, 25.0) as u8
    };

    // 2. Free-item recovery vs burn chance: strictly 0% free / 100% burn for vanilla pawns
    //    with zero AssemblyXp and zero tool implants.
    let specialization = breakdown.xp_component + breakdown.tool_component;
    let free_items_pct = if specialization <= 0.0 {
        0
    } else {
        let skill_above_vanilla = (breakdown.effective_skill - 9.0).max(0.0);
        let raw = (specialization * 2.4 + skill_above_vanilla * 1.2)
            * breakdown.dexterity.dexterity_factor;
        raw.round().clamp(1.0, 92.0) as u8
    };
    let burn_items_pct = 100u8.saturating_sub(free_items_pct);

    // 3. Hardware chassis scrap yield (rounded to 0.1 kg for clean HUD display).
    let raw_scrap = chassis_weight_kg.max(0.0) * breakdown.recovery_rate;
    let scrap_kg = (raw_scrap * 10.0).round() / 10.0;

    // 4. Megacorp retaliation risk (0% for Ancient, 25..=75% for Living Megacorp).
    let retaliation_pct = match kind {
        VendingMachineKind::Ancient => 0,
        VendingMachineKind::LivingMegacorp => (70.0 - breakdown.effective_skill * 0.8)
            .round()
            .clamp(25.0, 75.0) as u8,
    };

    VendingDisassemblyPreview {
        blow_up_pct,
        burn_items_pct,
        free_items_pct,
        scrap_kg,
        retaliation_pct,
    }
}
