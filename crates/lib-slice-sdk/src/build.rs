use crate::{CodecError, SliceContractCommand, VoxelMaterialId, VoxelPos, fnv1a_64_str};
pub const DESIGNATION_ENCODED_LEN: usize = 14;

/// Tier 4 typed slice command designating a voxel placement processed by [`construction provider`].
///
/// Replaces the legacy `TypedStore` inbox hack so Shell UI and peer slices dispatch build
/// orders strictly through [`CoreCommand::DispatchContract`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DesignateBuild {
    pub pos: VoxelPos,
    pub material: VoxelMaterialId,
}

impl SliceContractCommand for DesignateBuild {
    const INTERFACE_ID: &'static str = "chromaturm:voxel-build/designate@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:voxel-build/designate@0.1.0|DesignateBuild(x:i32,y:i32,z:i32,mat:u16)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(DESIGNATION_ENCODED_LEN);
        out.extend_from_slice(&self.pos.x.to_le_bytes());
        out.extend_from_slice(&self.pos.y.to_le_bytes());
        out.extend_from_slice(&self.pos.z.to_le_bytes());
        out.extend_from_slice(&self.material.to_le_bytes());
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        if bytes.len() < DESIGNATION_ENCODED_LEN {
            return Err(CodecError::UnexpectedEof);
        }
        if bytes.len() > DESIGNATION_ENCODED_LEN {
            return Err(CodecError::TrailingBytes);
        }
        let x = i32::from_le_bytes(bytes[0..4].try_into().expect("4 bytes"));
        let y = i32::from_le_bytes(bytes[4..8].try_into().expect("4 bytes"));
        let z = i32::from_le_bytes(bytes[8..12].try_into().expect("4 bytes"));
        let material = u16::from_le_bytes(bytes[12..14].try_into().expect("2 bytes"));
        Ok(Self {
            pos: VoxelPos::new(x, y, z),
            material,
        })
    }
}
