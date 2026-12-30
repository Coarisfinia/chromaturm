//! Bounds-checked binary encoding and decoding helpers for `lib-provenance-contract`.

use chromaturm_slice_sdk::{CodecError, EntityId};
use lib_stat_contract::BodyPartId;

/// Maximum UTF-8 byte length for strings in provenance contract payloads.
pub const MAX_TEXT_LEN: usize = 192;

/// Maximum vector length accepted during decoding to prevent allocation bombs.
pub const MAX_VEC_LEN: usize = 128;

/// Safe cursor-based binary reader with explicit bounds and finite-float checks.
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
            self.read_slice(4)?.try_into().expect("4 bytes"),
        ))
    }

    pub fn read_u64(&mut self) -> Result<u64, CodecError> {
        Ok(u64::from_le_bytes(
            self.read_slice(8)?.try_into().expect("8 bytes"),
        ))
    }

    pub fn read_opt_u64(&mut self) -> Result<Option<u64>, CodecError> {
        if self.read_bool()? {
            Ok(Some(self.read_u64()?))
        } else {
            Ok(None)
        }
    }

    pub fn read_finite_f32(&mut self) -> Result<f32, CodecError> {
        let v = f32::from_le_bytes(self.read_slice(4)?.try_into().expect("4 bytes"));
        if !v.is_finite() {
            return Err(CodecError::InvalidValue("non-finite f32"));
        }
        Ok(v)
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

    pub fn read_body_part(&mut self) -> Result<BodyPartId, CodecError> {
        BodyPartId::from_u8(self.read_u8()?)
    }

    pub fn read_opt_body_part(&mut self) -> Result<Option<BodyPartId>, CodecError> {
        if self.read_bool()? {
            Ok(Some(self.read_body_part()?))
        } else {
            Ok(None)
        }
    }

    pub fn read_len(&mut self, max: usize) -> Result<usize, CodecError> {
        let len = self.read_u32()? as usize;
        if len > max {
            return Err(CodecError::InvalidValue("vector length exceeds limit"));
        }
        Ok(len)
    }

    pub fn read_str(&mut self) -> Result<String, CodecError> {
        let len = self.read_u32()? as usize;
        if len > MAX_TEXT_LEN {
            return Err(CodecError::InvalidValue("string length exceeds limit"));
        }
        let raw = self.read_slice(len)?;
        String::from_utf8(raw.to_vec()).map_err(|_| CodecError::InvalidUtf8)
    }

    pub fn read_opt_str(&mut self) -> Result<Option<String>, CodecError> {
        if self.read_bool()? {
            Ok(Some(self.read_str()?))
        } else {
            Ok(None)
        }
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
    let end = s.floor_char_boundary(MAX_TEXT_LEN);
    let bytes = &s.as_bytes()[..end];
    let len = u32::try_from(bytes.len()).unwrap_or(0);
    out.extend_from_slice(&len.to_le_bytes());
    out.extend_from_slice(bytes);
}

pub fn write_opt_str(out: &mut Vec<u8>, s: Option<&str>) {
    match s {
        Some(text) => {
            out.push(1);
            write_str(out, text);
        }
        None => out.push(0),
    }
}

pub fn write_entity(out: &mut Vec<u8>, entity: EntityId) {
    out.extend_from_slice(&entity.to_u64().to_le_bytes());
}

pub fn write_opt_entity(out: &mut Vec<u8>, entity: Option<EntityId>) {
    match entity {
        Some(id) => {
            out.push(1);
            write_entity(out, id);
        }
        None => out.push(0),
    }
}

pub fn write_opt_body_part(out: &mut Vec<u8>, part: Option<BodyPartId>) {
    match part {
        Some(p) => {
            out.push(1);
            out.push(p.as_u8());
        }
        None => out.push(0),
    }
}

pub fn write_opt_u64(out: &mut Vec<u8>, val: Option<u64>) {
    match val {
        Some(v) => {
            out.push(1);
            out.extend_from_slice(&v.to_le_bytes());
        }
        None => out.push(0),
    }
}

pub fn write_f32(out: &mut Vec<u8>, value: f32) {
    out.extend_from_slice(&value.to_le_bytes());
}
