//! Tier 4 contract commands & `BodyPartId` <-> `SocketId` mapping for procedural pawn rigs.

use chromaturm_slice_sdk::{CodecError, EntityId, SliceContractCommand, fnv1a_64_str};
use lib_render_desc::{AttachmentDesc, PawnRigSnapshot, SocketId};

use crate::BodyPartId;
use crate::codec::{ByteReader, write_str};

/// Maps an external [`BodyPartId`] to its corresponding procedural rig [`SocketId`].
///
/// Internal organs (`Heart`, `Lungs`, `Liver`, `Stomach`, `Kidneys`, `Spine`, `Brain`)
/// return `None` because they have no external visual rig socket.
pub const fn body_part_to_socket(part: BodyPartId) -> Option<SocketId> {
    match part {
        BodyPartId::Torso => Some(SocketId::Torso),
        BodyPartId::Heart
        | BodyPartId::Lungs
        | BodyPartId::Liver
        | BodyPartId::Stomach
        | BodyPartId::Kidneys
        | BodyPartId::Spine
        | BodyPartId::Brain => None,
        BodyPartId::Head => Some(SocketId::Head),
        BodyPartId::HoloFaceplate => Some(SocketId::HoloFaceplate),
        BodyPartId::LeftEar => Some(SocketId::LeftEar),
        BodyPartId::RightEar => Some(SocketId::RightEar),
        BodyPartId::Nose => Some(SocketId::Nose),
        BodyPartId::Mouth => Some(SocketId::Mouth),
        BodyPartId::LeftArm => Some(SocketId::LeftArm),
        BodyPartId::LeftHand => Some(SocketId::LeftHand),
        BodyPartId::LeftThumb => Some(SocketId::LeftThumb),
        BodyPartId::LeftIndexFinger => Some(SocketId::LeftIndexFinger),
        BodyPartId::LeftMiddleFinger => Some(SocketId::LeftMiddleFinger),
        BodyPartId::LeftRingFinger => Some(SocketId::LeftRingFinger),
        BodyPartId::LeftPinkyFinger => Some(SocketId::LeftPinkyFinger),
        BodyPartId::RightArm => Some(SocketId::RightArm),
        BodyPartId::RightHand => Some(SocketId::RightHand),
        BodyPartId::RightThumb => Some(SocketId::RightThumb),
        BodyPartId::RightIndexFinger => Some(SocketId::RightIndexFinger),
        BodyPartId::RightMiddleFinger => Some(SocketId::RightMiddleFinger),
        BodyPartId::RightRingFinger => Some(SocketId::RightRingFinger),
        BodyPartId::RightPinkyFinger => Some(SocketId::RightPinkyFinger),
        BodyPartId::LeftLeg => Some(SocketId::LeftLeg),
        BodyPartId::LeftFoot => Some(SocketId::LeftFoot),
        BodyPartId::LeftBigToe => Some(SocketId::LeftBigToe),
        BodyPartId::LeftSecondToe => Some(SocketId::LeftSecondToe),
        BodyPartId::LeftMiddleToe => Some(SocketId::LeftMiddleToe),
        BodyPartId::LeftFourthToe => Some(SocketId::LeftFourthToe),
        BodyPartId::LeftPinkyToe => Some(SocketId::LeftPinkyToe),
        BodyPartId::RightLeg => Some(SocketId::RightLeg),
        BodyPartId::RightFoot => Some(SocketId::RightFoot),
        BodyPartId::RightBigToe => Some(SocketId::RightBigToe),
        BodyPartId::RightSecondToe => Some(SocketId::RightSecondToe),
        BodyPartId::RightMiddleToe => Some(SocketId::RightMiddleToe),
        BodyPartId::RightFourthToe => Some(SocketId::RightFourthToe),
        BodyPartId::RightPinkyToe => Some(SocketId::RightPinkyToe),
    }
}

/// Tier 4 contract command attaching or updating a pure-Rust [`AttachmentDesc`] on `entity`.
#[derive(Debug, Clone, PartialEq)]
pub struct SetRigAttachmentCmd {
    pub entity: EntityId,
    pub attachment: AttachmentDesc,
}

impl SetRigAttachmentCmd {
    pub fn new(entity: EntityId, attachment: AttachmentDesc) -> Self {
        Self { entity, attachment }
    }
}

impl SliceContractCommand for SetRigAttachmentCmd {
    const INTERFACE_ID: &'static str = "slice_anatomy:set_rig_attachment";
    const SCHEMA_HASH: u64 = fnv1a_64_str("chromaturm:contract/set_rig_attachment:v1");

    fn encode_contract(&self) -> Vec<u8> {
        let wrapper = PawnRigSnapshot {
            attachments: vec![self.attachment.clone()],
            ..PawnRigSnapshot::default()
        };
        let att_bytes = wrapper.encode_bytes();
        let mut out = Vec::with_capacity(8 + 4 + att_bytes.len());
        out.extend_from_slice(&self.entity.to_u64().to_le_bytes());
        out.extend_from_slice(&(att_bytes.len() as u32).to_le_bytes());
        out.extend_from_slice(&att_bytes);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut reader = ByteReader::new(bytes);
        let entity = reader.read_entity()?;
        let len = reader.read_u32()? as usize;
        let buf = reader.read_slice(len)?;
        reader.finish()?;
        let mut wrapper = PawnRigSnapshot::decode_bytes(buf).map_err(CodecError::InvalidValue)?;
        if wrapper.attachments.len() != 1 {
            return Err(CodecError::InvalidValue(
                "SetRigAttachmentCmd must contain exactly one attachment",
            ));
        }
        let attachment = wrapper.attachments.pop().expect("len == 1");
        Ok(Self { entity, attachment })
    }
}

/// Tier 4 contract command detaching `attachment_id` from `entity`'s procedural rig.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoveRigAttachmentCmd {
    pub entity: EntityId,
    pub attachment_id: String,
}

impl RemoveRigAttachmentCmd {
    pub fn new(entity: EntityId, attachment_id: impl Into<String>) -> Self {
        Self {
            entity,
            attachment_id: attachment_id.into(),
        }
    }
}

impl SliceContractCommand for RemoveRigAttachmentCmd {
    const INTERFACE_ID: &'static str = "slice_anatomy:remove_rig_attachment";
    const SCHEMA_HASH: u64 = fnv1a_64_str("chromaturm:contract/remove_rig_attachment:v1");

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(12 + self.attachment_id.len());
        out.extend_from_slice(&self.entity.to_u64().to_le_bytes());
        write_str(&mut out, &self.attachment_id);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut reader = ByteReader::new(bytes);
        let entity = reader.read_entity()?;
        let attachment_id = reader.read_str()?;
        reader.finish()?;
        Ok(Self {
            entity,
            attachment_id,
        })
    }
}
