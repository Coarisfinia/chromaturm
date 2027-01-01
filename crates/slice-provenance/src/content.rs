//! Pure content descriptors, manifest name resolution, and procedural industrial prosthetic
//! attachments for `slice-provenance`.

use chromaturm_slice_sdk::EntityId;
use lib_provenance_contract::naming::{
    builtin_index, contributed_name, generate_cyberpunk_name, pool,
};
use lib_render_desc::{
    AttachmentDesc, MaterialId, PrimitiveDesc, PrimitiveShape, SocketAnchorTier, SocketZone,
};
use lib_stat_contract::{BodyPartId, body_part_to_socket};

/// Stat modifier source ID applied to `STABILITY` for active field jury-rigged sockets.
pub const MODIFIER_JURY_RIG_STABILITY: &str = "jury_rig_prosthetic";

/// Fraction of `BodyPartId::max_hp()` restored when a missing limb is field jury-rigged.
pub const JURY_RIG_RESTORE_FRACTION: f32 = 0.60;

/// Per-socket `STABILITY` penalty traded off for bolting mismatched salvage onto a pawn.
pub const JURY_RIG_STABILITY_PENALTY: f32 = -2.5;

/// Industrial chrome-steel material slot (`slice-voxel-build`).
const MAT_SALVAGE_STEEL: MaterialId = 2;
/// Industrial amber hazard-stripe accent (`slice-voxel-build`).
const MAT_HAZARD_AMBER: MaterialId = 4;
/// Incandescent spark accent (`app-chromaturm`).
const MAT_SPARK_CORE: MaterialId = 8;

/// Resolve an explicit pool first, then tags in declaration order.
pub fn resolve_name(
    query: &dyn chromaturm_slice_sdk::WorldQuery,
    seed: u64,
    entity: EntityId,
    element: &str,
) -> (String, String) {
    let meta = query.element_metadata(element);
    for key in meta.naming_pool.into_iter().chain(meta.tags) {
        if let Some(name) = query
            .naming_pool(&key)
            .and_then(|p| contributed_name(seed, entity, &key, &p))
        {
            return (key, name);
        }
        if builtin_index(&key).is_some() {
            let name = generate_cyberpunk_name(seed, entity, &key, None);
            return (key, name);
        }
    }
    (
        pool::MACHINE.into(),
        generate_cyberpunk_name(seed, entity, pool::MACHINE, None),
    )
}

/// Canonical procedural rig attachment ID for a field jury-rigged socket.
pub fn jury_rig_attachment_id(part: BodyPartId, salvage_entity: EntityId) -> String {
    format!(
        "slice_provenance:jury_rig:{}:{}",
        part.canonical_name(),
        salvage_entity.to_u64()
    )
}

/// Builds a visibly mismatched industrial salvage prosthetic [`AttachmentDesc`] for `part`
/// (replaces the missing organic segment with blocky steel actuator struts, hazard-amber
/// collar bands, hydraulic piston, and a sparking servo clamp).
pub fn jury_rig_prosthetic_attachment(
    part: BodyPartId,
    salvage_entity: EntityId,
) -> Option<AttachmentDesc> {
    let socket = body_part_to_socket(part)?;
    let attachment_id = jury_rig_attachment_id(part, salvage_entity);

    let (beam_scale, collar_offset, piston_offset, spark_offset) = match part {
        BodyPartId::LeftArm | BodyPartId::RightArm => (
            [0.11, 0.34, 0.11],
            [0.0, 0.11, 0.0],
            [0.05, -0.02, 0.03],
            [0.0, -0.15, 0.04],
        ),
        BodyPartId::LeftHand | BodyPartId::RightHand => (
            [0.10, 0.14, 0.10],
            [0.0, 0.05, 0.0],
            [0.04, 0.0, 0.02],
            [0.0, -0.06, 0.03],
        ),
        BodyPartId::LeftLeg | BodyPartId::RightLeg => (
            [0.13, 0.42, 0.13],
            [0.0, 0.14, 0.0],
            [0.06, -0.04, 0.04],
            [0.0, -0.18, 0.05],
        ),
        _ => (
            [0.09, 0.12, 0.09],
            [0.0, 0.04, 0.0],
            [0.03, 0.0, 0.02],
            [0.0, -0.04, 0.03],
        ),
    };

    let attachment = AttachmentDesc::new(attachment_id, socket, SocketAnchorTier::BoneOrigin)
        .with_zone(SocketZone::Default)
        .with_replaces_base(true)
        .with_stack_layer(20, 0.03)
        .with_primitive(PrimitiveDesc::new(
            PrimitiveShape::Box,
            beam_scale,
            MAT_SALVAGE_STEEL,
        ))
        .with_primitive(
            PrimitiveDesc::new(
                PrimitiveShape::Box,
                [beam_scale[0] + 0.03, 0.05, beam_scale[2] + 0.03],
                MAT_HAZARD_AMBER,
            )
            .with_offset(collar_offset)
            .with_emissive([1.0, 0.56, 0.10]),
        )
        .with_primitive(
            PrimitiveDesc::new(
                PrimitiveShape::Cylinder,
                [0.04, beam_scale[1] * 0.78, 0.04],
                MAT_SALVAGE_STEEL,
            )
            .with_offset(piston_offset),
        )
        .with_primitive(
            PrimitiveDesc::new(PrimitiveShape::Box, [0.05, 0.05, 0.05], MAT_SPARK_CORE)
                .with_offset(spark_offset)
                .with_emissive([1.0, 0.80, 0.30]),
        );

    Some(attachment)
}
