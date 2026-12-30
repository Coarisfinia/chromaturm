//! Bounds-checked binary wire codec helpers shared by `lib-worldgen-contract` and `slice-worldgen`.

use chromaturm_slice_sdk::{ChunkCoord, CodecError, VoxelPos};

use crate::{BiomeId, MAX_IDENTIFIER_LEN, PrefabId, WorldSeed};

pub fn write_u16(out: &mut Vec<u8>, value: u16) {
    out.extend_from_slice(&value.to_le_bytes());
}

pub fn write_u32(out: &mut Vec<u8>, value: u32) {
    out.extend_from_slice(&value.to_le_bytes());
}

pub fn write_u64(out: &mut Vec<u8>, value: u64) {
    out.extend_from_slice(&value.to_le_bytes());
}

pub fn write_i32(out: &mut Vec<u8>, value: i32) {
    out.extend_from_slice(&value.to_le_bytes());
}

pub fn write_str(out: &mut Vec<u8>, s: &str) {
    let len = u32::try_from(s.len()).unwrap_or(u32::MAX);
    write_u32(out, len);
    out.extend_from_slice(s.as_bytes());
}

pub fn write_voxel_pos(out: &mut Vec<u8>, pos: VoxelPos) {
    write_i32(out, pos.x);
    write_i32(out, pos.y);
    write_i32(out, pos.z);
}

pub fn write_chunk_coord(out: &mut Vec<u8>, chunk: ChunkCoord) {
    write_i32(out, chunk.x);
    write_i32(out, chunk.y);
    write_i32(out, chunk.z);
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

    pub fn read_bool(&mut self) -> Result<bool, CodecError> {
        match self.read_u8()? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(CodecError::InvalidValue("bool byte must be 0 or 1")),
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

    pub fn read_u64(&mut self) -> Result<u64, CodecError> {
        let b = self.read_slice(8)?;
        Ok(u64::from_le_bytes([
            b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7],
        ]))
    }

    pub fn read_i32(&mut self) -> Result<i32, CodecError> {
        let b = self.read_slice(4)?;
        Ok(i32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    pub fn read_str(&mut self) -> Result<String, CodecError> {
        let len = self.read_u32()? as usize;
        if len > MAX_IDENTIFIER_LEN {
            return Err(CodecError::InvalidValue(
                "string exceeds MAX_IDENTIFIER_LEN",
            ));
        }
        let raw = self.read_slice(len)?;
        std::str::from_utf8(raw)
            .map(str::to_string)
            .map_err(|_| CodecError::InvalidUtf8)
    }

    pub fn read_non_empty_str(&mut self) -> Result<String, CodecError> {
        let s = self.read_str()?;
        if s.is_empty() {
            return Err(CodecError::InvalidValue("string must not be empty"));
        }
        Ok(s)
    }

    pub fn read_voxel_pos(&mut self) -> Result<VoxelPos, CodecError> {
        Ok(VoxelPos::new(
            self.read_i32()?,
            self.read_i32()?,
            self.read_i32()?,
        ))
    }

    pub fn read_chunk_coord(&mut self) -> Result<ChunkCoord, CodecError> {
        Ok(ChunkCoord::new(
            self.read_i32()?,
            self.read_i32()?,
            self.read_i32()?,
        ))
    }

    pub fn read_world_seed(&mut self) -> Result<WorldSeed, CodecError> {
        Ok(WorldSeed(self.read_u64()?))
    }

    pub fn read_biome_id(&mut self) -> Result<BiomeId, CodecError> {
        let id = BiomeId::from_u64(self.read_u64()?);
        if id.as_u64() == 0 {
            return Err(CodecError::InvalidValue("BiomeId must be non-zero"));
        }
        Ok(id)
    }

    pub fn read_prefab_id(&mut self) -> Result<PrefabId, CodecError> {
        let id = PrefabId::from_u64(self.read_u64()?);
        if id.as_u64() == 0 {
            return Err(CodecError::InvalidValue("PrefabId must be non-zero"));
        }
        Ok(id)
    }

    pub fn finish(&self) -> Result<(), CodecError> {
        if self.offset == self.bytes.len() {
            Ok(())
        } else {
            Err(CodecError::TrailingBytes)
        }
    }
}
