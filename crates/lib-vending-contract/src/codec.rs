//! Bounds-checked binary encoding and decoding helpers for `lib-vending-contract`.

use chromaturm_slice_sdk::{CodecError, EntityId, VoxelPos};
use lib_inventory_contract::EntityLocation;
use lib_render_desc::{SocketId, SocketZone};

/// Defensive upper bound for decoded variable-length vectors.
pub const MAX_VEC_LEN: usize = 256;
/// Defensive upper bound for decoded UTF-8 strings (bytes).
pub const MAX_STR_LEN: usize = 4096;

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

    pub fn read_exact(&mut self, len: usize) -> Result<&'a [u8], CodecError> {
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
        Ok(self.read_exact(1)?[0])
    }

    pub fn read_bool(&mut self) -> Result<bool, CodecError> {
        match self.read_u8()? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(CodecError::InvalidValue("invalid bool byte")),
        }
    }

    pub fn read_u32(&mut self) -> Result<u32, CodecError> {
        let buf: [u8; 4] = self
            .read_exact(4)?
            .try_into()
            .map_err(|_| CodecError::UnexpectedEof)?;
        Ok(u32::from_le_bytes(buf))
    }

    pub fn read_u64(&mut self) -> Result<u64, CodecError> {
        let buf: [u8; 8] = self
            .read_exact(8)?
            .try_into()
            .map_err(|_| CodecError::UnexpectedEof)?;
        Ok(u64::from_le_bytes(buf))
    }

    pub fn read_finite_f32(&mut self) -> Result<f32, CodecError> {
        let buf: [u8; 4] = self
            .read_exact(4)?
            .try_into()
            .map_err(|_| CodecError::UnexpectedEof)?;
        let val = f32::from_le_bytes(buf);
        if !val.is_finite() {
            return Err(CodecError::InvalidValue("non-finite f32"));
        }
        Ok(val)
    }

    pub fn read_entity(&mut self) -> Result<EntityId, CodecError> {
        Ok(EntityId::from_u64(self.read_u64()?))
    }

    pub fn read_opt_entity(&mut self) -> Result<Option<EntityId>, CodecError> {
        match self.read_u8()? {
            0 => Ok(None),
            1 => Ok(Some(self.read_entity()?)),
            _ => Err(CodecError::InvalidValue("invalid Option<EntityId> tag")),
        }
    }

    pub fn read_len(&mut self, max: usize) -> Result<usize, CodecError> {
        let len = self.read_u32()? as usize;
        if len > max {
            return Err(CodecError::InvalidValue("collection length exceeds limit"));
        }
        Ok(len)
    }

    pub fn read_str(&mut self) -> Result<String, CodecError> {
        let len = self.read_len(MAX_STR_LEN)?;
        let raw = self.read_exact(len)?;
        let s = std::str::from_utf8(raw).map_err(|_| CodecError::InvalidUtf8)?;
        Ok(s.to_string())
    }

    pub fn read_i32(&mut self) -> Result<i32, CodecError> {
        let buf: [u8; 4] = self
            .read_exact(4)?
            .try_into()
            .map_err(|_| CodecError::UnexpectedEof)?;
        Ok(i32::from_le_bytes(buf))
    }

    pub fn read_location(&mut self) -> Result<EntityLocation, CodecError> {
        match self.read_u8()? {
            0 => Ok(EntityLocation::Placed(VoxelPos::new(
                self.read_i32()?,
                self.read_i32()?,
                self.read_i32()?,
            ))),
            1 => Ok(EntityLocation::CarriedBy(self.read_entity()?)),
            2 => Ok(EntityLocation::ContainedIn(self.read_entity()?)),
            3 => {
                let wearer = self.read_entity()?;
                let socket = SocketId::from_u8(self.read_u8()?)
                    .ok_or(CodecError::InvalidValue("unknown SocketId"))?;
                let zone = SocketZone::from_u8(self.read_u8()?)
                    .ok_or(CodecError::InvalidValue("unknown SocketZone"))?;
                Ok(EntityLocation::EquippedOn {
                    wearer,
                    socket,
                    zone,
                })
            }
            _ => Err(CodecError::InvalidValue("unknown EntityLocation tag")),
        }
    }

    pub fn finish(self) -> Result<(), CodecError> {
        if self.offset != self.bytes.len() {
            return Err(CodecError::TrailingBytes);
        }
        Ok(())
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

pub fn write_f32(out: &mut Vec<u8>, value: f32) {
    out.extend_from_slice(&value.to_le_bytes());
}

pub fn write_str(out: &mut Vec<u8>, s: &str) {
    let mut len = s.len().min(MAX_STR_LEN);
    while len > 0 && !s.is_char_boundary(len) {
        len -= 1;
    }
    let len_u32 = u32::try_from(len).unwrap_or(0);
    out.extend_from_slice(&len_u32.to_le_bytes());
    out.extend_from_slice(&s.as_bytes()[..len]);
}

pub fn write_location(out: &mut Vec<u8>, loc: EntityLocation) {
    loc.encode_into(out);
}
