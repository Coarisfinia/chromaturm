//! Pure-Rust content definitions, rig attachment descriptors, and modifier IDs for `slice-firmware`.

use lib_firmware_contract::FirmwareStrain;
use lib_render_desc::{
    AttachmentDesc, MaterialId, PrimitiveDesc, PrimitiveShape, SocketAnchorTier, SocketId,
    SocketZone,
};

/// Canonical element ID for a standalone rogue wireless signal beacon prop.
pub const ELEMENT_ROGUE_SIGNAL_BEACON: &str = "slice_firmware:rogue_signal_beacon";

/// Rig attachment ID for the holographic corporate pop-up ad / glitch overlay on `HoloFaceplate`.
pub const ATTACHMENT_FACEPLATE_POPUP_AD: &str = "slice_firmware:faceplate_popup_ad";

/// Rig attachment ID for the glowing friendly chrome overclock pulse strip.
pub const ATTACHMENT_CHROME_OVERCLOCK_GLOW: &str = "slice_firmware:chrome_overclock_glow";

/// Stat modifier IDs owned by `slice-firmware` on `slice-pawn-stats`.
pub const MODIFIER_FIRMWARE_STABILITY: &str = "firmware_infection_stability";
pub const MODIFIER_FIRMWARE_BANDWIDTH: &str = "firmware_infection_bandwidth";
pub const MODIFIER_OVERCLOCK_TEMPO: &str = "chrome_overclock_tempo";
pub const MODIFIER_OVERCLOCK_STABILITY: &str = "chrome_overclock_stability";

const MAT_POPUP_MAGENTA: MaterialId = 5;
const MAT_POPUP_AMBER: MaterialId = 6;
const MAT_ALERT_RED: MaterialId = 7;
const MAT_OVERCLOCK_CYAN: MaterialId = 4;

/// Builds a pure-Rust primitive-kitbashing holographic pop-up ad / firmware corruption overlay
/// anchored directly to the pawn's `HoloFaceplate` socket (Option 2B OLED faceplate only).
pub fn faceplate_corruption_attachment(strain: FirmwareStrain) -> AttachmentDesc {
    let (primary_mat, accent_mat, tint) = match strain {
        FirmwareStrain::ViralAdware => (MAT_POPUP_MAGENTA, MAT_POPUP_AMBER, [1.0, 0.14, 0.72]),
        FirmwareStrain::ChromeTwitch => (MAT_ALERT_RED, MAT_POPUP_AMBER, [1.0, 0.18, 0.12]),
        FirmwareStrain::CorruptBootloader => (MAT_ALERT_RED, MAT_POPUP_MAGENTA, [1.0, 0.08, 0.25]),
        FirmwareStrain::CorpJammer => (MAT_POPUP_AMBER, MAT_ALERT_RED, [1.0, 0.62, 0.10]),
    };

    AttachmentDesc::new(
        ATTACHMENT_FACEPLATE_POPUP_AD,
        SocketId::HoloFaceplate,
        SocketAnchorTier::OuterSkinPoint,
    )
    .with_zone(SocketZone::Default)
    .with_stack_layer(40, 0.015)
    // Floating holographic corporate pop-up banner slightly offset in front of the visor.
    .with_primitive(
        PrimitiveDesc::new(PrimitiveShape::Box, [0.28, 0.09, 0.012], primary_mat)
            .with_offset([0.05, 0.06, 0.055])
            .with_emissive(tint),
    )
    // Secondary flickering glitch bar / ad close-box stub.
    .with_primitive(
        PrimitiveDesc::new(PrimitiveShape::Box, [0.16, 0.035, 0.010], accent_mat)
            .with_offset([-0.06, -0.05, 0.048])
            .with_emissive([1.0, 0.68, 0.14]),
    )
}

/// Builds a subtle neon cyan overclock indicator strip anchored to `RightArm`.
pub fn chrome_overclock_attachment() -> AttachmentDesc {
    AttachmentDesc::new(
        ATTACHMENT_CHROME_OVERCLOCK_GLOW,
        SocketId::RightArm,
        SocketAnchorTier::OuterSkinPoint,
    )
    .with_zone(SocketZone::ForearmOuter)
    .with_stack_layer(35, 0.012)
    .with_primitive(
        PrimitiveDesc::new(PrimitiveShape::Box, [0.03, 0.18, 0.03], MAT_OVERCLOCK_CYAN)
            .with_offset([0.02, 0.0, 0.0])
            .with_emissive([0.08, 0.96, 1.0]),
    )
}
