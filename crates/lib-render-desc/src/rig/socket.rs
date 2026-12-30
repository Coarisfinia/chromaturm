//! Strictly typed anatomical sockets and 3-tier dynamic anchor model
//! (`bone_origin`, `outer_skin_point`, `outermost_layer_point`).
//!
//! Aligned 1:1 with the 35 external body parts in `lib-stat-contract::BodyPartId`
//! (internal organs have no external rig socket).

use super::layout::default_socket_layout;

/// Strictly typed external anatomical socket identifier for procedural pawn rigs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u8)]
pub enum SocketId {
    Torso = 0,
    Head = 1,
    HoloFaceplate = 2,
    LeftEar = 3,
    RightEar = 4,
    Nose = 5,
    Mouth = 6,
    LeftArm = 7,
    LeftHand = 8,
    LeftThumb = 9,
    LeftIndexFinger = 10,
    LeftMiddleFinger = 11,
    LeftRingFinger = 12,
    LeftPinkyFinger = 13,
    RightArm = 14,
    RightHand = 15,
    RightThumb = 16,
    RightIndexFinger = 17,
    RightMiddleFinger = 18,
    RightRingFinger = 19,
    RightPinkyFinger = 20,
    LeftLeg = 21,
    LeftFoot = 22,
    LeftBigToe = 23,
    LeftSecondToe = 24,
    LeftMiddleToe = 25,
    LeftFourthToe = 26,
    LeftPinkyToe = 27,
    RightLeg = 28,
    RightFoot = 29,
    RightBigToe = 30,
    RightSecondToe = 31,
    RightMiddleToe = 32,
    RightFourthToe = 33,
    RightPinkyToe = 34,
}

impl SocketId {
    pub const COUNT: usize = 35;

    /// All 35 external sockets in strict parent-before-child topological order.
    pub const ALL: [Self; Self::COUNT] = [
        Self::Torso,
        Self::Head,
        Self::HoloFaceplate,
        Self::LeftEar,
        Self::RightEar,
        Self::Nose,
        Self::Mouth,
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

    pub const fn from_u8(raw: u8) -> Option<Self> {
        let idx = raw as usize;
        if idx < Self::COUNT {
            Some(Self::ALL[idx])
        } else {
            None
        }
    }

    /// Single-bit mask in `u64` used by [`super::PawnRigSnapshot::missing_mask`].
    pub const fn bit_mask(self) -> u64 {
        1u64 << (self as u8)
    }

    /// Immediate parent socket (`None` strictly for [`SocketId::Torso`]).
    pub const fn parent(self) -> Option<Self> {
        match self {
            Self::Torso => None,
            Self::Head | Self::LeftArm | Self::RightArm | Self::LeftLeg | Self::RightLeg => {
                Some(Self::Torso)
            }
            Self::HoloFaceplate | Self::LeftEar | Self::RightEar | Self::Nose | Self::Mouth => {
                Some(Self::Head)
            }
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

    /// Returns `true` for tiny leaf digits (fingers & toes) eligible for sub-pixel culling at macro zoom.
    pub const fn is_leaf_digit(self) -> bool {
        matches!(
            self,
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
                | Self::RightPinkyToe
        )
    }

    /// Returns `true` for sockets normally covered by a jacket/trousers outerwear layer.
    pub const fn wears_outerwear(self) -> bool {
        matches!(
            self,
            Self::Torso | Self::LeftArm | Self::RightArm | Self::LeftLeg | Self::RightLeg
        )
    }

    /// Returns `true` for sockets affected by full-body dermal implants like `Nanomesh`.
    pub const fn has_dermal_layer(self) -> bool {
        !matches!(self, Self::HoloFaceplate)
    }

    /// Canonical `slice_anatomy:<part>` identifier matching `BodyPartId::canonical_name`.
    pub const fn canonical_name(self) -> &'static str {
        match self {
            Self::Torso => "slice_anatomy:torso",
            Self::Head => "slice_anatomy:head",
            Self::HoloFaceplate => "slice_anatomy:holo_faceplate",
            Self::LeftEar => "slice_anatomy:left_ear",
            Self::RightEar => "slice_anatomy:right_ear",
            Self::Nose => "slice_anatomy:nose",
            Self::Mouth => "slice_anatomy:mouth",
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
}

/// Which of the 3 dynamic surface tiers an attachment anchors to on its target [`SocketId`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[repr(u8)]
pub enum SocketAnchorTier {
    /// Skeletal/internal anchor (`[0, 0, 0]` in socket-local space): full limb replacements & deep cyberware.
    BoneOrigin = 0,
    /// Dynamic surface anchor shifted outward by dermal/subdermal implants (e.g. `Nanomesh`).
    #[default]
    OuterSkinPoint = 1,
    /// Dynamic outer anchor shifted outward by clothing/outerwear so holsters/plates never clip jackets.
    OutermostLayerPoint = 2,
}

impl SocketAnchorTier {
    pub const fn as_u8(self) -> u8 {
        self as u8
    }

    pub const fn from_u8(raw: u8) -> Option<Self> {
        match raw {
            0 => Some(Self::BoneOrigin),
            1 => Some(Self::OuterSkinPoint),
            2 => Some(Self::OutermostLayerPoint),
            _ => None,
        }
    }
}

/// Directional mounting zone on a [`SocketId`] so stacked gear/augments accumulate along
/// distinct faces (e.g. chest vs. back, left/right hip, outer forearm/elbow) without clipping.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
#[repr(u8)]
pub enum SocketZone {
    #[default]
    Default = 0,
    TorsoFront = 1,
    TorsoBack = 2,
    HipLeft = 3,
    HipRight = 4,
    ForearmOuter = 5,
    ElbowOuter = 6,
    FaceplateTop = 7,
    FaceplateFront = 8,
}

impl SocketZone {
    pub const fn as_u8(self) -> u8 {
        self as u8
    }

    pub const fn from_u8(raw: u8) -> Option<Self> {
        match raw {
            0 => Some(Self::Default),
            1 => Some(Self::TorsoFront),
            2 => Some(Self::TorsoBack),
            3 => Some(Self::HipLeft),
            4 => Some(Self::HipRight),
            5 => Some(Self::ForearmOuter),
            6 => Some(Self::ElbowOuter),
            7 => Some(Self::FaceplateTop),
            8 => Some(Self::FaceplateFront),
            _ => None,
        }
    }

    /// Outward surface normal for this directional zone (falls back to socket default normal).
    pub const fn surface_normal(self, socket: SocketId) -> [f32; 3] {
        match self {
            Self::Default => default_socket_layout(socket).surface_normal,
            Self::TorsoFront | Self::FaceplateFront => [0.0, 0.0, 1.0],
            Self::TorsoBack => [0.0, 0.0, -1.0],
            Self::HipLeft => [-1.0, 0.0, 0.0],
            Self::HipRight => [1.0, 0.0, 0.0],
            Self::ForearmOuter | Self::ElbowOuter => default_socket_layout(socket).surface_normal,
            Self::FaceplateTop => [0.0, 1.0, 0.0],
        }
    }

    /// Local bone-relative offset for this directional zone.
    pub const fn local_offset(self) -> [f32; 3] {
        match self {
            Self::Default | Self::TorsoFront | Self::TorsoBack | Self::FaceplateFront => {
                [0.0, 0.0, 0.0]
            }
            Self::HipLeft => [-0.22, -0.24, 0.0],
            Self::HipRight => [0.22, -0.24, 0.0],
            Self::ForearmOuter => [0.0, -0.10, 0.0],
            Self::ElbowOuter => [0.0, -0.02, -0.04],
            Self::FaceplateTop => [0.0, 0.09, 0.0],
        }
    }
}

/// Resolved 3-tier dynamic anchor positions in normalized socket-local coordinates
/// (relative to the socket's `bone_origin`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SocketAnchors {
    /// Skeletal/internal anchor (`[0.0, 0.0, 0.0]` in socket-local space).
    pub bone_origin: [f32; 3],
    /// Dynamic surface anchor shifted outward by dermal/subdermal implants (e.g. `Nanomesh`).
    pub outer_skin_point: [f32; 3],
    /// Dynamic outer anchor shifted outward by clothing/outerwear layers.
    pub outermost_layer_point: [f32; 3],
    /// Unit outward surface axis along which dermal & outerwear thickness accumulate.
    pub surface_normal: [f32; 3],
    /// Total dermal thickness offset applied to `outer_skin_point`.
    pub dermal_thickness: f32,
    /// Total outerwear thickness offset applied on top of `outer_skin_point`.
    pub outerwear_thickness: f32,
}

impl SocketAnchors {
    /// Computes the 3-tier dynamic anchors for `socket` given accumulated dermal & outerwear offsets.
    pub fn resolve(socket: SocketId, dermal_offset: f32, outerwear_offset: f32) -> Self {
        let layout = default_socket_layout(socket);
        let n = layout.surface_normal;
        let dermal = if socket.has_dermal_layer() {
            dermal_offset.max(0.0)
        } else {
            0.0
        };
        let outer = if socket.wears_outerwear() {
            outerwear_offset.max(0.0)
        } else {
            0.0
        };
        let skin_dist = layout.skin_radius + dermal;
        let outer_dist = skin_dist + outer;
        Self {
            bone_origin: [0.0, 0.0, 0.0],
            outer_skin_point: [n[0] * skin_dist, n[1] * skin_dist, n[2] * skin_dist],
            outermost_layer_point: [n[0] * outer_dist, n[1] * outer_dist, n[2] * outer_dist],
            surface_normal: n,
            dermal_thickness: dermal,
            outerwear_thickness: outer,
        }
    }

    /// Returns the socket-local coordinates for the requested [`SocketAnchorTier`].
    pub const fn anchor_for(&self, tier: SocketAnchorTier) -> [f32; 3] {
        match tier {
            SocketAnchorTier::BoneOrigin => self.bone_origin,
            SocketAnchorTier::OuterSkinPoint => self.outer_skin_point,
            SocketAnchorTier::OutermostLayerPoint => self.outermost_layer_point,
        }
    }
}
