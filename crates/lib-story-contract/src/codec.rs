//! Bounds-checked deterministic little-endian binary codec helpers for `lib-story-contract`.

use chromaturm_slice_sdk::{CodecError, EntityId, VoxelPos};

pub const MAX_STR_LEN: usize = 512;
pub const MAX_LIST_LEN: usize = 128;

/// Bounds-checked little-endian binary reader.
#[derive(Debug)]
pub struct ByteReader<'a> {
    bytes: &'a [u8],
    offset: usize,
}

impl<'a> ByteReader<'a> {
    pub const fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, offset: 0 }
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

    pub fn read_u8(&mut self) -> Result<u8, CodecError> {
        Ok(self.read_slice(1)?[0])
    }

    pub fn read_bool(&mut self) -> Result<bool, CodecError> {
        match self.read_u8()? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(CodecError::InvalidValue("invalid boolean byte")),
        }
    }

    pub fn read_u16(&mut self) -> Result<u16, CodecError> {
        let b = self.read_slice(2)?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }

    pub fn read_u32(&mut self) -> Result<u32, CodecError> {
        let b = self.read_slice(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    pub fn read_i32(&mut self) -> Result<i32, CodecError> {
        let b = self.read_slice(4)?;
        Ok(i32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    pub fn read_f32(&mut self) -> Result<f32, CodecError> {
        let val = f32::from_le_bytes(
            self.read_slice(4)?
                .try_into()
                .map_err(|_| CodecError::UnexpectedEof)?,
        );
        if !val.is_finite() {
            return Err(CodecError::InvalidValue("non-finite f32"));
        }
        Ok(val)
    }

    pub fn read_u64(&mut self) -> Result<u64, CodecError> {
        let b = self.read_slice(8)?;
        Ok(u64::from_le_bytes([
            b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7],
        ]))
    }

    pub fn read_entity(&mut self) -> Result<EntityId, CodecError> {
        Ok(EntityId::from_u64(self.read_u64()?))
    }

    pub fn read_opt_entity(&mut self) -> Result<Option<EntityId>, CodecError> {
        if self.read_bool()? {
            Ok(Some(self.read_entity()?))
        } else {
            Ok(None)
        }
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
        let raw = self.read_slice(len)?;
        std::str::from_utf8(raw)
            .map(ToOwned::to_owned)
            .map_err(|_| CodecError::InvalidValue("invalid UTF-8 string"))
    }

    pub fn read_str_list(&mut self, max_len: usize) -> Result<Vec<String>, CodecError> {
        let count = self.read_u32()? as usize;
        if count > max_len {
            return Err(CodecError::InvalidValue("string list exceeds limit"));
        }
        let mut out = Vec::with_capacity(count);
        for _ in 0..count {
            out.push(self.read_str()?);
        }
        Ok(out)
    }

    pub fn read_entity_list(&mut self, max_len: usize) -> Result<Vec<EntityId>, CodecError> {
        let count = self.read_u32()? as usize;
        if count > max_len {
            return Err(CodecError::InvalidValue("entity list exceeds limit"));
        }
        let mut out = Vec::with_capacity(count);
        for _ in 0..count {
            out.push(self.read_entity()?);
        }
        Ok(out)
    }

    pub fn finish(&self) -> Result<(), CodecError> {
        if self.offset == self.bytes.len() {
            Ok(())
        } else {
            Err(CodecError::TrailingBytes)
        }
    }
}

pub fn write_u16(out: &mut Vec<u8>, v: u16) {
    out.extend_from_slice(&v.to_le_bytes());
}

pub fn write_u32(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_le_bytes());
}

pub fn write_i32(out: &mut Vec<u8>, v: i32) {
    out.extend_from_slice(&v.to_le_bytes());
}

pub fn write_f32(out: &mut Vec<u8>, v: f32) {
    let clean = if v.is_finite() { v } else { 0.0 };
    out.extend_from_slice(&clean.to_le_bytes());
}

pub fn write_u64(out: &mut Vec<u8>, v: u64) {
    out.extend_from_slice(&v.to_le_bytes());
}

pub fn write_entity(out: &mut Vec<u8>, id: EntityId) {
    write_u64(out, id.to_u64());
}

pub fn write_opt_entity(out: &mut Vec<u8>, id: Option<EntityId>) {
    match id {
        Some(e) => {
            out.push(1);
            write_entity(out, e);
        }
        None => out.push(0),
    }
}

pub fn write_voxel_pos(out: &mut Vec<u8>, pos: VoxelPos) {
    write_i32(out, pos.x);
    write_i32(out, pos.y);
    write_i32(out, pos.z);
}

pub fn write_str(out: &mut Vec<u8>, s: &str) {
    let clamped = s.floor_char_boundary(MAX_STR_LEN.min(s.len()));
    let bytes = &s.as_bytes()[..clamped];
    write_u32(out, bytes.len() as u32);
    out.extend_from_slice(bytes);
}

pub fn write_str_list(out: &mut Vec<u8>, list: &[String], max_len: usize) {
    let count = list.len().min(max_len);
    write_u32(out, count as u32);
    for item in list.iter().take(count) {
        write_str(out, item);
    }
}

pub fn write_entity_list(out: &mut Vec<u8>, list: &[EntityId], max_len: usize) {
    let count = list.len().min(max_len);
    write_u32(out, count as u32);
    for &id in list.iter().take(count) {
        write_entity(out, id);
    }
}
