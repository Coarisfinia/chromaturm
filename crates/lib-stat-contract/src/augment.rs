use crate::{StatKey, define_stat_tag};
use lib_render_desc::*;
pub const ATTACHMENT_FOREARM_BLADE: &str = "slice_nanomesh:forearm_blade";

define_stat_tag!(
    /// Physical durability HP (`0.0..=30.0`, default `30.0`; active while `hp > 0.0`) for dermal nanomesh cyberware.
    pub struct NanomeshActive = "slice_nanomesh:active"
);

/// Zero-sized compile-time typed key for [`NanomeshActive`] (30 HP durability; active while `> 0.0`).
pub const NANOMESH_ACTIVE: StatKey<NanomeshActive> = StatKey::new();
/// Semantic alias for [`NANOMESH_ACTIVE`] emphasizing physical equipment durability HP (`0..=30`).
pub const NANOMESH_HP: StatKey<NanomeshActive> = NANOMESH_ACTIVE;
/// Pure-Rust primitive-kitbash augment (~10 LOC): a cyberpunk forearm mantis blade anchored to
/// `RightArm::OuterSkinPoint` (`ForearmOuter` zone), dynamically clearing the skin whenever `Nanomesh` is installed.
pub fn nanomesh_forearm_blade_attachment() -> AttachmentDesc {
    AttachmentDesc::new(
        ATTACHMENT_FOREARM_BLADE,
        SocketId::RightArm,
        SocketAnchorTier::OuterSkinPoint,
    )
    .with_zone(SocketZone::ForearmOuter)
    .with_stack_layer(10, 0.020)
    .with_primitive(
        PrimitiveDesc::new(PrimitiveShape::Box, [0.035, 0.14, 0.055], 2)
            .with_offset([0.018, 0.04, 0.0]),
    )
    .with_primitive(
        PrimitiveDesc::new(PrimitiveShape::Wedge, [0.022, 0.24, 0.050], 3)
            .with_offset([0.045, -0.08, 0.03])
            .with_emissive([0.10, 0.94, 1.0]),
    )
}
