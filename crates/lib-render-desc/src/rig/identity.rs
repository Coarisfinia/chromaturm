//! Slice-agnostic visual pawn identity descriptors for procedural rigs:
//! faceplate lineages, personal OLED glyphs, configurable 3-color palettes,
//! and silhouette-first headgear/outerwear/posture/gear profiles.

/// Visual & mechanical hardware lineage of a pawn's universal OLED faceplate.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Default,
    serde::Serialize,
    serde::Deserialize,
)]
#[repr(u8)]
pub enum FaceplateLineage {
    /// Sterile seamless dark-glass Megacorp factory-vat faceplate with corporate telemetry.
    MegacorpVat = 0,
    /// Weathered, modded mass-market consumer/street/gang faceplate.
    #[default]
    ConsumerStreet = 1,
    /// Player-made DIY colony workshop faceplate (riveted scrap/acrylic, copper fins, colony crest).
    WorkshopDiy = 2,
}

impl FaceplateLineage {
    pub const ALL: [Self; 3] = [Self::MegacorpVat, Self::ConsumerStreet, Self::WorkshopDiy];

    pub const fn as_u8(self) -> u8 {
        self as u8
    }

    pub const fn from_u8(raw: u8) -> Option<Self> {
        match raw {
            0 => Some(Self::MegacorpVat),
            1 => Some(Self::ConsumerStreet),
            2 => Some(Self::WorkshopDiy),
            _ => None,
        }
    }
}

/// Mass-market chassis sub-style for [`FaceplateLineage::ConsumerStreet`] faceplates.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Default,
    serde::Serialize,
    serde::Deserialize,
)]
#[repr(u8)]
pub enum ConsumerChassisStyle {
    #[default]
    BulkyCrt = 0,
    WelderVisor = 1,
    HalfFaceplate = 2,
    DualLensOptics = 3,
}

impl ConsumerChassisStyle {
    pub const ALL: [Self; 4] = [
        Self::BulkyCrt,
        Self::WelderVisor,
        Self::HalfFaceplate,
        Self::DualLensOptics,
    ];

    pub const fn as_u8(self) -> u8 {
        self as u8
    }

    pub const fn from_u8(raw: u8) -> Option<Self> {
        match raw {
            0 => Some(Self::BulkyCrt),
            1 => Some(Self::WelderVisor),
            2 => Some(Self::HalfFaceplate),
            3 => Some(Self::DualLensOptics),
            _ => None,
        }
    }
}

/// Persistent emissive OLED glyph/pattern rendered on a pawn's faceplate.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Default,
    serde::Serialize,
    serde::Deserialize,
)]
#[repr(u8)]
pub enum OledGlyph {
    #[default]
    HorizontalVisorBar = 0,
    TwinDots = 1,
    GlitchWave = 2,
    Chevron = 3,
    ScrollingTicker = 4,
    CorpBarcode = 5,
    ColonyCrest = 6,
}

impl OledGlyph {
    pub const ALL: [Self; 7] = [
        Self::HorizontalVisorBar,
        Self::TwinDots,
        Self::GlitchWave,
        Self::Chevron,
        Self::ScrollingTicker,
        Self::CorpBarcode,
        Self::ColonyCrest,
    ];

    pub const fn as_u8(self) -> u8 {
        self as u8
    }

    pub const fn from_u8(raw: u8) -> Option<Self> {
        match raw {
            0 => Some(Self::HorizontalVisorBar),
            1 => Some(Self::TwinDots),
            2 => Some(Self::GlitchWave),
            3 => Some(Self::Chevron),
            4 => Some(Self::ScrollingTicker),
            5 => Some(Self::CorpBarcode),
            6 => Some(Self::ColonyCrest),
            _ => None,
        }
    }

    /// Cycles to the next glyph in deterministic order.
    pub const fn next(self) -> Self {
        let idx = (self as usize + 1) % Self::ALL.len();
        Self::ALL[idx]
    }
}

/// Modular faceplate bolt-on & weathering bitflags carried on [`super::HoloFaceplateState`].
pub const FACEPLATE_MOD_ANTENNA_STUB: u8 = 1 << 0;
pub const FACEPLATE_MOD_STATUS_LED_STRIP: u8 = 1 << 1;
pub const FACEPLATE_MOD_FARADAY_MESH: u8 = 1 << 2;
pub const FACEPLATE_MOD_SCRATCHED_LOGO: u8 = 1 << 3;
pub const FACEPLATE_MOD_TAPE_GRAFFITI: u8 = 1 << 4;
pub const FACEPLATE_MOD_BANDANA_TRIM: u8 = 1 << 5;

/// Configurable 3-color sRGB palette (`Primary`, `Secondary`, `Accent`) for a pawn rig.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct PawnPalette {
    /// Main outerwear/jacket & chassis shell color (sRGB `0..=255`).
    pub primary: [u8; 3],
    /// Trim, underlayer, straps & pack highlight color (sRGB `0..=255`).
    pub secondary: [u8; 3],
    /// Emissive OLED faceplate glow, LED strips & HUD portrait badge color (sRGB `0..=255`).
    pub accent: [u8; 3],
}

impl Default for PawnPalette {
    fn default() -> Self {
        Self {
            primary: [52, 74, 108],
            secondary: [188, 146, 68],
            accent: [24, 232, 255],
        }
    }
}

impl PawnPalette {
    pub const fn new(primary: [u8; 3], secondary: [u8; 3], accent: [u8; 3]) -> Self {
        Self {
            primary,
            secondary,
            accent,
        }
    }

    /// Converts an sRGB `[u8; 3]` triplet into linear `[f32; 3]` for lighting & shader tinting.
    pub fn srgb_to_linear(rgb: [u8; 3]) -> [f32; 3] {
        let conv = |c: u8| {
            let s = f32::from(c) / 255.0;
            if s <= 0.04045 {
                s / 12.92
            } else {
                ((s + 0.055) / 1.055).powf(2.4)
            }
        };
        [conv(rgb[0]), conv(rgb[1]), conv(rgb[2])]
    }
}

/// Headgear & hair silhouette variant for tower-zoom readability.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Default,
    serde::Serialize,
    serde::Deserialize,
)]
#[repr(u8)]
pub enum HeadgearStyle {
    #[default]
    None = 0,
    Hood = 1,
    Mohawk = 2,
    Ponytail = 3,
    Beanie = 4,
    CommsAntenna = 5,
    Hardhat = 6,
    CorpHelmet = 7,
}

impl HeadgearStyle {
    pub const ALL: [Self; 8] = [
        Self::None,
        Self::Hood,
        Self::Mohawk,
        Self::Ponytail,
        Self::Beanie,
        Self::CommsAntenna,
        Self::Hardhat,
        Self::CorpHelmet,
    ];

    pub const fn as_u8(self) -> u8 {
        self as u8
    }

    pub const fn from_u8(raw: u8) -> Option<Self> {
        match raw {
            0 => Some(Self::None),
            1 => Some(Self::Hood),
            2 => Some(Self::Mohawk),
            3 => Some(Self::Ponytail),
            4 => Some(Self::Beanie),
            5 => Some(Self::CommsAntenna),
            6 => Some(Self::Hardhat),
            7 => Some(Self::CorpHelmet),
            _ => None,
        }
    }
}

/// Outerwear silhouette cut rendered onto the torso/legs of the procedural rig.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Default,
    serde::Serialize,
    serde::Deserialize,
)]
#[repr(u8)]
pub enum OuterwearStyle {
    #[default]
    Standard = 0,
    Trenchcoat = 1,
    CroppedBomber = 2,
    BulkyHazmat = 3,
    SleekCorpJumpsuit = 4,
}

impl OuterwearStyle {
    pub const ALL: [Self; 5] = [
        Self::Standard,
        Self::Trenchcoat,
        Self::CroppedBomber,
        Self::BulkyHazmat,
        Self::SleekCorpJumpsuit,
    ];

    pub const fn as_u8(self) -> u8 {
        self as u8
    }

    pub const fn from_u8(raw: u8) -> Option<Self> {
        match raw {
            0 => Some(Self::Standard),
            1 => Some(Self::Trenchcoat),
            2 => Some(Self::CroppedBomber),
            3 => Some(Self::BulkyHazmat),
            4 => Some(Self::SleekCorpJumpsuit),
            _ => None,
        }
    }
}

/// Subtle build & posture silhouette modifier.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Default,
    serde::Serialize,
    serde::Deserialize,
)]
#[repr(u8)]
pub enum PostureStyle {
    #[default]
    Standard = 0,
    SlouchedNetrunner = 1,
    BroadBruiser = 2,
    WiryRunner = 3,
}

impl PostureStyle {
    pub const ALL: [Self; 4] = [
        Self::Standard,
        Self::SlouchedNetrunner,
        Self::BroadBruiser,
        Self::WiryRunner,
    ];

    pub const fn as_u8(self) -> u8 {
        self as u8
    }

    pub const fn from_u8(raw: u8) -> Option<Self> {
        match raw {
            0 => Some(Self::Standard),
            1 => Some(Self::SlouchedNetrunner),
            2 => Some(Self::BroadBruiser),
            3 => Some(Self::WiryRunner),
            _ => None,
        }
    }
}

/// Visible gear & jury-rig silhouette bitflags projected onto the procedural pawn rig.
pub const SILHOUETTE_GEAR_SLUNG_RIFLE: u8 = 1 << 0;
pub const SILHOUETTE_GEAR_NETRUNNER_DECK: u8 = 1 << 1;
pub const SILHOUETTE_GEAR_BACKPACK_POUCHES: u8 = 1 << 2;
pub const SILHOUETTE_GEAR_JURY_RIG_PROSTHETIC: u8 = 1 << 3;
pub const SILHOUETTE_GEAR_TEAM_LEAD_CREST: u8 = 1 << 4;

/// Complete silhouette-first differentiation descriptor for a pawn rig.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct SilhouetteProfile {
    pub headgear: HeadgearStyle,
    pub outerwear: OuterwearStyle,
    pub posture: PostureStyle,
    /// Height multiplier (`0.90..=1.10`, default `1.0`).
    pub height_scale: f32,
    /// Shoulder/torso width multiplier (`0.86..=1.16`, default `1.0`).
    pub shoulder_scale: f32,
    /// Bitmask of `SILHOUETTE_GEAR_*` visible carry/gear & `#31` jury-rig flags.
    pub gear_flags: u8,
}

impl Default for SilhouetteProfile {
    fn default() -> Self {
        Self {
            headgear: HeadgearStyle::None,
            outerwear: OuterwearStyle::Standard,
            posture: PostureStyle::Standard,
            height_scale: 1.0,
            shoulder_scale: 1.0,
            gear_flags: 0,
        }
    }
}

impl SilhouetteProfile {
    pub fn clamped(mut self) -> Self {
        self.height_scale = if self.height_scale.is_finite() {
            self.height_scale.clamp(0.90, 1.10)
        } else {
            1.0
        };
        self.shoulder_scale = if self.shoulder_scale.is_finite() {
            self.shoulder_scale.clamp(0.86, 1.16)
        } else {
            1.0
        };
        self
    }

    pub const fn has_gear(self, flag: u8) -> bool {
        (self.gear_flags & flag) != 0
    }
}
