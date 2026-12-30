//! Minimal zero-dependency deterministic binary codec helpers for `lib-inventory-contract`.

use chromaturm_slice_sdk::{CodecError, EntityId, VoxelPos};

pub const MAX_STR_LEN: usize = 512;
pub const MAX_VEC_LEN: usize = 512;

pub fn write_str(out: &mut Vec<u8>, s: &str) {
    let bytes = s.as_bytes();
    let len = u32::try_from(bytes.len()).unwrap_or(u32::MAX);
    out.extend_from_slice(&len.to_le_bytes());
    out.extend_from_slice(bytes);
}

pub fn write_f32(out: &mut Vec<u8>, v: f32) {
    out.extend_from_slice(&v.to_le_bytes());
}

pub fn write_entity(out: &mut Vec<u8>, id: EntityId) {
    out.extend_from_slice(&id.to_u64().to_le_bytes());
}

pub fn write_voxel_pos(out: &mut Vec<u8>, pos: VoxelPos) {
    out.extend_from_slice(&pos.x.to_le_bytes());
    out.extend_from_slice(&pos.y.to_le_bytes());
    out.extend_from_slice(&pos.z.to_le_bytes());
}

/// Bounds-checked sequential byte reader for wire codecs.
#[derive(Debug)]
pub struct ByteReader<'a> {
    bytes: &'a [u8],
    offset: usize,
}

impl<'a> ByteReader<'a> {
    pub const fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, offset: 0 }
    }

    pub fn read_u8(&mut self) -> Result<u8, CodecError> {
        let b = *self
            .bytes
            .get(self.offset)
            .ok_or(CodecError::UnexpectedEof)?;
        self.offset += 1;
        Ok(b)
    }

    pub fn read_bool(&mut self) -> Result<bool, CodecError> {
        match self.read_u8()? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(CodecError::InvalidValue("invalid boolean discriminant")),
        }
    }

    pub fn read_u16(&mut self) -> Result<u16, CodecError> {
        let slice = self.read_slice(2)?;
        Ok(u16::from_le_bytes(slice.try_into().expect("2")))
    }

    pub fn read_u32(&mut self) -> Result<u32, CodecError> {
        let slice = self.read_slice(4)?;
        Ok(u32::from_le_bytes(slice.try_into().expect("4")))
    }

    pub fn read_i32(&mut self) -> Result<i32, CodecError> {
        let slice = self.read_slice(4)?;
        Ok(i32::from_le_bytes(slice.try_into().expect("4")))
    }

    pub fn read_u64(&mut self) -> Result<u64, CodecError> {
        let slice = self.read_slice(8)?;
        Ok(u64::from_le_bytes(slice.try_into().expect("8")))
    }

    pub fn read_finite_f32(&mut self) -> Result<f32, CodecError> {
        let slice = self.read_slice(4)?;
        let val = f32::from_le_bytes(slice.try_into().expect("4"));
        if !val.is_finite() {
            return Err(CodecError::InvalidValue("non-finite f32"));
        }
        Ok(val)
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

    pub fn read_str(&mut self) -> Result<String, CodecError> {
        let len = self.read_u32()? as usize;
        if len > MAX_STR_LEN {
            return Err(CodecError::InvalidValue("string exceeds MAX_STR_LEN"));
        }
        let slice = self.read_slice(len)?;
        std::str::from_utf8(slice)
            .map(ToOwned::to_owned)
            .map_err(|_| CodecError::InvalidValue("invalid UTF-8 string"))
    }

    pub fn read_len(&mut self, max: usize) -> Result<usize, CodecError> {
        let len = self.read_u32()? as usize;
        if len > max {
            return Err(CodecError::InvalidValue("collection length exceeds limit"));
        }
        Ok(len)
    }

    pub fn read_slice(&mut self, len: usize) -> Result<&'a [u8], CodecError> {
        let end = self
            .offset
            .checked_add(len)
            .ok_or(CodecError::UnexpectedEof)?;
        if end > self.bytes.len() {
            return Err(CodecError::UnexpectedEof);
        }
        let slice = &self.bytes[self.offset..end];
        self.offset = end;
        Ok(slice)
    }

    pub fn finish(&self) -> Result<(), CodecError> {
        if self.offset != self.bytes.len() {
            return Err(CodecError::TrailingBytes);
        }
        Ok(())
    }
}
