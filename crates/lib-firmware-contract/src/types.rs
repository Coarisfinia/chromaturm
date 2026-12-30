//! Core Firmware & Signal Ecology enums, records, and Tier 3 `TypedStore` snapshots.

use chromaturm_slice_sdk::{CodecError, EntityId};

use crate::codec::{
    ByteReader, write_entity, write_f32, write_opt_entity, write_opt_u32, write_str,
};

/// Strain of rogue firmware broadcast by wireless emitters or secondary repeaters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
#[repr(u8)]
pub enum FirmwareStrain {
    /// Invasive holographic corporate pop-up spam; repeater-capable.
    #[default]
    ViralAdware = 0,
    /// Involuntary cyber-limb servo spasms; frequent twitch events; repeater-capable.
    ChromeTwitch = 1,
    /// Severe neural bootloader corruption; heavy Bandwidth & Stability drain; repeater-capable.
    CorruptBootloader = 2,
    /// Targeted megacorp signal interference burst; non-repeater.
    CorpJammer = 3,
}

impl FirmwareStrain {
    pub const fn as_u8(self) -> u8 {
        self as u8
    }

    pub const fn from_u8(raw: u8) -> Result<Self, CodecError> {
        match raw {
            0 => Ok(Self::ViralAdware),
            1 => Ok(Self::ChromeTwitch),
            2 => Ok(Self::CorruptBootloader),
            3 => Ok(Self::CorpJammer),
            _ => Err(CodecError::InvalidValue("unknown FirmwareStrain")),
        }
    }

    pub const fn badge_label(self) -> &'static str {
        match self {
            Self::ViralAdware => "ADWARE",
            Self::ChromeTwitch => "TWITCH",
            Self::CorruptBootloader => "BOOTROT",
            Self::CorpJammer => "JAMMER",
        }
    }

    pub const fn display_name(self) -> &'static str {
        match self {
            Self::ViralAdware => "Viral Adware",
            Self::ChromeTwitch => "Chrome Twitch",
            Self::CorruptBootloader => "Corrupt Bootloader",
            Self::CorpJammer => "Corp Jammer",
        }
    }

    /// Severe strains turn infected pawns into short-range secondary wireless repeaters.
    pub const fn is_repeater_capable(self) -> bool {
        matches!(
            self,
            Self::ViralAdware | Self::ChromeTwitch | Self::CorruptBootloader
        )
    }

    /// Persistent `Stability` stat modifier applied while infected (negative).
    pub const fn stability_penalty(self) -> f32 {
        match self {
            Self::ViralAdware => -3.5,
            Self::ChromeTwitch => -5.0,
            Self::CorruptBootloader => -6.5,
            Self::CorpJammer => -4.0,
        }
    }

    /// Persistent `Bandwidth` stat modifier applied while infected (negative).
    pub const fn bandwidth_penalty(self) -> f32 {
        match self {
            Self::ViralAdware => -2.5,
            Self::ChromeTwitch => -3.0,
            Self::CorruptBootloader => -6.0,
            Self::CorpJammer => -4.5,
        }
    }

    /// Number of simulation ticks between deterministic involuntary chrome glitch events.
    pub const fn glitch_interval_ticks(self) -> u64 {
        match self {
            Self::ViralAdware => 8,
            Self::ChromeTwitch => 4,
            Self::CorruptBootloader => 5,
            Self::CorpJammer => 6,
        }
    }

    /// Per-glitch `Stability` base drain applied when a [`crate::ChromeGlitchEvent`] fires.
    pub const fn glitch_stability_drain(self) -> f32 {
        match self {
            Self::ViralAdware => 0.75,
            Self::ChromeTwitch => 1.5,
            Self::CorruptBootloader => 2.0,
            Self::CorpJammer => 1.0,
        }
    }

    pub const fn default_severity(self) -> u8 {
        match self {
            Self::ViralAdware => 2,
            Self::ChromeTwitch => 3,
            Self::CorruptBootloader => 4,
            Self::CorpJammer => 3,
        }
    }
}

/// Origin category of a wireless rogue firmware emitter.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
#[repr(u8)]
pub enum EmitterSourceKind {
    #[default]
    DarknetVault = 0,
    MalfunctioningMachine = 1,
    BlackMarketChrome = 2,
    MegacorpRetaliation = 3,
}

impl EmitterSourceKind {
    pub const fn as_u8(self) -> u8 {
        self as u8
    }

    pub const fn from_u8(raw: u8) -> Result<Self, CodecError> {
        match raw {
            0 => Ok(Self::DarknetVault),
            1 => Ok(Self::MalfunctioningMachine),
            2 => Ok(Self::BlackMarketChrome),
            3 => Ok(Self::MegacorpRetaliation),
            _ => Err(CodecError::InvalidValue("unknown EmitterSourceKind")),
        }
    }

    pub const fn badge_label(self) -> &'static str {
        match self {
            Self::DarknetVault => "DARKNET",
            Self::MalfunctioningMachine => "FAULTY",
            Self::BlackMarketChrome => "SHADY",
            Self::MegacorpRetaliation => "CORP-RETAL",
        }
    }
}

/// Structured reason a firmware patch or overclock command was safely rejected.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum FirmwareActionRejectReason {
    TargetNotFound = 0,
    ActorNotFound = 1,
    NotInfected = 2,
    InsufficientBandwidth = 3,
    OutOfRange = 4,
    AlreadyOverclocked = 5,
    TargetInfected = 6,
    EmitterNotFound = 7,
}

impl FirmwareActionRejectReason {
    pub const fn as_u8(self) -> u8 {
        self as u8
    }

    pub const fn from_u8(raw: u8) -> Result<Self, CodecError> {
        match raw {
            0 => Ok(Self::TargetNotFound),
            1 => Ok(Self::ActorNotFound),
            2 => Ok(Self::NotInfected),
            3 => Ok(Self::InsufficientBandwidth),
            4 => Ok(Self::OutOfRange),
            5 => Ok(Self::AlreadyOverclocked),
            6 => Ok(Self::TargetInfected),
            7 => Ok(Self::EmitterNotFound),
            _ => Err(CodecError::InvalidValue(
                "unknown FirmwareActionRejectReason",
            )),
        }
    }
}

/// Active rogue firmware infection record on a pawn or networked machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ActiveInfection {
    pub strain: FirmwareStrain,
    pub source_emitter: Option<EntityId>,
    pub infected_tick: u64,
    pub severity: u8,
    pub last_glitch_tick: u64,
    pub glitch_count: u32,
}

impl ActiveInfection {
    pub fn encode_into(&self, out: &mut Vec<u8>) {
        out.push(self.strain.as_u8());
        write_opt_entity(out, self.source_emitter);
        out.extend_from_slice(&self.infected_tick.to_le_bytes());
        out.push(self.severity);
        out.extend_from_slice(&self.last_glitch_tick.to_le_bytes());
        out.extend_from_slice(&self.glitch_count.to_le_bytes());
    }

    pub fn decode_from(r: &mut ByteReader<'_>) -> Result<Self, CodecError> {
        let strain = FirmwareStrain::from_u8(r.read_u8()?)?;
        let source_emitter = r.read_opt_entity()?;
        let infected_tick = r.read_u64()?;
        let severity = r.read_u8()?;
        let last_glitch_tick = r.read_u64()?;
        let glitch_count = r.read_u32()?;
        Ok(Self {
            strain,
            source_emitter,
            infected_tick,
            severity,
            last_glitch_tick,
            glitch_count,
        })
    }
}

/// Active timed friendly chrome overclock applied by a high-`Bandwidth` Netrunner.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ActiveOverclock {
    pub overclocker: EntityId,
    pub applied_tick: u64,
    pub expires_tick: u64,
    pub tempo_bonus: f32,
    pub stability_cost: f32,
}

impl ActiveOverclock {
    pub fn encode_into(&self, out: &mut Vec<u8>) {
        write_entity(out, self.overclocker);
        out.extend_from_slice(&self.applied_tick.to_le_bytes());
        out.extend_from_slice(&self.expires_tick.to_le_bytes());
        write_f32(out, self.tempo_bonus);
        write_f32(out, self.stability_cost);
    }

    pub fn decode_from(r: &mut ByteReader<'_>) -> Result<Self, CodecError> {
        let overclocker = r.read_entity()?;
        let applied_tick = r.read_u64()?;
        let expires_tick = r.read_u64()?;
        let tempo_bonus = r.read_finite_f32()?;
        let stability_cost = r.read_finite_f32()?;
        Ok(Self {
            overclocker,
            applied_tick,
            expires_tick,
            tempo_bonus,
            stability_cost,
        })
    }
}

/// Temporary post-patch immunity to a specific [`FirmwareStrain`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StrainImmunity {
    pub strain: FirmwareStrain,
    pub expires_tick: u64,
}

impl StrainImmunity {
    pub fn encode_into(&self, out: &mut Vec<u8>) {
        out.push(self.strain.as_u8());
        out.extend_from_slice(&self.expires_tick.to_le_bytes());
    }

    pub fn decode_from(r: &mut ByteReader<'_>) -> Result<Self, CodecError> {
        let strain = FirmwareStrain::from_u8(r.read_u8()?)?;
        let expires_tick = r.read_u64()?;
        Ok(Self {
            strain,
            expires_tick,
        })
    }
}

/// Snapshot of a registered wireless rogue firmware emitter.
#[derive(Debug, Clone, PartialEq)]
pub struct FirmwareEmitterSnapshot {
    pub emitter_id: EntityId,
    pub source_kind: EmitterSourceKind,
    pub label: String,
    pub strain: FirmwareStrain,
    pub radius_tiles: f32,
    pub signal_strength: u8,
    pub active: bool,
    pub remaining_ttl_ticks: Option<u32>,
    pub infections_caused: u32,
}

impl FirmwareEmitterSnapshot {
    pub fn encode_into(&self, out: &mut Vec<u8>) {
        write_entity(out, self.emitter_id);
        out.push(self.source_kind.as_u8());
        write_str(out, &self.label);
        out.push(self.strain.as_u8());
        write_f32(out, self.radius_tiles);
        out.push(self.signal_strength);
        out.push(u8::from(self.active));
        write_opt_u32(out, self.remaining_ttl_ticks);
        out.extend_from_slice(&self.infections_caused.to_le_bytes());
    }

    pub fn decode_from(r: &mut ByteReader<'_>) -> Result<Self, CodecError> {
        let emitter_id = r.read_entity()?;
        let source_kind = EmitterSourceKind::from_u8(r.read_u8()?)?;
        let label = r.read_str()?;
        let strain = FirmwareStrain::from_u8(r.read_u8()?)?;
        let radius_tiles = r.read_finite_f32()?;
        if radius_tiles < 0.0 {
            return Err(CodecError::InvalidValue("radius_tiles must be >= 0"));
        }
        let signal_strength = r.read_u8()?;
        let active = r.read_bool()?;
        let remaining_ttl_ticks = r.read_opt_u32()?;
        let infections_caused = r.read_u32()?;
        Ok(Self {
            emitter_id,
            source_kind,
            label,
            strain,
            radius_tiles,
            signal_strength,
            active,
            remaining_ttl_ticks,
            infections_caused,
        })
    }
}
