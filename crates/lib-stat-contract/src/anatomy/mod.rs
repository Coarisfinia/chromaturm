//! Strictly typed hierarchical anatomy tree & body-part stat topology (`BodyPartId`).
//!
//! Zero arbitrary string IDs:
//! - Rooted at [`BodyPartId::Torso`].
//! - Internal organs attach to their host (`Heart`, `Lungs`, `Liver`, `Stomach`, `Kidneys`,
//!   `Spine` on `Torso`; `Brain` on `Head`).
//! - `Head` carries [`BodyPartId::HoloFaceplate`] (OLED/holo faceplate; zero vanilla human eyes —
//!   optical/sensory augments attach to `HoloFaceplate`), `LeftEar`, `RightEar`, `Nose`, `Mouth`.
//! - Both arms terminate in hands with 5 individual fingers each; both legs terminate in feet
//!   with 5 individual toes each (42 body parts total).
//! - Any future organ or cyberware replacement can attach to any body part via
//!   [`crate::StatDefinition::parent_stat_id`].

pub mod tags;

use chromaturm_slice_sdk::CodecError;

use crate::StatId;

/// Classification of a body part in Chromaturm's anatomy hierarchy.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u8)]
pub enum BodyPartKind {
    /// Structural trunk or limb segment (`Torso`, `Head`, `Arm`, `Hand`, `Leg`, `Foot`).
    Structural = 0,
    /// Internal organ hosted inside a parent body part (`Heart`, `Lungs`, `Brain`, etc.).
    InternalOrgan = 1,
    /// OLED/holo faceplate on the `Head` (replaces vanilla eyes; hosts optical/sensory augments).
    Faceplate = 2,
    /// External sensory/facial feature (`LeftEar`, `RightEar`, `Nose`, `Mouth`).
    Sensory = 3,
    /// Individual finger or toe attached to a `Hand` or `Foot`.
    Digit = 4,
}

impl BodyPartKind {
    pub const fn tag_label(self) -> &'static str {
        match self {
            Self::Structural => "anatomy:structural",
            Self::InternalOrgan => "anatomy:organ",
            Self::Faceplate => "anatomy:faceplate",
            Self::Sensory => "anatomy:sensory",
            Self::Digit => "anatomy:digit",
        }
    }
}

/// Strictly typed identifier for all 42 body parts, organs, faceplate, and digits in
/// Chromaturm's hierarchical pawn anatomy tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u8)]
pub enum BodyPartId {
    // Root
    Torso = 0,
    // Internal organs attached to Torso
    Heart = 1,
    Lungs = 2,
    Liver = 3,
    Stomach = 4,
    Kidneys = 5,
    Spine = 6,
    // Head & children
    Head = 7,
    HoloFaceplate = 8,
    LeftEar = 9,
    RightEar = 10,
    Nose = 11,
    Mouth = 12,
    Brain = 13,
    // Left Arm chain
    LeftArm = 14,
    LeftHand = 15,
    LeftThumb = 16,
    LeftIndexFinger = 17,
    LeftMiddleFinger = 18,
    LeftRingFinger = 19,
    LeftPinkyFinger = 20,
    // Right Arm chain
    RightArm = 21,
    RightHand = 22,
    RightThumb = 23,
    RightIndexFinger = 24,
    RightMiddleFinger = 25,
    RightRingFinger = 26,
    RightPinkyFinger = 27,
    // Left Leg chain
    LeftLeg = 28,
    LeftFoot = 29,
    LeftBigToe = 30,
    LeftSecondToe = 31,
    LeftMiddleToe = 32,
    LeftFourthToe = 33,
    LeftPinkyToe = 34,
    // Right Leg chain
    RightLeg = 35,
    RightFoot = 36,
    RightBigToe = 37,
    RightSecondToe = 38,
    RightMiddleToe = 39,
    RightFourthToe = 40,
    RightPinkyToe = 41,
}

impl BodyPartId {
    /// Total number of canonical body parts in the anatomy tree.
    pub const COUNT: usize = 42;

    /// All 42 body parts in strict parent-before-child topological order.
    pub const ALL: [Self; Self::COUNT] = [
        Self::Torso,
        Self::Heart,
        Self::Lungs,
        Self::Liver,
        Self::Stomach,
        Self::Kidneys,
        Self::Spine,
        Self::Head,
        Self::HoloFaceplate,
        Self::LeftEar,
        Self::RightEar,
        Self::Nose,
        Self::Mouth,
        Self::Brain,
        Self::LeftArm,
        Self::LeftHand,
        Self::LeftThumb,
        Self::LeftIndexFinger,
        Self::LeftMiddleFinger,
        Self::LeftRingFinger,
        Self::LeftPinkyFinger,
        Self::RightArm,
        Self::RightHand,
        Self::RightThumb,
        Self::RightIndexFinger,
        Self::RightMiddleFinger,
        Self::RightRingFinger,
        Self::RightPinkyFinger,
        Self::LeftLeg,
        Self::LeftFoot,
        Self::LeftBigToe,
        Self::LeftSecondToe,
        Self::LeftMiddleToe,
        Self::LeftFourthToe,
        Self::LeftPinkyToe,
        Self::RightLeg,
        Self::RightFoot,
        Self::RightBigToe,
        Self::RightSecondToe,
        Self::RightMiddleToe,
        Self::RightFourthToe,
        Self::RightPinkyToe,
    ];

    pub const fn as_u8(self) -> u8 {
        self as u8
    }

    pub const fn from_u8(raw: u8) -> Result<Self, CodecError> {
        let idx = raw as usize;
        if idx < Self::COUNT {
            Ok(Self::ALL[idx])
        } else {
            Err(CodecError::InvalidValue("unknown BodyPartId discriminant"))
        }
    }

    /// Returns the immediate parent body part (`None` strictly for [`BodyPartId::Torso`]).
    pub const fn parent(self) -> Option<Self> {
        match self {
            Self::Torso => None,
            Self::Heart
            | Self::Lungs
            | Self::Liver
            | Self::Stomach
            | Self::Kidneys
            | Self::Spine
            | Self::Head
            | Self::LeftArm
            | Self::RightArm
            | Self::LeftLeg
            | Self::RightLeg => Some(Self::Torso),
            Self::HoloFaceplate
            | Self::LeftEar
            | Self::RightEar
            | Self::Nose
            | Self::Mouth
            | Self::Brain => Some(Self::Head),
            Self::LeftHand => Some(Self::LeftArm),
            Self::LeftThumb
            | Self::LeftIndexFinger
            | Self::LeftMiddleFinger
            | Self::LeftRingFinger
            | Self::LeftPinkyFinger => Some(Self::LeftHand),
            Self::RightHand => Some(Self::RightArm),
            Self::RightThumb
            | Self::RightIndexFinger
            | Self::RightMiddleFinger
            | Self::RightRingFinger
            | Self::RightPinkyFinger => Some(Self::RightHand),
            Self::LeftFoot => Some(Self::LeftLeg),
            Self::LeftBigToe
            | Self::LeftSecondToe
            | Self::LeftMiddleToe
            | Self::LeftFourthToe
            | Self::LeftPinkyToe => Some(Self::LeftFoot),
            Self::RightFoot => Some(Self::RightLeg),
            Self::RightBigToe
            | Self::RightSecondToe
            | Self::RightMiddleToe
            | Self::RightFourthToe
            | Self::RightPinkyToe => Some(Self::RightFoot),
        }
    }

    /// Returns the parent's deterministic [`StatId`], if this part has a parent.
    pub const fn parent_stat_id(self) -> Option<StatId> {
        match self.parent() {
            Some(p) => Some(p.stat_id()),
            None => None,
        }
    }

    /// Returns the classification of this body part.
    pub const fn kind(self) -> BodyPartKind {
        match self {
            Self::Torso
            | Self::Head
            | Self::LeftArm
            | Self::LeftHand
            | Self::RightArm
            | Self::RightHand
            | Self::LeftLeg
            | Self::LeftFoot
            | Self::RightLeg
            | Self::RightFoot => BodyPartKind::Structural,
            Self::Heart
            | Self::Lungs
            | Self::Liver
            | Self::Stomach
            | Self::Kidneys
            | Self::Spine
            | Self::Brain => BodyPartKind::InternalOrgan,
            Self::HoloFaceplate => BodyPartKind::Faceplate,
            Self::LeftEar | Self::RightEar | Self::Nose | Self::Mouth => BodyPartKind::Sensory,
            Self::LeftThumb
            | Self::LeftIndexFinger
            | Self::LeftMiddleFinger
            | Self::LeftRingFinger
            | Self::LeftPinkyFinger
            | Self::RightThumb
            | Self::RightIndexFinger
            | Self::RightMiddleFinger
            | Self::RightRingFinger
            | Self::RightPinkyFinger
            | Self::LeftBigToe
            | Self::LeftSecondToe
            | Self::LeftMiddleToe
            | Self::LeftFourthToe
            | Self::LeftPinkyToe
            | Self::RightBigToe
            | Self::RightSecondToe
            | Self::RightMiddleToe
            | Self::RightFourthToe
            | Self::RightPinkyToe => BodyPartKind::Digit,
        }
    }

    pub const fn is_internal_organ(self) -> bool {
        matches!(self.kind(), BodyPartKind::InternalOrgan)
    }

    /// Canonical `slice_anatomy:<part>` stat identifier.
    pub const fn canonical_name(self) -> &'static str {
        match self {
            Self::Torso => "slice_anatomy:torso",
            Self::Heart => "slice_anatomy:heart",
            Self::Lungs => "slice_anatomy:lungs",
            Self::Liver => "slice_anatomy:liver",
            Self::Stomach => "slice_anatomy:stomach",
            Self::Kidneys => "slice_anatomy:kidneys",
            Self::Spine => "slice_anatomy:spine",
            Self::Head => "slice_anatomy:head",
            Self::HoloFaceplate => "slice_anatomy:holo_faceplate",
            Self::LeftEar => "slice_anatomy:left_ear",
            Self::RightEar => "slice_anatomy:right_ear",
            Self::Nose => "slice_anatomy:nose",
            Self::Mouth => "slice_anatomy:mouth",
            Self::Brain => "slice_anatomy:brain",
            Self::LeftArm => "slice_anatomy:left_arm",
            Self::LeftHand => "slice_anatomy:left_hand",
            Self::LeftThumb => "slice_anatomy:left_thumb",
            Self::LeftIndexFinger => "slice_anatomy:left_index_finger",
            Self::LeftMiddleFinger => "slice_anatomy:left_middle_finger",
            Self::LeftRingFinger => "slice_anatomy:left_ring_finger",
            Self::LeftPinkyFinger => "slice_anatomy:left_pinky_finger",
            Self::RightArm => "slice_anatomy:right_arm",
            Self::RightHand => "slice_anatomy:right_hand",
            Self::RightThumb => "slice_anatomy:right_thumb",
            Self::RightIndexFinger => "slice_anatomy:right_index_finger",
            Self::RightMiddleFinger => "slice_anatomy:right_middle_finger",
            Self::RightRingFinger => "slice_anatomy:right_ring_finger",
            Self::RightPinkyFinger => "slice_anatomy:right_pinky_finger",
            Self::LeftLeg => "slice_anatomy:left_leg",
            Self::LeftFoot => "slice_anatomy:left_foot",
            Self::LeftBigToe => "slice_anatomy:left_big_toe",
            Self::LeftSecondToe => "slice_anatomy:left_second_toe",
            Self::LeftMiddleToe => "slice_anatomy:left_middle_toe",
            Self::LeftFourthToe => "slice_anatomy:left_fourth_toe",
            Self::LeftPinkyToe => "slice_anatomy:left_pinky_toe",
            Self::RightLeg => "slice_anatomy:right_leg",
            Self::RightFoot => "slice_anatomy:right_foot",
            Self::RightBigToe => "slice_anatomy:right_big_toe",
            Self::RightSecondToe => "slice_anatomy:right_second_toe",
            Self::RightMiddleToe => "slice_anatomy:right_middle_toe",
            Self::RightFourthToe => "slice_anatomy:right_fourth_toe",
            Self::RightPinkyToe => "slice_anatomy:right_pinky_toe",
        }
    }

    /// Deterministic compile-time [`StatId`] for this body part's durability HP stat.
    pub const fn stat_id(self) -> StatId {
        const IDS: [StatId; BodyPartId::COUNT] = {
            let mut ids = [StatId(0); BodyPartId::COUNT];
            let mut i = 0;
            while i < BodyPartId::COUNT {
                ids[i] = StatId::from_canonical_name(BodyPartId::ALL[i].canonical_name());
                i += 1;
            }
            ids
        };
        IDS[self as usize]
    }

    /// Player-facing HUD display name.
    pub const fn display_name(self) -> &'static str {
        match self {
            Self::Torso => "Torso",
            Self::Heart => "Heart",
            Self::Lungs => "Lungs",
            Self::Liver => "Liver",
            Self::Stomach => "Stomach",
            Self::Kidneys => "Kidneys",
            Self::Spine => "Spine",
            Self::Head => "Head",
            Self::HoloFaceplate => "Holo Faceplate",
            Self::LeftEar => "Left Ear",
            Self::RightEar => "Right Ear",
            Self::Nose => "Nose",
            Self::Mouth => "Mouth",
            Self::Brain => "Brain",
            Self::LeftArm => "Left Arm",
            Self::LeftHand => "Left Hand",
            Self::LeftThumb => "Left Thumb",
            Self::LeftIndexFinger => "Left Index Finger",
            Self::LeftMiddleFinger => "Left Middle Finger",
            Self::LeftRingFinger => "Left Ring Finger",
            Self::LeftPinkyFinger => "Left Pinky Finger",
            Self::RightArm => "Right Arm",
            Self::RightHand => "Right Hand",
            Self::RightThumb => "Right Thumb",
            Self::RightIndexFinger => "Right Index Finger",
            Self::RightMiddleFinger => "Right Middle Finger",
            Self::RightRingFinger => "Right Ring Finger",
            Self::RightPinkyFinger => "Right Pinky Finger",
            Self::LeftLeg => "Left Leg",
            Self::LeftFoot => "Left Foot",
            Self::LeftBigToe => "Left Big Toe",
            Self::LeftSecondToe => "Left Second Toe",
            Self::LeftMiddleToe => "Left Middle Toe",
            Self::LeftFourthToe => "Left Fourth Toe",
            Self::LeftPinkyToe => "Left Pinky Toe",
            Self::RightLeg => "Right Leg",
            Self::RightFoot => "Right Foot",
            Self::RightBigToe => "Right Big Toe",
            Self::RightSecondToe => "Right Second Toe",
            Self::RightMiddleToe => "Right Middle Toe",
            Self::RightFourthToe => "Right Fourth Toe",
            Self::RightPinkyToe => "Right Pinky Toe",
        }
    }

    /// Maximum physical durability HP (`0.0..=max_hp`) for this body part.
    pub const fn max_hp(self) -> f32 {
        match self {
            Self::Torso => 60.0,
            Self::Head | Self::LeftLeg | Self::RightLeg => 40.0,
            Self::Spine | Self::LeftArm | Self::RightArm => 35.0,
            Self::Heart
            | Self::Lungs
            | Self::Liver
            | Self::Stomach
            | Self::Kidneys
            | Self::Brain
            | Self::HoloFaceplate => 25.0,
            Self::LeftFoot | Self::RightFoot => 22.0,
            Self::LeftHand | Self::RightHand => 20.0,
            Self::LeftEar | Self::RightEar | Self::Nose | Self::Mouth => 12.0,
            Self::LeftThumb
            | Self::LeftIndexFinger
            | Self::LeftMiddleFinger
            | Self::LeftRingFinger
            | Self::LeftPinkyFinger
            | Self::RightThumb
            | Self::RightIndexFinger
            | Self::RightMiddleFinger
            | Self::RightRingFinger
            | Self::RightPinkyFinger
            | Self::LeftBigToe
            | Self::LeftSecondToe
            | Self::LeftMiddleToe
            | Self::LeftFourthToe
            | Self::LeftPinkyToe
            | Self::RightBigToe
            | Self::RightSecondToe
            | Self::RightMiddleToe
            | Self::RightFourthToe
            | Self::RightPinkyToe => 8.0,
        }
    }

    /// Resolves a [`StatId`] back to its [`BodyPartId`], if it belongs to the anatomy tree.
    pub fn from_stat_id(id: StatId) -> Option<Self> {
        Self::ALL.into_iter().find(|part| part.stat_id() == id)
    }

    /// Returns `true` if `self` is a strict descendant of `ancestor`.
    pub fn is_descendant_of(self, ancestor: Self) -> bool {
        let mut cursor = self.parent();
        while let Some(parent) = cursor {
            if parent == ancestor {
                return true;
            }
            cursor = parent.parent();
        }
        false
    }

    /// Returns all strict descendants of `self` in topological parent-before-child order.
    pub fn descendants(self) -> Vec<Self> {
        Self::ALL
            .into_iter()
            .filter(|part| part.is_descendant_of(self))
            .collect()
    }
}
