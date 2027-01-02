//! Stat-driven OLED / Holo-Faceplate state descriptor (Architecture Option 2B ONLY:
//! zero vanilla human eyes or eye bionics).

use super::identity::{ConsumerChassisStyle, FaceplateLineage, OledGlyph};

/// Discrete high-level expression mode rendered on a pawn's OLED holo-faceplate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[repr(u8)]
pub enum FaceplateMood {
    #[default]
    Neutral = 0,
    Happy = 1,
    Annoyed = 2,
    Caffeinated = 3,
    Exhausted = 4,
    Glitch = 5,
}

impl FaceplateMood {
    pub const fn as_u8(self) -> u8 {
        self as u8
    }

    pub const fn from_u8(raw: u8) -> Option<Self> {
        match raw {
            0 => Some(Self::Neutral),
            1 => Some(Self::Happy),
            2 => Some(Self::Annoyed),
            3 => Some(Self::Caffeinated),
            4 => Some(Self::Exhausted),
            5 => Some(Self::Glitch),
            _ => None,
        }
    }
}

/// Complete stat-driven OLED holo-faceplate expression, caffeinated pulse, stability-glitch,
/// and physical damage-crack state projected onto a pawn's `HoloFaceplate` socket.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HoloFaceplateState {
    pub mood: FaceplateMood,
    /// Current mood score (`0.0..=100.0`, default `75.0`), driving digital mouth curve & eye slant.
    pub mood_score: f32,
    /// Active caffeine buzz (`0.0..=100.0`), driving hyper-glow magenta accent & widened LED bars.
    pub caffeinated: f32,
    /// Current `Stability` baseline stat (`0.0..=30.0+`), low values trigger horizontal glitch scanlines.
    pub stability: f32,
    /// Physical faceplate damage ratio (`0.0` = pristine `25/25`, `1.0` = destroyed `0/25`).
    pub damage_ratio: f32,
    /// `true` while `HoloFaceplate` (and parent `Head`) have `HP > 0`.
    pub intact: bool,
    /// Hardware lineage (Megacorp Vat vs. Consumer/Street vs. DIY Workshop).
    pub lineage: FaceplateLineage,
    /// Sub-chassis shape used when `lineage == FaceplateLineage::ConsumerStreet`.
    pub consumer_chassis: ConsumerChassisStyle,
    /// Personal persistent emissive OLED glyph/pattern.
    pub glyph: OledGlyph,
    /// Bitmask of `FACEPLATE_MOD_*` modular bolt-ons and weathering cues.
    pub mod_flags: u8,
}

impl Default for HoloFaceplateState {
    fn default() -> Self {
        Self {
            mood: FaceplateMood::Neutral,
            mood_score: 75.0,
            caffeinated: 0.0,
            stability: 15.0,
            damage_ratio: 0.0,
            intact: true,
            lineage: FaceplateLineage::ConsumerStreet,
            consumer_chassis: ConsumerChassisStyle::BulkyCrt,
            glyph: OledGlyph::HorizontalVisorBar,
            mod_flags: 0,
        }
    }
}

impl HoloFaceplateState {
    /// Derives a [`HoloFaceplateState`] strictly from live pawn stats.
    pub fn from_stats(
        mood_score: f32,
        caffeinated: f32,
        stability: f32,
        faceplate_hp: f32,
        faceplate_max_hp: f32,
        intact: bool,
    ) -> Self {
        let max_hp = faceplate_max_hp.max(f32::EPSILON);
        let damage_ratio = if intact {
            (1.0 - (faceplate_hp / max_hp)).clamp(0.0, 1.0)
        } else {
            1.0
        };

        let mood = if stability < 8.0 || damage_ratio >= 0.65 {
            FaceplateMood::Glitch
        } else if caffeinated >= 25.0 {
            FaceplateMood::Caffeinated
        } else if mood_score < 35.0 {
            FaceplateMood::Annoyed
        } else if mood_score < 55.0 {
            FaceplateMood::Exhausted
        } else if mood_score >= 80.0 {
            FaceplateMood::Happy
        } else {
            FaceplateMood::Neutral
        };

        Self {
            mood,
            mood_score: mood_score.clamp(0.0, 100.0),
            caffeinated: caffeinated.clamp(0.0, 100.0),
            stability: stability.max(0.0),
            damage_ratio,
            intact,
            lineage: FaceplateLineage::ConsumerStreet,
            consumer_chassis: ConsumerChassisStyle::BulkyCrt,
            glyph: OledGlyph::HorizontalVisorBar,
            mod_flags: 0,
        }
    }

    pub const fn with_identity(
        mut self,
        lineage: FaceplateLineage,
        consumer_chassis: ConsumerChassisStyle,
        glyph: OledGlyph,
        mod_flags: u8,
    ) -> Self {
        self.lineage = lineage;
        self.consumer_chassis = consumer_chassis;
        self.glyph = glyph;
        self.mod_flags = mod_flags;
        self
    }

    pub const fn has_mod(&self, flag: u8) -> bool {
        (self.mod_flags & flag) != 0
    }

    pub fn is_damaged(&self) -> bool {
        self.intact && self.damage_ratio > 0.02
    }

    pub fn is_glitching(&self) -> bool {
        self.intact
            && (self.mood == FaceplateMood::Glitch
                || self.stability < 10.0
                || self.damage_ratio >= 0.35)
    }

    pub fn is_caffeinated(&self) -> bool {
        self.intact && (self.mood == FaceplateMood::Caffeinated || self.caffeinated >= 25.0)
    }

    /// Returns normalized mouth curvature in `[-1.0, 1.0]` (`+1.0` smile, `-1.0` scowl).
    pub fn mouth_curve(&self) -> f32 {
        match self.mood {
            FaceplateMood::Happy => 0.85,
            FaceplateMood::Caffeinated => 0.60,
            FaceplateMood::Annoyed => -0.85,
            FaceplateMood::Glitch => -0.55,
            FaceplateMood::Exhausted => -0.35,
            FaceplateMood::Neutral => ((self.mood_score - 55.0) / 45.0).clamp(-1.0, 1.0),
        }
    }

    /// Returns the linear emissive RGB glow color for the OLED visor.
    pub fn visor_rgb(&self) -> [f32; 3] {
        if !self.intact {
            return [0.05, 0.05, 0.07];
        }
        if self.is_damaged() {
            // Damaged faceplate (e.g. 14/25 HP) shifts to amber/cracked warning tint.
            return [1.0, 0.56, 0.10];
        }
        match self.mood {
            FaceplateMood::Happy => [0.08, 0.96, 1.0],
            FaceplateMood::Neutral => [0.06, 0.88, 1.0],
            FaceplateMood::Caffeinated => [1.0, 0.14, 0.72],
            FaceplateMood::Exhausted => [0.95, 0.58, 0.14],
            FaceplateMood::Annoyed | FaceplateMood::Glitch => [1.0, 0.16, 0.10],
        }
    }
}
