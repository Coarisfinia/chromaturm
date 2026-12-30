//! Pure deterministic derived Assembly/Disassembly skill formula.
//!
//! Dynamically combines:
//! - Pawn's **`Tempo`** baseline stat
//! - **`AssemblyXp`** organic field experience
//! - **Tool implants** (`WRIST_TORCH_HP`, `PRECISION_DRIVER_FINGERS_HP`, `MAGNETIC_CLAMP_HP`,
//!   plus any slice-applied `TOOL_IMPLANT_BONUS` modifier)
//! - **Intact hands & fingers** from `slice-anatomy` (`LeftHand`, `RightHand`, and all 10
//!   individual fingers)

use lib_stat_contract::anatomy::tags as anatomy_tags;
use lib_stat_contract::tags::TEMPO;
use lib_stat_contract::{StatEntrySnapshot, StatKey, StatTableSnapshot, StatTag};

use crate::tags::{
    ASSEMBLY_XP, MAGNETIC_CLAMP_HP, PRECISION_DRIVER_FINGERS_HP, TOOL_IMPLANT_BONUS, WRIST_TORCH_HP,
};

/// Tool bonus granted by an operational Wrist-Torch implant (`WRIST_TORCH_HP > 0`).
pub const WRIST_TORCH_BONUS: f32 = 6.0;
/// Tool bonus granted by operational Precision-Driver Fingers (`PRECISION_DRIVER_FINGERS_HP > 0`).
pub const PRECISION_DRIVER_FINGERS_BONUS: f32 = 5.0;
/// Tool bonus granted by an operational Magnetic Clamp implant (`MAGNETIC_CLAMP_HP > 0`).
pub const MAGNETIC_CLAMP_BONUS: f32 = 4.0;

const DEFAULT_TEMPO: f32 = 15.0;
const MIN_DEXTERITY_FACTOR: f32 = 0.15;
const HAND_WEIGHT: f32 = 0.35;
const FINGER_WEIGHT: f32 = 0.03;

/// Report of a pawn's hand and finger manipulation capability derived from `slice-anatomy`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HandDexterityReport {
    /// Number of intact hands (`0..=2`).
    pub intact_hands: u8,
    /// Number of intact individual fingers (`0..=10`).
    pub intact_fingers: u8,
    /// Combined manipulation multiplier in `0.15..=1.00` (`1.0` when all hands & fingers are
    /// intact at full HP, or when `slice-anatomy` is not mounted).
    pub dexterity_factor: f32,
}

impl Default for HandDexterityReport {
    fn default() -> Self {
        Self {
            intact_hands: 2,
            intact_fingers: 10,
            dexterity_factor: 1.0,
        }
    }
}

/// Pure inputs to the deterministic Assembly/Disassembly skill formula.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AssemblySkillInput {
    pub tempo: f32,
    pub assembly_xp: f32,
    pub tool_implant_bonus: f32,
    pub dexterity: HandDexterityReport,
}

impl Default for AssemblySkillInput {
    fn default() -> Self {
        Self {
            tempo: DEFAULT_TEMPO,
            assembly_xp: 0.0,
            tool_implant_bonus: 0.0,
            dexterity: HandDexterityReport::default(),
        }
    }
}

/// Transparent breakdown of a pawn's derived Assembly/Disassembly skill (ready for UI accordions
/// and `#35` hover previews).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AssemblySkillBreakdown {
    pub tempo_component: f32,
    pub xp_component: f32,
    pub tool_component: f32,
    pub raw_skill: f32,
    pub dexterity: HandDexterityReport,
    /// Final derived Assembly/Disassembly skill in `1.0..=60.0`.
    pub effective_skill: f32,
    /// Material recovery fraction in `0.45..=0.95`.
    pub recovery_rate: f32,
    /// Work speed multiplier in `0.50..=3.00` (higher = fewer work ticks required).
    pub speed_multiplier: f32,
    /// Field assembly quality factor in `0.60..=1.00`.
    pub quality_factor: f32,
}

/// Pure deterministic Assembly/Disassembly skill derivation from explicit inputs.
pub fn derive_assembly_skill(input: AssemblySkillInput) -> AssemblySkillBreakdown {
    let tempo_component = input.tempo.max(0.0) * 0.60;
    let xp_component = input.assembly_xp.clamp(0.0, 100.0) * 0.25;
    let tool_component = input.tool_implant_bonus.clamp(0.0, 30.0);
    let raw_skill = tempo_component + xp_component + tool_component;
    let dex = input
        .dexterity
        .dexterity_factor
        .clamp(MIN_DEXTERITY_FACTOR, 1.0);
    let effective_skill = (raw_skill * dex).clamp(1.0, 60.0);
    let recovery_rate = (0.45 + (effective_skill / 60.0) * 0.50).clamp(0.45, 0.95);
    let speed_multiplier = (0.50 + (effective_skill / 20.0)).clamp(0.50, 3.00);
    let quality_factor = (0.60 + (effective_skill / 60.0) * 0.40).clamp(0.60, 1.00);

    AssemblySkillBreakdown {
        tempo_component,
        xp_component,
        tool_component,
        raw_skill,
        dexterity: HandDexterityReport {
            dexterity_factor: dex,
            ..input.dexterity
        },
        effective_skill,
        recovery_rate,
        speed_multiplier,
        quality_factor,
    }
}

fn find_entry<S: StatTag>(
    stats: &StatTableSnapshot,
    key: StatKey<S>,
) -> Option<&StatEntrySnapshot> {
    stats.entries.iter().find(|e| e.stat_id == key.id())
}

/// Computes a pawn's [`HandDexterityReport`] directly from a [`StatTableSnapshot`].
///
/// Inspects `LeftHand`, `RightHand`, and all 10 individual fingers. If `slice-anatomy`
/// is not mounted (no hand/finger stat entries present), defaults gracefully to intact (`1.0`).
pub fn hand_dexterity_from_stats(stats: &StatTableSnapshot) -> HandDexterityReport {
    let left_hand = find_entry(stats, anatomy_tags::LEFT_HAND);
    let right_hand = find_entry(stats, anatomy_tags::RIGHT_HAND);

    let finger_entries: [Option<&StatEntrySnapshot>; 10] = [
        find_entry(stats, anatomy_tags::LEFT_THUMB),
        find_entry(stats, anatomy_tags::LEFT_INDEX_FINGER),
        find_entry(stats, anatomy_tags::LEFT_MIDDLE_FINGER),
        find_entry(stats, anatomy_tags::LEFT_RING_FINGER),
        find_entry(stats, anatomy_tags::LEFT_PINKY_FINGER),
        find_entry(stats, anatomy_tags::RIGHT_THUMB),
        find_entry(stats, anatomy_tags::RIGHT_INDEX_FINGER),
        find_entry(stats, anatomy_tags::RIGHT_MIDDLE_FINGER),
        find_entry(stats, anatomy_tags::RIGHT_RING_FINGER),
        find_entry(stats, anatomy_tags::RIGHT_PINKY_FINGER),
    ];

    let any_anatomy_present =
        left_hand.is_some() || right_hand.is_some() || finger_entries.iter().any(Option::is_some);
    if !any_anatomy_present {
        return HandDexterityReport::default();
    }

    let mut intact_hands = 0u8;
    let mut intact_fingers = 0u8;
    let mut factor = 0.0_f32;

    for hand_entry in [left_hand, right_hand] {
        let ratio = part_integrity_ratio(hand_entry);
        if ratio > 0.0 {
            intact_hands += 1;
            factor += HAND_WEIGHT * (0.5 + 0.5 * ratio);
        }
    }

    for finger_entry in finger_entries {
        let ratio = part_integrity_ratio(finger_entry);
        if ratio > 0.0 {
            intact_fingers += 1;
            factor += FINGER_WEIGHT * (0.5 + 0.5 * ratio);
        }
    }

    HandDexterityReport {
        intact_hands,
        intact_fingers,
        dexterity_factor: factor.clamp(MIN_DEXTERITY_FACTOR, 1.0),
    }
}

/// Derives a pawn's full [`AssemblySkillBreakdown`] directly from its live [`StatTableSnapshot`].
pub fn derive_assembly_skill_from_stats(stats: &StatTableSnapshot) -> AssemblySkillBreakdown {
    let tempo = stats.effective(TEMPO).unwrap_or(DEFAULT_TEMPO);
    let assembly_xp = stats.effective(ASSEMBLY_XP).unwrap_or(0.0);
    let mut tool_bonus = stats.effective(TOOL_IMPLANT_BONUS).unwrap_or(0.0).max(0.0);

    tool_bonus += tool_implant_contribution(stats, WRIST_TORCH_HP, WRIST_TORCH_BONUS);
    tool_bonus += tool_implant_contribution(
        stats,
        PRECISION_DRIVER_FINGERS_HP,
        PRECISION_DRIVER_FINGERS_BONUS,
    );
    tool_bonus += tool_implant_contribution(stats, MAGNETIC_CLAMP_HP, MAGNETIC_CLAMP_BONUS);

    let dexterity = hand_dexterity_from_stats(stats);
    derive_assembly_skill(AssemblySkillInput {
        tempo,
        assembly_xp,
        tool_implant_bonus: tool_bonus,
        dexterity,
    })
}

fn part_integrity_ratio(entry: Option<&StatEntrySnapshot>) -> f32 {
    let Some(e) = entry else {
        return 1.0;
    };
    if e.effective_value <= 0.0 {
        return 0.0;
    }
    e.normalized.clamp(0.0, 1.0)
}

fn tool_implant_contribution<S: StatTag>(
    stats: &StatTableSnapshot,
    key: StatKey<S>,
    full_bonus: f32,
) -> f32 {
    let Some(entry) = find_entry(stats, key) else {
        return 0.0;
    };
    if entry.effective_value <= 0.0 {
        return 0.0;
    }
    let ratio = entry.normalized.clamp(0.25, 1.0);
    full_bonus * ratio
}
