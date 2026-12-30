//! Deterministic cyberpunk name generator and tick-derived cyberpunk calendar formatter.
//!
//! Zero OS entropy, zero `HashMap`/`HashSet` — pure SplitMix64 mixing over
//! `(seed, EntityId, EntityArchetype)` so every entity receives an identical,
//! persistent cyberpunk identity across runs, platforms, and reloads.

use chromaturm_slice_sdk::{CodecError, EntityId, fnv1a_64_str};

/// Default deterministic seed for `slice-provenance`'s name registry.
pub const DEFAULT_NAME_SEED: u64 = 0xC4B3_2077_9001_0031;

/// Number of simulation ticks per cyberpunk calendar day.
pub const TICKS_PER_CYBER_DAY: u64 = 100;

/// Number of sub-days per cycle (`26` letters `'a'..='z'` x `10` digits `0..=9`).
const DAYS_PER_CYCLE: u64 = 260;

const CORP_NAMES: &[&str] = &[
    "Fibblecorp",
    "Kuroda",
    "Vexel",
    "OmniGrid",
    "NyxTek",
    "ChromaDyne",
    "ZedSynth",
    "HelixCorp",
    "AegisNet",
    "VoltCorp",
    "MireTek",
    "Kestrel",
];

const DRONE_GIVEN_NAMES: &[&str] = &[
    "Herbert", "Gideon", "Clive", "Mabel", "Otis", "Barnaby", "Norma", "Percy", "Ethel", "Walter",
    "Agnes", "Rupert",
];

const PAWN_FIRST_NAMES: &[&str] = &[
    "Kira", "Vex", "Juno", "Dex", "Mina", "Soren", "Tala", "Riku", "Nyx", "Bram", "Zora", "Kael",
];

const PAWN_HANDLES: &[&str] = &[
    "Wire", "Spark", "Chrome", "Flux", "Glitch", "Coil", "Pulse", "Rivet", "Shard", "Trace",
    "Patch", "Volt",
];

const VENDING_MODELS: &[&str] = &[
    "NoodleTron",
    "FizzCore",
    "SynthDispenser",
    "RamenMatic",
    "CaffBox",
    "SlurpUnit",
];

const TURRET_MODELS: &[&str] = &[
    "Sentinel", "Watchdog", "Viper", "Aegis", "Rampart", "Bastion",
];

const SALVAGE_PARTS: &[&str] = &[
    "Actuator",
    "Servo-Limb",
    "Hydra-Piston",
    "Conduit-Arm",
    "Gyro-Joint",
    "Torque-Strut",
];

const EQUIPMENT_TIERS: &[&str] = &[
    "Mk-II",
    "Mk-IV",
    "Street-Spec",
    "Corp-Issue",
    "Patchwork",
    "Surplus",
];

const MACHINE_MODELS: &[&str] = &[
    "Fabricator",
    "Relay",
    "Condenser",
    "Router",
    "Cooler",
    "Dynamo",
];

/// Strictly typed entity archetype guiding deterministic cyberpunk name generation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
#[repr(u8)]
pub enum EntityArchetype {
    #[default]
    Pawn = 0,
    SecurityDrone = 1,
    Corporation = 2,
    VendingMachine = 3,
    Turret = 4,
    SalvagedPart = 5,
    Equipment = 6,
    Machine = 7,
}

impl EntityArchetype {
    pub const fn as_u8(self) -> u8 {
        self as u8
    }

    pub const fn from_u8(raw: u8) -> Result<Self, CodecError> {
        match raw {
            0 => Ok(Self::Pawn),
            1 => Ok(Self::SecurityDrone),
            2 => Ok(Self::Corporation),
            3 => Ok(Self::VendingMachine),
            4 => Ok(Self::Turret),
            5 => Ok(Self::SalvagedPart),
            6 => Ok(Self::Equipment),
            7 => Ok(Self::Machine),
            _ => Err(CodecError::InvalidValue("unknown EntityArchetype")),
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Pawn => "Runner",
            Self::SecurityDrone => "Security Drone",
            Self::Corporation => "Corporation",
            Self::VendingMachine => "Vending Unit",
            Self::Turret => "Turret",
            Self::SalvagedPart => "Salvage Part",
            Self::Equipment => "Equipment",
            Self::Machine => "Machine",
        }
    }
}

/// Deterministic SplitMix64 mixing step (zero external RNG dependencies).
const fn splitmix64(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}

/// Generates a deterministic, human-readable cyberpunk name from `(seed, entity, archetype)`
/// plus an optional corporation hint (e.g. `"Fibblecorp Security Drone Herbert"`).
pub fn generate_cyberpunk_name(
    seed: u64,
    entity: EntityId,
    archetype: EntityArchetype,
    corp_hint: Option<&str>,
) -> String {
    let base = seed
        ^ entity.to_u64().wrapping_mul(0xD6E8_FEB8_6659_FD93)
        ^ ((archetype.as_u8() as u64).wrapping_add(1) << 56);
    let h1 = splitmix64(base);
    let h2 = splitmix64(h1 ^ 0xA076_1D64_78BD_642F);
    let h3 = splitmix64(h2 ^ corp_hint.map_or(0, fnv1a_64_str));

    let corp = corp_hint
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(CORP_NAMES[(h1 as usize) % CORP_NAMES.len()]);

    match archetype {
        EntityArchetype::Pawn => {
            let first = PAWN_FIRST_NAMES[(h1 as usize) % PAWN_FIRST_NAMES.len()];
            let handle = PAWN_HANDLES[(h2 as usize) % PAWN_HANDLES.len()];
            format!("{first} \"{handle}\"")
        }
        EntityArchetype::SecurityDrone => {
            let given = DRONE_GIVEN_NAMES[(h2 as usize) % DRONE_GIVEN_NAMES.len()];
            format!("{corp} Security Drone {given}")
        }
        EntityArchetype::Corporation => {
            format!("{corp} Holdings")
        }
        EntityArchetype::VendingMachine => {
            let model = VENDING_MODELS[(h2 as usize) % VENDING_MODELS.len()];
            let serial = (h3 % 90) + 10;
            format!("{corp} {model}-{serial:02}")
        }
        EntityArchetype::Turret => {
            let model = TURRET_MODELS[(h2 as usize) % TURRET_MODELS.len()];
            let given = DRONE_GIVEN_NAMES[(h3 as usize) % DRONE_GIVEN_NAMES.len()];
            format!("{corp} {model} Turret {given}")
        }
        EntityArchetype::SalvagedPart => {
            let part = SALVAGE_PARTS[(h2 as usize) % SALVAGE_PARTS.len()];
            let serial = (h3 % 90) + 10;
            format!("{corp} {part} #{serial:02}")
        }
        EntityArchetype::Equipment => {
            let tier = EQUIPMENT_TIERS[(h2 as usize) % EQUIPMENT_TIERS.len()];
            let serial = (h3 % 90) + 10;
            format!("{tier} {corp} Unit #{serial:02}")
        }
        EntityArchetype::Machine => {
            let model = MACHINE_MODELS[(h2 as usize) % MACHINE_MODELS.len()];
            let serial = (h3 % 90) + 10;
            format!("{corp} {model} #{serial:02}")
        }
    }
}

/// Formats a simulation `tick` into a deterministic cyberpunk calendar day string
/// (`"day <cycle><letter><digit>"`, e.g. `"day 3z5"`, `"day 4a1"`, `"day 4a2"`).
pub fn format_cyberpunk_day(tick: u64) -> String {
    let day_index = tick / TICKS_PER_CYBER_DAY;
    let cycle = (day_index / DAYS_PER_CYCLE) + 1;
    let rem = day_index % DAYS_PER_CYCLE;
    let letter = (b'a' + (rem / 10) as u8) as char;
    let digit = rem % 10;
    format!("day {cycle}{letter}{digit}")
}

/// Computes the starting simulation tick corresponding to a cyberpunk day code
/// `(cycle >= 1, sector 'a'..='z', sub 0..=9)` — handy for deterministic tests and lore seeding.
pub const fn cyberpunk_day_tick(cycle: u64, sector: char, sub: u64) -> u64 {
    let c = if cycle == 0 { 0 } else { cycle - 1 };
    let letter_idx = match sector {
        'a'..='z' => (sector as u64) - ('a' as u64),
        'A'..='Z' => (sector as u64) - ('A' as u64),
        _ => 0,
    };
    let d = if sub > 9 { 9 } else { sub };
    (c * DAYS_PER_CYCLE + letter_idx * 10 + d) * TICKS_PER_CYBER_DAY
}
