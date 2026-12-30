use chromaturm_slice_sdk::{CodecError, EntityId};

use crate::{MAX_DOC_TEXT_LEN, MAX_IDENTIFIER_LEN, StatId};

// =============================================================================
// Bounds-checked wire codec helpers
// =============================================================================

pub(crate) fn write_entity(out: &mut Vec<u8>, entity: EntityId) {
    out.extend_from_slice(&entity.to_u64().to_le_bytes());
}

pub(crate) fn write_stat_id(out: &mut Vec<u8>, stat_id: StatId) {
    out.extend_from_slice(&stat_id.as_u64().to_le_bytes());
}

pub(crate) fn write_opt_stat_id(out: &mut Vec<u8>, value: Option<StatId>) {
    match value {
        Some(id) => {
            out.push(1);
            write_stat_id(out, id);
        }
        None => out.push(0),
    }
}

pub(crate) fn write_f32(out: &mut Vec<u8>, value: f32) {
    out.extend_from_slice(&value.to_le_bytes());
}

pub(crate) fn write_opt_f32(out: &mut Vec<u8>, value: Option<f32>) {
    match value {
        Some(v) => {
            out.push(1);
            write_f32(out, v);
        }
        None => out.push(0),
    }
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

pub(crate) fn write_str(out: &mut Vec<u8>, s: &str) {
    let len = u32::try_from(s.len()).unwrap_or(u32::MAX);
    out.extend_from_slice(&len.to_le_bytes());
    out.extend_from_slice(s.as_bytes());
}

/// Bounds-checked sequential wire reader shared across contract types and snapshots.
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

    pub fn read_u16(&mut self) -> Result<u16, CodecError> {
        let b = self.read_slice(2)?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }

    pub fn read_u32(&mut self) -> Result<u32, CodecError> {
        let b = self.read_slice(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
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

    pub fn read_stat_id(&mut self) -> Result<StatId, CodecError> {
        let id = StatId::from_u64(self.read_u64()?);
        if id.as_u64() == 0 {
            return Err(CodecError::InvalidValue("StatId must be non-zero"));
        }
        Ok(id)
    }

    pub fn read_opt_stat_id(&mut self) -> Result<Option<StatId>, CodecError> {
        match self.read_u8()? {
            0 => Ok(None),
            1 => Ok(Some(self.read_stat_id()?)),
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

    pub fn read_opt_finite_f32(&mut self) -> Result<Option<f32>, CodecError> {
        match self.read_u8()? {
            0 => Ok(None),
            1 => Ok(Some(self.read_finite_f32()?)),
            _ => Err(CodecError::InvalidValue("Option tag must be 0 or 1")),
        }
    }

    pub fn read_opt_u32(&mut self) -> Result<Option<u32>, CodecError> {
        match self.read_u8()? {
            0 => Ok(None),
            1 => Ok(Some(self.read_u32()?)),
            _ => Err(CodecError::InvalidValue("Option tag must be 0 or 1")),
        }
    }

    pub fn read_str(&mut self) -> Result<String, CodecError> {
        let len = self.read_u32()? as usize;
        if len > MAX_IDENTIFIER_LEN {
            return Err(CodecError::InvalidValue("string exceeds maximum length"));
        }
        let raw = self.read_slice(len)?;
        std::str::from_utf8(raw)
            .map(ToOwned::to_owned)
            .map_err(|_| CodecError::InvalidUtf8)
    }

    pub fn read_doc_str(&mut self) -> Result<String, CodecError> {
        let len = self.read_u32()? as usize;
        if len > MAX_DOC_TEXT_LEN {
            return Err(CodecError::InvalidValue(
                "doc string exceeds maximum length",
            ));
        }
        let raw = self.read_slice(len)?;
        std::str::from_utf8(raw)
            .map(ToOwned::to_owned)
            .map_err(|_| CodecError::InvalidUtf8)
    }

    pub fn read_non_empty_str(&mut self) -> Result<String, CodecError> {
        let s = self.read_str()?;
        if s.is_empty() {
            return Err(CodecError::InvalidValue("identifier must not be empty"));
        }
        Ok(s)
    }

    pub fn finish(&self) -> Result<(), CodecError> {
        if self.offset != self.bytes.len() {
            return Err(CodecError::TrailingBytes);
        }
        Ok(())
    }
}
