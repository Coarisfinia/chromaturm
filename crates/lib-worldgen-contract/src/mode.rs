//! Multi-world generation modes (`#67` Ascension / Exodus continuation) for `slice-worldgen`.

use chromaturm_slice_sdk::{
    CodecError, SliceContractCommand, SliceContractEvent, VoxelMaterialId, VoxelPos, fnv1a_64_str,
};

use crate::WorldSeed;
use crate::codec::{ByteReader, write_i32, write_u16, write_u64, write_voxel_pos};

/// Default surface elevation (`y = 0`) for [`WorldGenMode::PlanetarySuperflat`].
pub const DEFAULT_SUPERFLAT_SURFACE_Y: i32 = 0;

/// Default flat plains top-layer voxel material ID for [`WorldGenMode::PlanetarySuperflat`].
pub const DEFAULT_SUPERFLAT_SURFACE_MATERIAL: VoxelMaterialId = 2;

/// Default infinite subsurface stone voxel material ID (`y < surface_y`) for
/// [`WorldGenMode::PlanetarySuperflat`].
pub const DEFAULT_SUPERFLAT_STONE_MATERIAL: VoxelMaterialId = 1;

/// Default neutral Megacorp tower rooftop elevation for [`WorldGenMode::CityTransferLanding`].
pub const DEFAULT_ROOFTOP_LANDING_Y: i32 = 20;

/// Default rooftop landing pad voxel material ID for [`WorldGenMode::CityTransferLanding`].
pub const DEFAULT_ROOFTOP_PAD_MATERIAL: VoxelMaterialId = 2;

/// World generation mode controlling procedural terrain and multi-world Exodus destinations (`#67`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
#[repr(u8)]
pub enum WorldGenMode {
    /// Standard vertical cyberpunk megastructure city (5 strata + modular room prefabs).
    #[default]
    CyberpunkCity = 0,
    /// Different City (100 km away): fresh city seed with a neutral Megacorp tower rooftop
    /// landing pad stamped directly under the arriving shuttle.
    CityTransferLanding = 1,
    /// Different Planet (Simple v1 Worldgen): flat plains surface at `surface_y` with open sky
    /// above and infinite solid stone downwards (`y < surface_y`).
    PlanetarySuperflat = 2,
}

impl WorldGenMode {
    pub const fn as_u8(self) -> u8 {
        self as u8
    }

    pub const fn from_u8(raw: u8) -> Result<Self, CodecError> {
        match raw {
            0 => Ok(Self::CyberpunkCity),
            1 => Ok(Self::CityTransferLanding),
            2 => Ok(Self::PlanetarySuperflat),
            _ => Err(CodecError::InvalidValue(
                "unknown WorldGenMode discriminant",
            )),
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::CyberpunkCity => "Cyberpunk City",
            Self::CityTransferLanding => "City Transfer (Neutral Rooftop)",
            Self::PlanetarySuperflat => "Planetary Superflat",
        }
    }
}

/// Switches `slice-worldgen`'s active [`WorldGenMode`] (used by `#67` Exodus multi-world continuation).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SetWorldGenModeCmd {
    pub mode: WorldGenMode,
    pub surface_y: i32,
    pub surface_material: VoxelMaterialId,
    pub subsurface_material: VoxelMaterialId,
    pub reset_generated_chunks: bool,
}

impl SetWorldGenModeCmd {
    pub const fn cyberpunk_city() -> Self {
        Self {
            mode: WorldGenMode::CyberpunkCity,
            surface_y: 0,
            surface_material: DEFAULT_ROOFTOP_PAD_MATERIAL,
            subsurface_material: DEFAULT_SUPERFLAT_STONE_MATERIAL,
            reset_generated_chunks: false,
        }
    }

    pub const fn city_transfer_landing(rooftop_y: i32) -> Self {
        Self {
            mode: WorldGenMode::CityTransferLanding,
            surface_y: rooftop_y,
            surface_material: DEFAULT_ROOFTOP_PAD_MATERIAL,
            subsurface_material: DEFAULT_SUPERFLAT_STONE_MATERIAL,
            reset_generated_chunks: true,
        }
    }

    pub const fn planetary_superflat(surface_y: i32) -> Self {
        Self {
            mode: WorldGenMode::PlanetarySuperflat,
            surface_y,
            surface_material: DEFAULT_SUPERFLAT_SURFACE_MATERIAL,
            subsurface_material: DEFAULT_SUPERFLAT_STONE_MATERIAL,
            reset_generated_chunks: true,
        }
    }
}

impl SliceContractCommand for SetWorldGenModeCmd {
    const INTERFACE_ID: &'static str = "chromaturm:worldgen/set-mode@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:worldgen/set-mode@0.1.0|SetWorldGenModeCmd(mode:u8,surface_y:i32,surf:u16,sub:u16,reset:u8)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(10);
        out.push(self.mode.as_u8());
        write_i32(&mut out, self.surface_y);
        write_u16(&mut out, self.surface_material);
        write_u16(&mut out, self.subsurface_material);
        out.push(u8::from(self.reset_generated_chunks));
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let mode = WorldGenMode::from_u8(r.read_u8()?)?;
        let surface_y = r.read_i32()?;
        let surface_material = r.read_u16()?;
        let subsurface_material = r.read_u16()?;
        let reset_generated_chunks = r.read_bool()?;
        r.finish()?;
        Ok(Self {
            mode,
            surface_y,
            surface_material,
            subsurface_material,
            reset_generated_chunks,
        })
    }
}

/// Published when `slice-worldgen` switches active world generation mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WorldGenModeChangedEvent {
    pub mode: WorldGenMode,
    pub seed: WorldSeed,
    pub surface_y: i32,
    pub landing_pos: VoxelPos,
}

impl SliceContractEvent for WorldGenModeChangedEvent {
    const INTERFACE_ID: &'static str = "chromaturm:worldgen/mode-changed@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:worldgen/mode-changed@0.1.0|WorldGenModeChangedEvent(mode:u8,seed:u64,surface_y:i32,landing:i32x3)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(25);
        out.push(self.mode.as_u8());
        write_u64(&mut out, self.seed.as_u64());
        write_i32(&mut out, self.surface_y);
        write_voxel_pos(&mut out, self.landing_pos);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let mode = WorldGenMode::from_u8(r.read_u8()?)?;
        let seed = r.read_world_seed()?;
        let surface_y = r.read_i32()?;
        let landing_pos = r.read_voxel_pos()?;
        r.finish()?;
        Ok(Self {
            mode,
            seed,
            surface_y,
            landing_pos,
        })
    }
}
