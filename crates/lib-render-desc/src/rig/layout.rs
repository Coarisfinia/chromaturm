//! Canonical base humanoid socket layout (`SocketLayout` & `default_socket_layout`).

use super::socket::SocketId;

/// Base humanoid layout for a single [`SocketId`] in pawn-local meters (y=0 at ground, facing `+Z`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SocketLayout {
    /// Bone center in pawn-local coordinates.
    pub origin: [f32; 3],
    /// Half-extents `(hx, hy, hz)` of the base anatomical segment.
    pub half_extents: [f32; 3],
    /// Unit outward surface normal used to project `outer_skin_point` & `outermost_layer_point`.
    pub surface_normal: [f32; 3],
    /// Bare-skin surface radius along `surface_normal` from `bone_origin`.
    pub skin_radius: f32,
}

impl SocketLayout {
    pub const fn new(
        origin: [f32; 3],
        half_extents: [f32; 3],
        surface_normal: [f32; 3],
        skin_radius: f32,
    ) -> Self {
        Self {
            origin,
            half_extents,
            surface_normal,
            skin_radius,
        }
    }
}

/// Canonical humanoid skeleton layout for every [`SocketId`] (pawn-local meters, facing `+Z`).
pub const fn default_socket_layout(socket: SocketId) -> SocketLayout {
    match socket {
        SocketId::Torso => {
            SocketLayout::new([0.0, 0.98, 0.0], [0.24, 0.30, 0.15], [0.0, 0.0, 1.0], 0.15)
        }
        SocketId::Head => {
            SocketLayout::new([0.0, 1.50, 0.0], [0.19, 0.21, 0.18], [0.0, 0.0, 1.0], 0.18)
        }
        SocketId::HoloFaceplate => SocketLayout::new(
            [0.0, 1.51, 0.18],
            [0.18, 0.10, 0.035],
            [0.0, 0.0, 1.0],
            0.035,
        ),
        SocketId::LeftEar => SocketLayout::new(
            [-0.21, 1.50, 0.0],
            [0.025, 0.05, 0.04],
            [-1.0, 0.0, 0.0],
            0.025,
        ),
        SocketId::RightEar => SocketLayout::new(
            [0.21, 1.50, 0.0],
            [0.025, 0.05, 0.04],
            [1.0, 0.0, 0.0],
            0.025,
        ),
        SocketId::Nose => SocketLayout::new(
            [0.0, 1.46, 0.19],
            [0.02, 0.025, 0.02],
            [0.0, 0.0, 1.0],
            0.02,
        ),
        SocketId::Mouth => SocketLayout::new(
            [0.0, 1.38, 0.185],
            [0.06, 0.02, 0.015],
            [0.0, 0.0, 1.0],
            0.015,
        ),
        // Left Arm chain (-X)
        SocketId::LeftArm => SocketLayout::new(
            [-0.33, 1.01, 0.0],
            [0.075, 0.23, 0.08],
            [-1.0, 0.0, 0.0],
            0.075,
        ),
        SocketId::LeftHand => SocketLayout::new(
            [-0.34, 0.72, 0.02],
            [0.06, 0.065, 0.06],
            [-1.0, 0.0, 0.0],
            0.06,
        ),
        SocketId::LeftThumb => SocketLayout::new(
            [-0.30, 0.68, 0.08],
            [0.016, 0.026, 0.016],
            [0.0, 0.0, 1.0],
            0.016,
        ),
        SocketId::LeftIndexFinger => SocketLayout::new(
            [-0.34, 0.63, 0.06],
            [0.014, 0.030, 0.014],
            [0.0, -1.0, 0.0],
            0.014,
        ),
        SocketId::LeftMiddleFinger => SocketLayout::new(
            [-0.34, 0.625, 0.025],
            [0.014, 0.034, 0.014],
            [0.0, -1.0, 0.0],
            0.014,
        ),
        SocketId::LeftRingFinger => SocketLayout::new(
            [-0.34, 0.63, -0.01],
            [0.014, 0.030, 0.014],
            [0.0, -1.0, 0.0],
            0.014,
        ),
        SocketId::LeftPinkyFinger => SocketLayout::new(
            [-0.34, 0.64, -0.04],
            [0.012, 0.024, 0.012],
            [0.0, -1.0, 0.0],
            0.012,
        ),
        // Right Arm chain (+X)
        SocketId::RightArm => SocketLayout::new(
            [0.33, 1.01, 0.0],
            [0.075, 0.23, 0.08],
            [1.0, 0.0, 0.0],
            0.075,
        ),
        SocketId::RightHand => SocketLayout::new(
            [0.34, 0.72, 0.02],
            [0.06, 0.065, 0.06],
            [1.0, 0.0, 0.0],
            0.06,
        ),
        SocketId::RightThumb => SocketLayout::new(
            [0.30, 0.68, 0.08],
            [0.016, 0.026, 0.016],
            [0.0, 0.0, 1.0],
            0.016,
        ),
        SocketId::RightIndexFinger => SocketLayout::new(
            [0.34, 0.63, 0.06],
            [0.014, 0.030, 0.014],
            [0.0, -1.0, 0.0],
            0.014,
        ),
        SocketId::RightMiddleFinger => SocketLayout::new(
            [0.34, 0.625, 0.025],
            [0.014, 0.034, 0.014],
            [0.0, -1.0, 0.0],
            0.014,
        ),
        SocketId::RightRingFinger => SocketLayout::new(
            [0.34, 0.63, -0.01],
            [0.014, 0.030, 0.014],
            [0.0, -1.0, 0.0],
            0.014,
        ),
        SocketId::RightPinkyFinger => SocketLayout::new(
            [0.34, 0.64, -0.04],
            [0.012, 0.024, 0.012],
            [0.0, -1.0, 0.0],
            0.012,
        ),
        // Left Leg chain (-X)
        SocketId::LeftLeg => SocketLayout::new(
            [-0.13, 0.39, 0.0],
            [0.085, 0.27, 0.095],
            [-1.0, 0.0, 0.0],
            0.085,
        ),
        SocketId::LeftFoot => SocketLayout::new(
            [-0.13, 0.06, 0.04],
            [0.085, 0.06, 0.13],
            [0.0, 0.0, 1.0],
            0.13,
        ),
        SocketId::LeftBigToe => SocketLayout::new(
            [-0.075, 0.03, 0.18],
            [0.016, 0.02, 0.022],
            [0.0, 0.0, 1.0],
            0.022,
        ),
        SocketId::LeftSecondToe => SocketLayout::new(
            [-0.105, 0.028, 0.182],
            [0.013, 0.018, 0.02],
            [0.0, 0.0, 1.0],
            0.02,
        ),
        SocketId::LeftMiddleToe => SocketLayout::new(
            [-0.132, 0.028, 0.178],
            [0.012, 0.018, 0.018],
            [0.0, 0.0, 1.0],
            0.018,
        ),
        SocketId::LeftFourthToe => SocketLayout::new(
            [-0.158, 0.026, 0.172],
            [0.011, 0.016, 0.016],
            [0.0, 0.0, 1.0],
            0.016,
        ),
        SocketId::LeftPinkyToe => SocketLayout::new(
            [-0.182, 0.024, 0.165],
            [0.010, 0.015, 0.014],
            [0.0, 0.0, 1.0],
            0.014,
        ),
        // Right Leg chain (+X)
        SocketId::RightLeg => SocketLayout::new(
            [0.13, 0.39, 0.0],
            [0.085, 0.27, 0.095],
            [1.0, 0.0, 0.0],
            0.085,
        ),
        SocketId::RightFoot => SocketLayout::new(
            [0.13, 0.06, 0.04],
            [0.085, 0.06, 0.13],
            [0.0, 0.0, 1.0],
            0.13,
        ),
        SocketId::RightBigToe => SocketLayout::new(
            [0.075, 0.03, 0.18],
            [0.016, 0.02, 0.022],
            [0.0, 0.0, 1.0],
            0.022,
        ),
        SocketId::RightSecondToe => SocketLayout::new(
            [0.105, 0.028, 0.182],
            [0.013, 0.018, 0.02],
            [0.0, 0.0, 1.0],
            0.02,
        ),
        SocketId::RightMiddleToe => SocketLayout::new(
            [0.132, 0.028, 0.178],
            [0.012, 0.018, 0.018],
            [0.0, 0.0, 1.0],
            0.018,
        ),
        SocketId::RightFourthToe => SocketLayout::new(
            [0.158, 0.026, 0.172],
            [0.011, 0.016, 0.016],
            [0.0, 0.0, 1.0],
            0.016,
        ),
        SocketId::RightPinkyToe => SocketLayout::new(
            [0.182, 0.024, 0.165],
            [0.010, 0.015, 0.014],
            [0.0, 0.0, 1.0],
            0.014,
        ),
    }
}
