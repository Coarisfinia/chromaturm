//! Bounds-checked, UTF-8-safe deterministic binary codec helpers for `lib-factions-contract`.

use chromaturm_slice_sdk::{CodecError, EntityId, VoxelPos};

/// Maximum UTF-8 byte length for any string field in `lib-factions-contract`.
pub const MAX_STR_LEN: usize = 128;

/// Maximum entity IDs encoded in a single list (garrison, raiders, freed pawns).
pub const MAX_ENTITY_LIST_LEN: usize = 256;

pub fn write_u16(out: &mut Vec<u8>, v: u16) {
    out.extend_from_slice(&v.to_le_bytes());
}

pub fn write_u32(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_le_bytes());
}

pub fn write_i32(out: &mut Vec<u8>, v: i32) {
    out.extend_from_slice(&v.to_le_bytes());
}

pub fn write_u64(out: &mut Vec<u8>, v: u64) {
    out.extend_from_slice(&v.to_le_bytes());
}

pub fn write_entity(out: &mut Vec<u8>, id: EntityId) {
    write_u64(out, id.to_u64());
}

pub fn write_opt_entity(out: &mut Vec<u8>, id: Option<EntityId>) {
    match id {
        Some(ent) => {
            out.push(1);
            write_entity(out, ent);
        }
        None => out.push(0),
    }
}

pub fn write_opt_u64(out: &mut Vec<u8>, value: Option<u64>) {
    match value {
        Some(v) => {
            out.push(1);
            write_u64(out, v);
        }
        None => out.push(0),
    }
}

pub fn write_voxel(out: &mut Vec<u8>, pos: VoxelPos) {
    write_i32(out, pos.x);
    write_i32(out, pos.y);
    write_i32(out, pos.z);
}

pub fn write_str(out: &mut Vec<u8>, s: &str) {
    let mut end = s.len().min(MAX_STR_LEN);
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    let bytes = &s.as_bytes()[..end];
    write_u32(out, u32::try_from(bytes.len()).unwrap_or(0));
    out.extend_from_slice(bytes);
}

/// Maximum string list length encoded in a single list (archetype tags, vibes).
pub const MAX_STR_LIST_LEN: usize = 32;

pub fn write_opt_str(out: &mut Vec<u8>, value: Option<&str>) {
    match value {
        Some(v) => {
            out.push(1);
            write_str(out, v);
        }
        None => out.push(0),
    }
}

pub fn write_str_list(out: &mut Vec<u8>, items: &[String], max_len: usize) {
    let cap = max_len.min(MAX_STR_LIST_LEN);
    let count = items.len().min(cap);
    write_u32(out, u32::try_from(count).unwrap_or(0));
    for item in items.iter().take(count) {
        write_str(out, item);
    }
}

pub fn write_entity_list(out: &mut Vec<u8>, ids: &[EntityId], max_len: usize) {
    let cap = max_len.min(MAX_ENTITY_LIST_LEN);
    let count = ids.len().min(cap);
    write_u32(out, u32::try_from(count).unwrap_or(0));
    for &id in ids.iter().take(count) {
        write_entity(out, id);
    }
}

/// Cursor-based bounds-checked little-endian reader.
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

    pub fn read_u16(&mut self) -> Result<u16, CodecError> {
        Ok(u16::from_le_bytes(
            self.read_slice(2)?.try_into().expect("2"),
        ))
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

    pub fn read_opt_u64(&mut self) -> Result<Option<u64>, CodecError> {
        if self.read_bool()? {
            Ok(Some(self.read_u64()?))
        } else {
            Ok(None)
        }
    }

    pub fn read_voxel(&mut self) -> Result<VoxelPos, CodecError> {
        Ok(VoxelPos::new(
            self.read_i32()?,
            self.read_i32()?,
            self.read_i32()?,
        ))
    }

    pub fn read_str(&mut self) -> Result<String, CodecError> {
        let len = self.read_u32()? as usize;
        if len > MAX_STR_LEN {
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

    pub fn read_str_list(&mut self, max_len: usize) -> Result<Vec<String>, CodecError> {
        let cap = max_len.min(MAX_STR_LIST_LEN);
        let count = self.read_u32()? as usize;
        if count > cap {
            return Err(CodecError::InvalidValue("string list length exceeds limit"));
        }
        let mut out = Vec::with_capacity(count);
        for _ in 0..count {
            out.push(self.read_str()?);
        }
        Ok(out)
    }

    pub fn read_entity_list(&mut self, max_len: usize) -> Result<Vec<EntityId>, CodecError> {
        let cap = max_len.min(MAX_ENTITY_LIST_LEN);
        let count = self.read_u32()? as usize;
        if count > cap {
            return Err(CodecError::InvalidValue("entity list length exceeds limit"));
        }
        let mut out = Vec::with_capacity(count);
        for _ in 0..count {
            out.push(self.read_entity()?);
        }
        Ok(out)
    }

    pub fn finish(self) -> Result<(), CodecError> {
        if self.cursor == self.bytes.len() {
            Ok(())
        } else {
            Err(CodecError::TrailingBytes)
        }
    }
}
