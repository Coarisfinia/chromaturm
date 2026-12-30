//! Bounds-checked little-endian binary codec helpers shared across `lib-disassembly-contract`.

use chromaturm_slice_sdk::{CodecError, EntityId, VoxelPos};

/// Maximum UTF-8 byte length for recipe IDs, names, and element IDs.
pub const MAX_STR_LEN: usize = 256;

/// Maximum vector length accepted when decoding recipe ingredients or material lists.
pub const MAX_VEC_LEN: usize = 128;

#[derive(Debug)]
pub struct ByteReader<'a> {
    bytes: &'a [u8],
    cursor: usize,
}

impl<'a> ByteReader<'a> {
    pub const fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, cursor: 0 }
    }

    pub fn read_slice(&mut self, len: usize) -> Result<&'a [u8], CodecError> {
        let end = self
            .cursor
            .checked_add(len)
            .ok_or(CodecError::UnexpectedEof)?;
        if end > self.bytes.len() {
            return Err(CodecError::UnexpectedEof);
        }
        let slice = &self.bytes[self.cursor..end];
        self.cursor = end;
        Ok(slice)
    }

    pub fn read_u8(&mut self) -> Result<u8, CodecError> {
        Ok(self.read_slice(1)?[0])
    }

    pub fn read_bool(&mut self) -> Result<bool, CodecError> {
        match self.read_u8()? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(CodecError::InvalidValue("bool must be 0 or 1")),
        }
    }

    pub fn read_u32(&mut self) -> Result<u32, CodecError> {
        Ok(u32::from_le_bytes(
            self.read_slice(4)?.try_into().expect("4"),
        ))
    }

    pub fn read_i32(&mut self) -> Result<i32, CodecError> {
        Ok(i32::from_le_bytes(
            self.read_slice(4)?.try_into().expect("4"),
        ))
    }

    pub fn read_u64(&mut self) -> Result<u64, CodecError> {
        Ok(u64::from_le_bytes(
            self.read_slice(8)?.try_into().expect("8"),
        ))
    }

    pub fn read_finite_f32(&mut self) -> Result<f32, CodecError> {
        let v = f32::from_le_bytes(self.read_slice(4)?.try_into().expect("4"));
        if !v.is_finite() {
            return Err(CodecError::InvalidValue("float must be finite"));
        }
        Ok(v)
    }

    pub fn read_len(&mut self, max: usize) -> Result<usize, CodecError> {
        let len = self.read_u32()? as usize;
        if len > max {
            return Err(CodecError::InvalidValue("length exceeds codec bound"));
        }
        Ok(len)
    }

    pub fn read_str(&mut self) -> Result<String, CodecError> {
        let len = self.read_len(MAX_STR_LEN)?;
        let raw = self.read_slice(len)?;
        String::from_utf8(raw.to_vec()).map_err(|_| CodecError::InvalidUtf8)
    }

    pub fn read_entity(&mut self) -> Result<EntityId, CodecError> {
        Ok(EntityId::from_u64(self.read_u64()?))
    }

    pub fn read_voxel_pos(&mut self) -> Result<VoxelPos, CodecError> {
        Ok(VoxelPos::new(
            self.read_i32()?,
            self.read_i32()?,
            self.read_i32()?,
        ))
    }

    pub fn finish(&self) -> Result<(), CodecError> {
        if self.cursor == self.bytes.len() {
            Ok(())
        } else {
            Err(CodecError::TrailingBytes)
        }
    }
}

pub fn write_str(out: &mut Vec<u8>, s: &str) {
    let bytes = s.as_bytes();
    let len = u32::try_from(bytes.len().min(MAX_STR_LEN)).unwrap_or(0);
    out.extend_from_slice(&len.to_le_bytes());
    out.extend_from_slice(&bytes[..len as usize]);
}

pub fn write_f32(out: &mut Vec<u8>, v: f32) {
    let clean = if v.is_finite() { v } else { 0.0 };
    out.extend_from_slice(&clean.to_le_bytes());
}

pub fn write_entity(out: &mut Vec<u8>, id: EntityId) {
    out.extend_from_slice(&id.to_u64().to_le_bytes());
}

pub fn write_voxel_pos(out: &mut Vec<u8>, pos: VoxelPos) {
    out.extend_from_slice(&pos.x.to_le_bytes());
    out.extend_from_slice(&pos.y.to_le_bytes());
    out.extend_from_slice(&pos.z.to_le_bytes());
}
