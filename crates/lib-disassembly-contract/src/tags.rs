//! Compile-time zero-sized [`lib_stat_contract::StatKey`] tags for field
//! disassembly, assembly experience, derived skill, and tool implants.

use lib_stat_contract::define_stat_tag;

define_stat_tag!(
    /// Organic field Assembly & Disassembly experience (`0.0..=100.0`, default `0.0`).
    pub struct AssemblyXp = "slice_disassembly:assembly_xp",
    const ASSEMBLY_XP
);

define_stat_tag!(
    /// Live derived Assembly & Disassembly skill (`1.0..=60.0`), dynamically computed
    /// from `Tempo`, `AssemblyXp`, tool implants, and intact hands/fingers.
    pub struct AssemblySkill = "slice_disassembly:assembly_skill",
    const ASSEMBLY_SKILL
);

define_stat_tag!(
    /// Aggregated custom tool-implant bonus (`0.0..=30.0`, default `0.0`) so any slice
    /// can contribute tool bonuses via `ApplyStatModifierCmd`.
    pub struct ToolImplantBonus = "slice_disassembly:tool_implant_bonus",
    const TOOL_IMPLANT_BONUS
);

define_stat_tag!(
    /// Physical durability HP (`0.0..=30.0`, active while `> 0.0`) for the Wrist-Torch
    /// cyberware field cutting & welding tool implant (`+6.0` tool bonus).
    pub struct WristTorchHp = "slice_disassembly:wrist_torch_hp",
    const WRIST_TORCH_HP
);

define_stat_tag!(
    /// Physical durability HP (`0.0..=30.0`, active while `> 0.0`) for Precision-Driver
    /// Finger cyberware (`+5.0` tool bonus).
    pub struct PrecisionDriverFingersHp = "slice_disassembly:precision_driver_fingers_hp",
    const PRECISION_DRIVER_FINGERS_HP
);

define_stat_tag!(
    /// Physical durability HP (`0.0..=30.0`, active while `> 0.0`) for a Magnetic Clamp
    /// forearm stabilizer implant (`+4.0` tool bonus).
    pub struct MagneticClampHp = "slice_disassembly:magnetic_clamp_hp",
    const MAGNETIC_CLAMP_HP
);
