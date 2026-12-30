//! Deterministic little-endian binary codec helpers for `lib-firmware-contract`.

use chromaturm_slice_sdk::{CodecError, EntityId};

pub const MAX_TEXT_LEN: usize = 256;
pub const MAX_VEC_LEN: usize = 256;

pub fn write_entity(out: &mut Vec<u8>, id: EntityId) {
    out.extend_from_slice(&id.to_u64().to_le_bytes());
}

pub fn write_opt_entity(out: &mut Vec<u8>, id: Option<EntityId>) {
    match id {
        Some(entity) => {
            out.push(1);
            write_entity(out, entity);
        }
        None => out.push(0),
    }
}

pub fn write_opt_u32(out: &mut Vec<u8>, val: Option<u32>) {
    match val {
        Some(v) => {
            out.push(1);
            out.extend_from_slice(&v.to_le_bytes());
        }
        None => out.push(0),
    }
}

pub fn write_f32(out: &mut Vec<u8>, val: f32) {
    out.extend_from_slice(&val.to_le_bytes());
}

pub fn write_str(out: &mut Vec<u8>, s: &str) {
    let end = s.floor_char_boundary(MAX_TEXT_LEN);
    let bytes = &s.as_bytes()[..end];
    let len = u32::try_from(bytes.len()).unwrap_or(0);
    out.extend_from_slice(&len.to_le_bytes());
    out.extend_from_slice(bytes);
}

/// Bounds-checked little-endian cursor for contract and snapshot decoding.
#[derive(Debug, Clone)]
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
        let raw = self.read_slice(4)?;
        Ok(u32::from_le_bytes(raw.try_into().expect("4 bytes")))
    }

    pub fn read_opt_u32(&mut self) -> Result<Option<u32>, CodecError> {
        if self.read_bool()? {
            Ok(Some(self.read_u32()?))
        } else {
            Ok(None)
        }
    }

    pub fn read_u64(&mut self) -> Result<u64, CodecError> {
        let raw = self.read_slice(8)?;
        Ok(u64::from_le_bytes(raw.try_into().expect("8 bytes")))
    }

    pub fn read_finite_f32(&mut self) -> Result<f32, CodecError> {
        let raw = self.read_slice(4)?;
        let val = f32::from_le_bytes(raw.try_into().expect("4 bytes"));
        if val.is_finite() {
            Ok(val)
        } else {
            Err(CodecError::InvalidValue("expected finite f32"))
        }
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

    pub fn read_str(&mut self) -> Result<String, CodecError> {
        let len = self.read_len(MAX_TEXT_LEN)?;
        let raw = self.read_slice(len)?;
        String::from_utf8(raw.to_vec()).map_err(|_| CodecError::InvalidUtf8)
    }

    pub fn read_len(&mut self, max: usize) -> Result<usize, CodecError> {
        let len = self.read_u32()? as usize;
        if len > max {
            return Err(CodecError::InvalidValue("encoded length exceeds limit"));
        }
        Ok(len)
    }

    pub fn finish(&self) -> Result<(), CodecError> {
        if self.cursor == self.bytes.len() {
            Ok(())
        } else {
            Err(CodecError::TrailingBytes)
        }
    }
}
