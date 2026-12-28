//! Bounds-checked wire codec helpers for `lib-ui-contract`.

use chromaturm_slice_sdk::{CodecError, EntityId};

use crate::{MAX_ID_LEN, MAX_TEXT_LEN};

pub(crate) fn write_u32_len(out: &mut Vec<u8>, len: usize) {
    let raw = u32::try_from(len).unwrap_or(u32::MAX);
    out.extend_from_slice(&raw.to_le_bytes());
}

pub(crate) fn write_f32(out: &mut Vec<u8>, value: f32) {
    out.extend_from_slice(&value.to_le_bytes());
}

pub(crate) fn write_opt_u32(out: &mut Vec<u8>, value: Option<u32>) {
    match value {
        Some(v) => {
            out.push(1);
            out.extend_from_slice(&v.to_le_bytes());
        }
        None => out.push(0),
    }
}

pub(crate) fn write_opt_entity(out: &mut Vec<u8>, entity: Option<EntityId>) {
    match entity {
        Some(id) => {
            out.push(1);
            out.extend_from_slice(&id.to_u64().to_le_bytes());
        }
        None => out.push(0),
    }
}

pub(crate) fn write_str(out: &mut Vec<u8>, s: &str) {
    write_u32_len(out, s.len());
    out.extend_from_slice(s.as_bytes());
}

pub(crate) fn write_opt_str(out: &mut Vec<u8>, s: Option<&str>) {
    match s {
        Some(val) => {
            out.push(1);
            write_str(out, val);
        }
        None => out.push(0),
    }
}

/// Bounds-checked sequential wire reader shared by `lib-ui-contract` and `slice-ui-base`.
#[derive(Debug)]
pub struct UiByteReader<'a> {
    bytes: &'a [u8],
    offset: usize,
}

impl<'a> UiByteReader<'a> {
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

    pub fn read_u32(&mut self) -> Result<u32, CodecError> {
        let b = self.read_slice(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    pub fn read_i32(&mut self) -> Result<i32, CodecError> {
        let b = self.read_slice(4)?;
        Ok(i32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    pub fn read_u64(&mut self) -> Result<u64, CodecError> {
        let b = self.read_slice(8)?;
        Ok(u64::from_le_bytes([
            b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7],
        ]))
    }

    pub fn read_opt_u32(&mut self) -> Result<Option<u32>, CodecError> {
        match self.read_u8()? {
            0 => Ok(None),
            1 => Ok(Some(self.read_u32()?)),
            _ => Err(CodecError::InvalidValue("Option tag must be 0 or 1")),
        }
    }

    pub fn read_opt_entity(&mut self) -> Result<Option<EntityId>, CodecError> {
        match self.read_u8()? {
            0 => Ok(None),
            1 => Ok(Some(EntityId::from_u64(self.read_u64()?))),
            _ => Err(CodecError::InvalidValue("Option tag must be 0 or 1")),
        }
    }

    pub fn read_finite_f32(&mut self) -> Result<f32, CodecError> {
        let b = self.read_slice(4)?;
        let v = f32::from_le_bytes([b[0], b[1], b[2], b[3]]);
        if !v.is_finite() {
            return Err(CodecError::InvalidValue("float must be finite"));
        }
        Ok(v)
    }

    fn read_str_bounded(&mut self, max_len: usize) -> Result<String, CodecError> {
        let len = self.read_u32()? as usize;
        if len > max_len {
            return Err(CodecError::InvalidValue("string exceeds maximum length"));
        }
        let raw = self.read_slice(len)?;
        std::str::from_utf8(raw)
            .map(ToOwned::to_owned)
            .map_err(|_| CodecError::InvalidUtf8)
    }

    pub fn read_text(&mut self) -> Result<String, CodecError> {
        self.read_str_bounded(MAX_TEXT_LEN)
    }

    pub fn read_id(&mut self) -> Result<String, CodecError> {
        self.read_str_bounded(MAX_ID_LEN)
    }

    pub fn read_non_empty_id(&mut self) -> Result<String, CodecError> {
        let s = self.read_id()?;
        if s.is_empty() {
            return Err(CodecError::InvalidValue("identifier must not be empty"));
        }
        Ok(s)
    }

    pub fn read_opt_id(&mut self) -> Result<Option<String>, CodecError> {
        match self.read_u8()? {
            0 => Ok(None),
            1 => Ok(Some(self.read_non_empty_id()?)),
            _ => Err(CodecError::InvalidValue("Option tag must be 0 or 1")),
        }
    }

    pub fn finish(&self) -> Result<(), CodecError> {
        if self.offset != self.bytes.len() {
            return Err(CodecError::TrailingBytes);
        }
        Ok(())
    }
}
