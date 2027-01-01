//! Tier 1 Core value types mirroring `interface types` in `wit/core-protocol.wit`.

use core::fmt;

use crate::typed_key::CodecError;

/// Generational entity identifier preventing stale-handle ABA reuse bugs.
#[derive(
    serde::Serialize, serde::Deserialize, Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash,
)]
pub struct EntityId {
    pub index: u32,
    pub generation: u32,
}

impl EntityId {
    pub const fn new(index: u32, generation: u32) -> Self {
        Self { index, generation }
    }

    pub const fn to_u64(self) -> u64 {
        ((self.generation as u64) << 32) | (self.index as u64)
    }

    pub const fn from_u64(raw: u64) -> Self {
        Self {
            index: raw as u32,
            generation: (raw >> 32) as u32,
        }
    }
}

impl fmt::Display for EntityId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "entity({}:g{})", self.index, self.generation)
    }
}

/// Integer world-space voxel coordinate.
#[derive(
    serde::Serialize,
    serde::Deserialize,
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Default,
)]
pub struct VoxelPos {
    pub x: i32,
    pub y: i32,
    pub z: i32,
}

impl VoxelPos {
    pub const fn new(x: i32, y: i32, z: i32) -> Self {
        Self { x, y, z }
    }
}

/// Coordinate of a `32x32x32` voxel chunk in chunk space.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct ChunkCoord {
    pub x: i32,
    pub y: i32,
    pub z: i32,
}

impl ChunkCoord {
    pub const fn new(x: i32, y: i32, z: i32) -> Self {
        Self { x, y, z }
    }
}

/// 3D floating-point vector.
#[derive(serde::Serialize, serde::Deserialize, Debug, Clone, Copy, PartialEq, Default)]
pub struct Vec3 {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

impl Vec3 {
    pub const ZERO: Self = Self::new(0.0, 0.0, 0.0);
    pub const ONE: Self = Self::new(1.0, 1.0, 1.0);

    pub const fn new(x: f32, y: f32, z: f32) -> Self {
        Self { x, y, z }
    }

    pub fn lerp(self, other: Self, t: f32) -> Self {
        Self {
            x: self.x + (other.x - self.x) * t,
            y: self.y + (other.y - self.y) * t,
            z: self.z + (other.z - self.z) * t,
        }
    }

    pub fn distance(self, other: Self) -> f32 {
        let dx = other.x - self.x;
        let dy = other.y - self.y;
        let dz = other.z - self.z;
        (dx * dx + dy * dy + dz * dz).sqrt()
    }
}

/// Unit quaternion representing a 3D orientation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Quat {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub w: f32,
}

impl Quat {
    pub const IDENTITY: Self = Self {
        x: 0.0,
        y: 0.0,
        z: 0.0,
        w: 1.0,
    };

    pub fn nlerp(self, other: Self, t: f32) -> Self {
        let dot = self.x * other.x + self.y * other.y + self.z * other.z + self.w * other.w;
        let sign = if dot < 0.0 { -1.0 } else { 1.0 };
        let rx = self.x + (other.x * sign - self.x) * t;
        let ry = self.y + (other.y * sign - self.y) * t;
        let rz = self.z + (other.z * sign - self.z) * t;
        let rw = self.w + (other.w * sign - self.w) * t;
        let len = (rx * rx + ry * ry + rz * rz + rw * rw).sqrt();
        if len > 0.0 {
            Self {
                x: rx / len,
                y: ry / len,
                z: rz / len,
                w: rw / len,
            }
        } else {
            Self::IDENTITY
        }
    }
}

impl Default for Quat {
    fn default() -> Self {
        Self::IDENTITY
    }
}

/// World-space spatial transform.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Transform {
    pub position: Vec3,
    pub rotation: Quat,
    pub scale: Vec3,
}

impl Transform {
    pub const IDENTITY: Self = Self {
        position: Vec3::ZERO,
        rotation: Quat::IDENTITY,
        scale: Vec3::ONE,
    };

    pub const fn from_xyz(x: f32, y: f32, z: f32) -> Self {
        Self {
            position: Vec3::new(x, y, z),
            rotation: Quat::IDENTITY,
            scale: Vec3::ONE,
        }
    }

    pub fn interpolate(self, target: Self, alpha: f32) -> Self {
        let t = alpha.clamp(0.0, 1.0);
        Self {
            position: self.position.lerp(target.position, t),
            rotation: self.rotation.nlerp(target.rotation, t),
            scale: self.scale.lerp(target.scale, t),
        }
    }
}

impl Default for Transform {
    fn default() -> Self {
        Self::IDENTITY
    }
}

/// Stable render mesh / palette asset handle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct RenderMeshId(pub u64);

/// Voxel material palette index (`0` = empty / air).
pub type VoxelMaterialId = u16;

/// 2D face-atlas expression slot projected onto stylized colonist heads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[repr(u8)]
pub enum ExpressionId {
    #[default]
    Neutral = 0,
    Happy = 1,
    Annoyed = 2,
    Caffeinated = 3,
    Exhausted = 4,
    CyberpsychosisTwitch = 5,
}

impl ExpressionId {
    /// Integer UV atlas index consumed directly by the stylized colonist face shader.
    pub const fn atlas_index(self) -> u32 {
        self as u32
    }

    /// Converts a serialized discriminant byte into an [`ExpressionId`].
    pub const fn from_u8(raw: u8) -> Result<Self, CodecError> {
        match raw {
            0 => Ok(Self::Neutral),
            1 => Ok(Self::Happy),
            2 => Ok(Self::Annoyed),
            3 => Ok(Self::Caffeinated),
            4 => Ok(Self::Exhausted),
            5 => Ok(Self::CyberpsychosisTwitch),
            _ => Err(CodecError::InvalidValue(
                "invalid ExpressionId discriminant",
            )),
        }
    }
}

/// Granular personal needs tracked for colonists ("Tenants" / "Runners").
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u8)]
pub enum NeedKind {
    Hunger = 0,
    Sleep = 1,
    Entertainment = 2,
    Caffeine = 3,
    Bandwidth = 4,
    Social = 5,
    StreetCred = 6,
    Mood = 7,
}

impl NeedKind {
    pub const ALL: [NeedKind; 8] = [
        NeedKind::Hunger,
        NeedKind::Sleep,
        NeedKind::Entertainment,
        NeedKind::Caffeine,
        NeedKind::Bandwidth,
        NeedKind::Social,
        NeedKind::StreetCred,
        NeedKind::Mood,
    ];

    /// Converts a serialized discriminant byte into a [`NeedKind`].
    pub const fn from_u8(raw: u8) -> Result<Self, CodecError> {
        match raw {
            0 => Ok(Self::Hunger),
            1 => Ok(Self::Sleep),
            2 => Ok(Self::Entertainment),
            3 => Ok(Self::Caffeine),
            4 => Ok(Self::Bandwidth),
            5 => Ok(Self::Social),
            6 => Ok(Self::StreetCred),
            7 => Ok(Self::Mood),
            _ => Err(CodecError::InvalidValue("invalid NeedKind discriminant")),
        }
    }
}

/// Wire header for Tier 3 `TypedKey<V>` lookups across the WASM boundary.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct TypedKeyHeader {
    pub namespace: String,
    pub id: u64,
    pub schema_hash: u64,
}

impl TypedKeyHeader {
    pub fn new(namespace: impl Into<String>, id: u64, schema_hash: u64) -> Self {
        Self {
            namespace: namespace.into(),
            id,
            schema_hash,
        }
    }
}

/// Versioned binary snapshot produced by a slice's `save()` and restored via `load()`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot {
    pub schema_version: u32,
    pub payload: Vec<u8>,
}

impl Snapshot {
    pub fn new(schema_version: u32, payload: Vec<u8>) -> Self {
        Self {
            schema_version,
            payload,
        }
    }

    pub fn empty(schema_version: u32) -> Self {
        Self {
            schema_version,
            payload: Vec::new(),
        }
    }
}
