//! Pure, zero-dependency visual & rendering descriptors for Chromaturm.
//!
//! Shared across both `core-*` (engine/shell) and `slice-*` (gameplay slices)
//! so the Thin Wrapper renderer stays 100% data-driven with zero compile-time
//! imports of any concrete `slice-*` crate.
//!
//! Strictly adheres to Chromaturm's simple-voxel-shapes rule: prefabs describe
//! assemblies of axis-aligned blocky voxel boxes only.

pub mod material;
pub mod prefab;
pub mod rig;
pub mod weather;

pub use material::{
    DEFAULT_MAT_BOULEVARD_ASPHALT, DEFAULT_MAT_BOULEVARD_CROSSWALK, DEFAULT_MAT_BOULEVARD_CURB,
    DEFAULT_MAT_BOULEVARD_LANE_GLOW, DEFAULT_MAT_FOG_SHROUD, DEFAULT_MAT_SELECTION_RING,
    DEFAULT_MAT_TRANSIT_DELIVERY, DEFAULT_MAT_TRANSIT_GHOST, DEFAULT_MAT_TRANSIT_HEADLIGHT,
    DEFAULT_MAT_TRANSIT_MEGACORP, DEFAULT_MAT_TRANSIT_RAIDER, DEFAULT_MAT_TRANSIT_SHUTTLE,
    DEFAULT_MAT_TRANSIT_SPINNER, DEFAULT_MAT_TRANSIT_TAILLIGHT, EffectMaterials, MaterialDef,
    MaterialId, MaterialPalette, SurfacePattern,
};
pub use prefab::{
    BoxMaterial, ExpressionVisorTable, ExpressionVisual, LightColorSource, PrefabLightSpec,
    VisorStyle, VoxelBoxSpec, VoxelPrefab, VoxelPrefabRegistry,
};
pub use rig::{
    ATTACHMENT_ELBOW_BLADE, AttachmentDesc, ConsumerChassisStyle, FACEPLATE_MOD_ANTENNA_STUB,
    FACEPLATE_MOD_BANDANA_TRIM, FACEPLATE_MOD_FARADAY_MESH, FACEPLATE_MOD_SCRATCHED_LOGO,
    FACEPLATE_MOD_STATUS_LED_STRIP, FACEPLATE_MOD_TAPE_GRAFFITI, FaceplateLineage, FaceplateMood,
    HeadgearStyle, HoloFaceplateState, OledGlyph, OuterwearStyle, PAWN_RIG_KEY_SALT,
    PAWN_RIG_NAMESPACE, PartCoverage, PawnPalette, PawnRigSnapshot, PostureStyle, PrimitiveDesc,
    PrimitiveShape, SILHOUETTE_GEAR_BACKPACK_POUCHES, SILHOUETTE_GEAR_JURY_RIG_PROSTHETIC,
    SILHOUETTE_GEAR_NETRUNNER_DECK, SILHOUETTE_GEAR_SLUNG_RIFLE, SILHOUETTE_GEAR_TEAM_LEAD_CREST,
    SilhouetteProfile, SocketAnchorTier, SocketAnchors, SocketId, SocketZone,
    default_socket_layout, elbow_blade_attachment,
};
pub use weather::{
    WEATHER_VISUAL_KEY_ID, WEATHER_VISUAL_KEY_NAMESPACE, WeatherVisualPhase, WeatherVisualState,
};

pub mod slots;
/// Optional descriptors contributed at the WASI Describe handshake.
#[derive(Debug, Default, Clone, serde::Serialize, serde::Deserialize)]
pub struct Visuals {
    pub materials: Vec<(MaterialId, MaterialDef)>,
    pub prefabs: VoxelPrefabRegistry,
}

impl Visuals {
    pub fn encode(&self) -> Result<Vec<u8>, serde_json::Error> {
        serde_json::to_vec(self)
    }
    pub fn decode(bytes: &[u8]) -> Result<Self, serde_json::Error> {
        serde_json::from_slice(bytes)
    }
}

/// Screen-space accents attached to projected world anchors.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum Accent {
    TwoFingersToEar { raised: f32 },
    Burst,
    Cone { length: f32 },
    Label,
}
