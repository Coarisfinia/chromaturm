//! Strictly typed modular room prefab descriptors ([`PrefabId`], [`PrefabKey`],
//! [`RoomPrefabDesc`], [`PrefabVoxel`], [`PrefabMarker`]).

use core::fmt;
use core::hash::{Hash, Hasher};
use core::marker::PhantomData;

use chromaturm_slice_sdk::{CodecError, VoxelMaterialId, VoxelPos, fnv1a_64_str};

use crate::codec::{ByteReader, write_str, write_u16, write_u32, write_u64, write_voxel_pos};
use crate::{MAX_IDENTIFIER_LEN, MAX_PREFAB_DIM, MAX_PREFAB_MARKERS, MAX_PREFAB_VOXELS};

/// 8-byte `Copy` deterministic identifier for a modular room prefab.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PrefabId(pub u64);

impl PrefabId {
    pub const fn from_canonical_name(canonical_name: &str) -> Self {
        Self(fnv1a_64_str(canonical_name))
    }

    pub const fn as_u64(self) -> u64 {
        self.0
    }

    pub const fn from_u64(raw: u64) -> Self {
        Self(raw)
    }
}

impl fmt::Display for PrefabId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "prefab(0x{:016x})", self.0)
    }
}

/// Open compile-time marker trait implemented by zero-sized room prefab tag types.
pub trait PrefabTag: Copy + 'static {
    const CANONICAL_NAME: &'static str;
    const ID: PrefabId = PrefabId::from_canonical_name(Self::CANONICAL_NAME);
}

/// Zero-sized, `Copy` compile-time typed handle for a prefab tag `P`.
pub struct PrefabKey<P: PrefabTag>(PhantomData<fn() -> P>);

impl<P: PrefabTag> PrefabKey<P> {
    pub const fn new() -> Self {
        Self(PhantomData)
    }

    pub const fn id(self) -> PrefabId {
        P::ID
    }

    pub const fn canonical_name(self) -> &'static str {
        P::CANONICAL_NAME
    }
}

impl<P: PrefabTag> Clone for PrefabKey<P> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<P: PrefabTag> Copy for PrefabKey<P> {}

impl<P: PrefabTag> Default for PrefabKey<P> {
    fn default() -> Self {
        Self::new()
    }
}

impl<P: PrefabTag> PartialEq for PrefabKey<P> {
    fn eq(&self, _other: &Self) -> bool {
        true
    }
}

impl<P: PrefabTag> Eq for PrefabKey<P> {}

impl<P: PrefabTag> Hash for PrefabKey<P> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        P::ID.hash(state);
    }
}

impl<P: PrefabTag> fmt::Debug for PrefabKey<P> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "PrefabKey({:?}, {})", P::CANONICAL_NAME, P::ID)
    }
}

/// Declares a zero-sized [`PrefabTag`] type bound to a compile-time canonical `namespace:name`.
#[macro_export]
macro_rules! define_prefab_tag {
    ($(#[$meta:meta])* $vis:vis struct $name:ident = $canonical:literal $(;)?) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
        $vis struct $name;

        impl $crate::PrefabTag for $name {
            const CANONICAL_NAME: &'static str = $canonical;
        }
    };
    ($(#[$meta:meta])* $vis:vis struct $name:ident = $canonical:literal, const $key_const:ident $(;)?) => {
        $crate::define_prefab_tag!($(#[$meta])* $vis struct $name = $canonical);
        $vis const $key_const: $crate::PrefabKey<$name> = $crate::PrefabKey::new();
    };
}

/// Semantic marker inside a modular [`RoomPrefabDesc`] for props, loot, windows, and doorways.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u8)]
pub enum PrefabMarkerKind {
    LootCache = 0,
    PropTerminal = 1,
    VendingSlot = 2,
    LightFixture = 3,
    VentShaft = 4,
    Doorway = 5,
    BackWindow = 6,
}

impl PrefabMarkerKind {
    pub const fn as_u8(self) -> u8 {
        self as u8
    }

    pub const fn from_u8(raw: u8) -> Result<Self, CodecError> {
        match raw {
            0 => Ok(Self::LootCache),
            1 => Ok(Self::PropTerminal),
            2 => Ok(Self::VendingSlot),
            3 => Ok(Self::LightFixture),
            4 => Ok(Self::VentShaft),
            5 => Ok(Self::Doorway),
            6 => Ok(Self::BackWindow),
            _ => Err(CodecError::InvalidValue(
                "unknown PrefabMarkerKind discriminant",
            )),
        }
    }
}

/// A local voxel cell in a [`RoomPrefabDesc`] (`material == 0` carves air for interiors/doors/windows).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PrefabVoxel {
    pub offset: VoxelPos,
    pub material: VoxelMaterialId,
}

/// A local semantic marker in a [`RoomPrefabDesc`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PrefabMarker {
    pub offset: VoxelPos,
    pub kind: PrefabMarkerKind,
}

/// Pure data modular architectural room stamp registered with `slice-worldgen`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoomPrefabDesc {
    pub prefab_id: PrefabId,
    pub canonical_name: String,
    pub display_name: String,
    pub owner_slice: String,
    pub width: u8,
    pub height: u8,
    pub depth: u8,
    pub voxels: Vec<PrefabVoxel>,
    pub markers: Vec<PrefabMarker>,
}

impl RoomPrefabDesc {
    pub fn for_key<P: PrefabTag>(
        key: PrefabKey<P>,
        display_name: impl Into<String>,
        owner_slice: impl Into<String>,
        width: u8,
        height: u8,
        depth: u8,
    ) -> Self {
        Self {
            prefab_id: key.id(),
            canonical_name: key.canonical_name().to_string(),
            display_name: display_name.into(),
            owner_slice: owner_slice.into(),
            width,
            height,
            depth,
            voxels: Vec::new(),
            markers: Vec::new(),
        }
    }

    pub fn with_voxels(mut self, voxels: Vec<PrefabVoxel>) -> Self {
        self.voxels = voxels;
        self
    }

    pub fn with_markers(mut self, markers: Vec<PrefabMarker>) -> Self {
        self.markers = markers;
        self
    }

    pub fn validate(&self) -> Result<(), CodecError> {
        if self.prefab_id.as_u64() == 0 {
            return Err(CodecError::InvalidValue(
                "RoomPrefabDesc prefab_id must be non-zero",
            ));
        }
        if self.canonical_name.is_empty() || self.canonical_name.len() > MAX_IDENTIFIER_LEN {
            return Err(CodecError::InvalidValue(
                "RoomPrefabDesc canonical_name out of bounds",
            ));
        }
        if self.display_name.len() > MAX_IDENTIFIER_LEN {
            return Err(CodecError::InvalidValue(
                "RoomPrefabDesc display_name too long",
            ));
        }
        if self.owner_slice.is_empty() || self.owner_slice.len() > MAX_IDENTIFIER_LEN {
            return Err(CodecError::InvalidValue(
                "RoomPrefabDesc owner_slice out of bounds",
            ));
        }
        if self.width == 0
            || self.height == 0
            || self.depth == 0
            || self.width > MAX_PREFAB_DIM
            || self.height > MAX_PREFAB_DIM
            || self.depth > MAX_PREFAB_DIM
        {
            return Err(CodecError::InvalidValue(
                "RoomPrefabDesc dimensions must be in 1..=MAX_PREFAB_DIM",
            ));
        }
        if self.voxels.len() > MAX_PREFAB_VOXELS {
            return Err(CodecError::InvalidValue(
                "RoomPrefabDesc voxels count exceeds MAX_PREFAB_VOXELS",
            ));
        }
        if self.markers.len() > MAX_PREFAB_MARKERS {
            return Err(CodecError::InvalidValue(
                "RoomPrefabDesc markers count exceeds MAX_PREFAB_MARKERS",
            ));
        }
        for v in &self.voxels {
            if v.offset.x < 0
                || v.offset.y < 0
                || v.offset.z < 0
                || v.offset.x >= i32::from(self.width)
                || v.offset.y >= i32::from(self.height)
                || v.offset.z >= i32::from(self.depth)
            {
                return Err(CodecError::InvalidValue(
                    "RoomPrefabDesc voxel offset out of bounds",
                ));
            }
        }
        for m in &self.markers {
            if m.offset.x < 0
                || m.offset.y < 0
                || m.offset.z < 0
                || m.offset.x >= i32::from(self.width)
                || m.offset.y >= i32::from(self.height)
                || m.offset.z >= i32::from(self.depth)
            {
                return Err(CodecError::InvalidValue(
                    "RoomPrefabDesc marker offset out of bounds",
                ));
            }
        }
        Ok(())
    }

    pub fn encode_bytes(&self, out: &mut Vec<u8>) {
        write_u64(out, self.prefab_id.as_u64());
        write_str(out, &self.canonical_name);
        write_str(out, &self.display_name);
        write_str(out, &self.owner_slice);
        out.push(self.width);
        out.push(self.height);
        out.push(self.depth);
        let v_count = u32::try_from(self.voxels.len()).unwrap_or(u32::MAX);
        write_u32(out, v_count);
        for v in &self.voxels {
            write_voxel_pos(out, v.offset);
            write_u16(out, v.material);
        }
        let m_count = u32::try_from(self.markers.len()).unwrap_or(u32::MAX);
        write_u32(out, m_count);
        for m in &self.markers {
            write_voxel_pos(out, m.offset);
            out.push(m.kind.as_u8());
        }
    }

    pub fn decode_from(reader: &mut ByteReader<'_>) -> Result<Self, CodecError> {
        let prefab_id = reader.read_prefab_id()?;
        let canonical_name = reader.read_non_empty_str()?;
        let display_name = reader.read_str()?;
        let owner_slice = reader.read_non_empty_str()?;
        let width = reader.read_u8()?;
        let height = reader.read_u8()?;
        let depth = reader.read_u8()?;
        let v_count = reader.read_u32()? as usize;
        if v_count > MAX_PREFAB_VOXELS {
            return Err(CodecError::InvalidValue(
                "RoomPrefabDesc voxels count exceeds MAX_PREFAB_VOXELS",
            ));
        }
        let mut voxels = Vec::with_capacity(v_count);
        for _ in 0..v_count {
            let offset = reader.read_voxel_pos()?;
            let material = reader.read_u16()?;
            voxels.push(PrefabVoxel { offset, material });
        }
        let m_count = reader.read_u32()? as usize;
        if m_count > MAX_PREFAB_MARKERS {
            return Err(CodecError::InvalidValue(
                "RoomPrefabDesc markers count exceeds MAX_PREFAB_MARKERS",
            ));
        }
        let mut markers = Vec::with_capacity(m_count);
        for _ in 0..m_count {
            let offset = reader.read_voxel_pos()?;
            let kind = PrefabMarkerKind::from_u8(reader.read_u8()?)?;
            markers.push(PrefabMarker { offset, kind });
        }
        let desc = Self {
            prefab_id,
            canonical_name,
            display_name,
            owner_slice,
            width,
            height,
            depth,
            voxels,
            markers,
        };
        desc.validate()?;
        Ok(desc)
    }
}
