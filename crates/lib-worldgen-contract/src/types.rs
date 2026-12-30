//! Strictly typed worldgen primitives: [`WorldSeed`], [`WorldChunkId`], [`StratumLayer`],
//! compile-time [`BiomeId`]/[`BiomeKey`] (`define_biome_tag!`), and [`BiomeSpec`].

use core::fmt;
use core::hash::{Hash, Hasher};
use core::marker::PhantomData;

use chromaturm_slice_sdk::{ChunkCoord, CodecError, VoxelMaterialId, VoxelPos, fnv1a_64_str};

use crate::codec::{ByteReader, write_i32, write_str, write_u16, write_u32, write_u64};
use crate::{CHUNK_SIZE, MAX_BIOME_PREFAB_WEIGHTS, MAX_IDENTIFIER_LEN, PrefabId};

/// Strongly typed 64-bit deterministic seed for procedural world generation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct WorldSeed(pub u64);

impl WorldSeed {
    pub const fn new(raw: u64) -> Self {
        Self(raw)
    }

    pub const fn as_u64(self) -> u64 {
        self.0
    }

    /// Deterministically mixes this seed with a domain salt and 3 integer coordinates
    /// using SplitMix64 finalizer math (100% platform-independent integer arithmetic).
    pub const fn mix_coords(self, salt: u64, x: i32, y: i32, z: i32) -> u64 {
        let mut h = self.0 ^ salt.wrapping_mul(0x9E37_79B9_7F4A_7C15);
        h = splitmix64_step(h ^ (x as i64 as u64).wrapping_mul(0xBF58_476D_1CE4_E5B9));
        h = splitmix64_step(h ^ (y as i64 as u64).wrapping_mul(0x94D0_49BB_1331_11EB));
        splitmix64_step(h ^ (z as i64 as u64).wrapping_mul(0xD6E8_FEB8_6659_FD93))
    }
}

const fn splitmix64_step(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}

/// Type alias for a chunk coordinate in procedural worldgen space.
pub type WorldChunkId = ChunkCoord;

/// Converts a world-space [`VoxelPos`] to its containing [`ChunkCoord`] using Euclidean division.
pub const fn chunk_coord_for_voxel(pos: VoxelPos) -> ChunkCoord {
    ChunkCoord::new(
        pos.x.div_euclid(CHUNK_SIZE),
        pos.y.div_euclid(CHUNK_SIZE),
        pos.z.div_euclid(CHUNK_SIZE),
    )
}

/// Returns the minimum world-space [`VoxelPos`] corner of `chunk`.
pub const fn chunk_origin_voxel(chunk: ChunkCoord) -> VoxelPos {
    VoxelPos::new(
        chunk.x.saturating_mul(CHUNK_SIZE),
        chunk.y.saturating_mul(CHUNK_SIZE),
        chunk.z.saturating_mul(CHUNK_SIZE),
    )
}

/// Vertical megastructure strata from high neon skyline down to the geothermal darknet core.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u8)]
pub enum StratumLayer {
    /// High tower spires, skybridges, and corporate penthouses (`y >= 16`).
    Skyline = 0,
    /// Street-level sprawl, corporate plazas, and lower tower floors (`0 <= y < 16`).
    Street = 1,
    /// Undercity service tunnels, subways, and flooded cisterns (`-32 <= y < 0`).
    Undercity = 2,
    /// Sunken Old City ruins, buried plazas, and abandoned server vaults (`-64 <= y < -32`).
    SunkenOldCity = 3,
    /// Deep geothermal vents, magma conduits, and darknet core reactors (`y < -64`).
    GeothermalCore = 4,
}

impl StratumLayer {
    pub const ALL: [Self; 5] = [
        Self::Skyline,
        Self::Street,
        Self::Undercity,
        Self::SunkenOldCity,
        Self::GeothermalCore,
    ];

    pub const fn from_world_y(y: i32) -> Self {
        if y >= 16 {
            Self::Skyline
        } else if y >= 0 {
            Self::Street
        } else if y >= -32 {
            Self::Undercity
        } else if y >= -64 {
            Self::SunkenOldCity
        } else {
            Self::GeothermalCore
        }
    }

    pub const fn as_u8(self) -> u8 {
        self as u8
    }

    pub const fn from_u8(raw: u8) -> Result<Self, CodecError> {
        match raw {
            0 => Ok(Self::Skyline),
            1 => Ok(Self::Street),
            2 => Ok(Self::Undercity),
            3 => Ok(Self::SunkenOldCity),
            4 => Ok(Self::GeothermalCore),
            _ => Err(CodecError::InvalidValue(
                "unknown StratumLayer discriminant",
            )),
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Skyline => "Skyline",
            Self::Street => "Street",
            Self::Undercity => "Undercity",
            Self::SunkenOldCity => "Sunken Old City",
            Self::GeothermalCore => "Geothermal Core",
        }
    }
}

/// Ambient environmental hazard hint associated with a [`BiomeSpec`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
#[repr(u8)]
pub enum AmbientHazardKind {
    #[default]
    None = 0,
    AcidSmog = 1,
    FloodedCoolant = 2,
    HighVoltage = 3,
    ThermalVent = 4,
    DataStorm = 5,
}

impl AmbientHazardKind {
    pub const fn as_u8(self) -> u8 {
        self as u8
    }

    pub const fn from_u8(raw: u8) -> Result<Self, CodecError> {
        match raw {
            0 => Ok(Self::None),
            1 => Ok(Self::AcidSmog),
            2 => Ok(Self::FloodedCoolant),
            3 => Ok(Self::HighVoltage),
            4 => Ok(Self::ThermalVent),
            5 => Ok(Self::DataStorm),
            _ => Err(CodecError::InvalidValue(
                "unknown AmbientHazardKind discriminant",
            )),
        }
    }
}

// =============================================================================
// Compile-Time Strictly Typed Biome Identifiers (`BiomeId`, `BiomeTag`, `BiomeKey<B>`)
// =============================================================================

/// 8-byte `Copy` deterministic identifier for a biome, derived at compile time via
/// FNV-1a 64-bit hashing of its canonical `namespace:name` string.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BiomeId(pub u64);

impl BiomeId {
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

impl fmt::Display for BiomeId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "biome(0x{:016x})", self.0)
    }
}

/// Open compile-time marker trait implemented by zero-sized biome tag types.
pub trait BiomeTag: Copy + 'static {
    const CANONICAL_NAME: &'static str;
    const ID: BiomeId = BiomeId::from_canonical_name(Self::CANONICAL_NAME);
}

/// Zero-sized, `Copy` compile-time typed handle for a biome tag `B`.
pub struct BiomeKey<B: BiomeTag>(PhantomData<fn() -> B>);

impl<B: BiomeTag> BiomeKey<B> {
    pub const fn new() -> Self {
        Self(PhantomData)
    }

    pub const fn id(self) -> BiomeId {
        B::ID
    }

    pub const fn canonical_name(self) -> &'static str {
        B::CANONICAL_NAME
    }
}

impl<B: BiomeTag> Clone for BiomeKey<B> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<B: BiomeTag> Copy for BiomeKey<B> {}

impl<B: BiomeTag> Default for BiomeKey<B> {
    fn default() -> Self {
        Self::new()
    }
}

impl<B: BiomeTag> PartialEq for BiomeKey<B> {
    fn eq(&self, _other: &Self) -> bool {
        true
    }
}

impl<B: BiomeTag> Eq for BiomeKey<B> {}

impl<B: BiomeTag> Hash for BiomeKey<B> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        B::ID.hash(state);
    }
}

impl<B: BiomeTag> fmt::Debug for BiomeKey<B> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "BiomeKey({:?}, {})", B::CANONICAL_NAME, B::ID)
    }
}

/// Declares a zero-sized [`BiomeTag`] type bound to a compile-time canonical `namespace:name`.
#[macro_export]
macro_rules! define_biome_tag {
    ($(#[$meta:meta])* $vis:vis struct $name:ident = $canonical:literal $(;)?) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
        $vis struct $name;

        impl $crate::BiomeTag for $name {
            const CANONICAL_NAME: &'static str = $canonical;
        }
    };
    ($(#[$meta:meta])* $vis:vis struct $name:ident = $canonical:literal, const $key_const:ident $(;)?) => {
        $crate::define_biome_tag!($(#[$meta])* $vis struct $name = $canonical);
        $vis const $key_const: $crate::BiomeKey<$name> = $crate::BiomeKey::new();
    };
}

/// Weighted reference to a registered modular [`crate::RoomPrefabDesc`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PrefabWeight {
    pub prefab_id: PrefabId,
    pub weight: u16,
}

/// Pure data specification of a vertical + horizontal biome registered with `slice-worldgen`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BiomeSpec {
    pub biome_id: BiomeId,
    pub canonical_name: String,
    pub display_name: String,
    pub owner_slice: String,
    pub stratum: StratumLayer,
    /// Inclusive vertical world-Y range where this biome may generate.
    pub min_y: i32,
    pub max_y: i32,
    /// Inclusive horizontal district noise band in `0..=1000`.
    pub horizontal_band_min: u16,
    pub horizontal_band_max: u16,
    /// Primary structural wall/strata voxel material ID.
    pub primary_material: VoxelMaterialId,
    /// Secondary floor/catwalk/trim voxel material ID.
    pub secondary_material: VoxelMaterialId,
    /// Accent emissive neon/beacon voxel material ID.
    pub accent_material: VoxelMaterialId,
    /// Tunnel/cavern carving openness in `0..=1000` (higher = more open chambers/tunnels).
    pub cavern_density_permille: u16,
    /// Weighted modular room prefabs eligible to stamp in this biome.
    pub prefab_weights: Vec<PrefabWeight>,
    /// Ambient environmental hazard hint for downstream gameplay/weather slices.
    pub hazard: AmbientHazardKind,
    /// Ambient lighting RGB tint hint (`0..=255`).
    pub ambient_light_rgb: [u8; 3],
}

impl BiomeSpec {
    // allow-reason: builder constructor takes all declarative BiomeSpec fields explicitly
    #[allow(clippy::too_many_arguments)]
    pub fn for_key<B: BiomeTag>(
        key: BiomeKey<B>,
        display_name: impl Into<String>,
        owner_slice: impl Into<String>,
        stratum: StratumLayer,
        min_y: i32,
        max_y: i32,
        horizontal_band_min: u16,
        horizontal_band_max: u16,
        primary_material: VoxelMaterialId,
        secondary_material: VoxelMaterialId,
        accent_material: VoxelMaterialId,
    ) -> Self {
        Self {
            biome_id: key.id(),
            canonical_name: key.canonical_name().to_string(),
            display_name: display_name.into(),
            owner_slice: owner_slice.into(),
            stratum,
            min_y,
            max_y,
            horizontal_band_min,
            horizontal_band_max,
            primary_material,
            secondary_material,
            accent_material,
            cavern_density_permille: 450,
            prefab_weights: Vec::new(),
            hazard: AmbientHazardKind::None,
            ambient_light_rgb: [40, 120, 180],
        }
    }

    pub const fn with_cavern_density(mut self, permille: u16) -> Self {
        self.cavern_density_permille = permille;
        self
    }

    pub fn with_prefab_weights(mut self, weights: Vec<PrefabWeight>) -> Self {
        self.prefab_weights = weights;
        self
    }

    pub const fn with_hazard(mut self, hazard: AmbientHazardKind) -> Self {
        self.hazard = hazard;
        self
    }

    pub const fn with_ambient_light(mut self, rgb: [u8; 3]) -> Self {
        self.ambient_light_rgb = rgb;
        self
    }

    pub fn validate(&self) -> Result<(), CodecError> {
        if self.biome_id.as_u64() == 0 {
            return Err(CodecError::InvalidValue(
                "BiomeSpec biome_id must be non-zero",
            ));
        }
        if self.canonical_name.is_empty() || self.canonical_name.len() > MAX_IDENTIFIER_LEN {
            return Err(CodecError::InvalidValue(
                "BiomeSpec canonical_name out of bounds",
            ));
        }
        if self.display_name.len() > MAX_IDENTIFIER_LEN {
            return Err(CodecError::InvalidValue("BiomeSpec display_name too long"));
        }
        if self.owner_slice.is_empty() || self.owner_slice.len() > MAX_IDENTIFIER_LEN {
            return Err(CodecError::InvalidValue(
                "BiomeSpec owner_slice out of bounds",
            ));
        }
        if self.min_y > self.max_y {
            return Err(CodecError::InvalidValue("BiomeSpec min_y must be <= max_y"));
        }
        if self.horizontal_band_min > self.horizontal_band_max || self.horizontal_band_max > 1000 {
            return Err(CodecError::InvalidValue(
                "BiomeSpec horizontal band must be within 0..=1000",
            ));
        }
        if self.cavern_density_permille > 1000 {
            return Err(CodecError::InvalidValue(
                "BiomeSpec cavern_density_permille must be <= 1000",
            ));
        }
        if self.prefab_weights.len() > MAX_BIOME_PREFAB_WEIGHTS {
            return Err(CodecError::InvalidValue(
                "BiomeSpec prefab_weights exceeds maximum",
            ));
        }
        if self
            .prefab_weights
            .iter()
            .any(|pw| pw.prefab_id.as_u64() == 0 || pw.weight == 0)
        {
            return Err(CodecError::InvalidValue(
                "BiomeSpec prefab_weights entries must have non-zero prefab_id and weight",
            ));
        }
        Ok(())
    }

    pub fn encode_bytes(&self, out: &mut Vec<u8>) {
        write_u64(out, self.biome_id.as_u64());
        write_str(out, &self.canonical_name);
        write_str(out, &self.display_name);
        write_str(out, &self.owner_slice);
        out.push(self.stratum.as_u8());
        write_i32(out, self.min_y);
        write_i32(out, self.max_y);
        write_u16(out, self.horizontal_band_min);
        write_u16(out, self.horizontal_band_max);
        write_u16(out, self.primary_material);
        write_u16(out, self.secondary_material);
        write_u16(out, self.accent_material);
        write_u16(out, self.cavern_density_permille);
        let count = u32::try_from(self.prefab_weights.len()).unwrap_or(u32::MAX);
        write_u32(out, count);
        for pw in &self.prefab_weights {
            write_u64(out, pw.prefab_id.as_u64());
            write_u16(out, pw.weight);
        }
        out.push(self.hazard.as_u8());
        out.extend_from_slice(&self.ambient_light_rgb);
    }

    pub fn decode_from(reader: &mut ByteReader<'_>) -> Result<Self, CodecError> {
        let biome_id = reader.read_biome_id()?;
        let canonical_name = reader.read_non_empty_str()?;
        let display_name = reader.read_str()?;
        let owner_slice = reader.read_non_empty_str()?;
        let stratum = StratumLayer::from_u8(reader.read_u8()?)?;
        let min_y = reader.read_i32()?;
        let max_y = reader.read_i32()?;
        let horizontal_band_min = reader.read_u16()?;
        let horizontal_band_max = reader.read_u16()?;
        let primary_material = reader.read_u16()?;
        let secondary_material = reader.read_u16()?;
        let accent_material = reader.read_u16()?;
        let cavern_density_permille = reader.read_u16()?;
        let pw_count = reader.read_u32()? as usize;
        if pw_count > MAX_BIOME_PREFAB_WEIGHTS {
            return Err(CodecError::InvalidValue(
                "BiomeSpec prefab_weights exceeds maximum",
            ));
        }
        let mut prefab_weights = Vec::with_capacity(pw_count);
        for _ in 0..pw_count {
            let prefab_id = reader.read_prefab_id()?;
            let weight = reader.read_u16()?;
            prefab_weights.push(PrefabWeight { prefab_id, weight });
        }
        let hazard = AmbientHazardKind::from_u8(reader.read_u8()?)?;
        let rgb_slice = reader.read_slice(3)?;
        let ambient_light_rgb = [rgb_slice[0], rgb_slice[1], rgb_slice[2]];
        let spec = Self {
            biome_id,
            canonical_name,
            display_name,
            owner_slice,
            stratum,
            min_y,
            max_y,
            horizontal_band_min,
            horizontal_band_max,
            primary_material,
            secondary_material,
            accent_material,
            cavern_density_permille,
            prefab_weights,
            hazard,
            ambient_light_rgb,
        };
        spec.validate()?;
        Ok(spec)
    }
}
