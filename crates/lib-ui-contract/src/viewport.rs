//! World-space input and transient visual feedback supplied by feature projections.
use chromaturm_slice_sdk::{CodecError, EntityId, SliceContractCommand, Vec3, fnv1a_64_str};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PickPoint {
    pub id: EntityId,
    pub position: Vec3,
    pub selectable: bool,
    pub selected: bool,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SignalArc {
    pub from: Vec3,
    pub to: Vec3,
    pub rgb: [u8; 3],
}

/// Toggleable visibility mode for world-space callsign + role pip overlays.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ViewportCalloutMode {
    /// Show on hover, selection, or zoomed-out combat / tower zoom.
    #[default]
    Auto,
    /// Show for all visible pawns.
    Always,
    /// Hide all callsign + role pip overlays.
    Off,
}

/// Subtle world-space callsign + open role pip pill projected above a pawn.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PawnCallout {
    pub id: EntityId,
    pub position: Vec3,
    pub callsign: String,
    pub role_glyph: String,
    pub role_label: String,
    pub role_rgb: [u8; 3],
    pub accent_rgb: [u8; 3],
    pub selected: bool,
    pub in_combat: bool,
}

#[derive(Default, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Viewport {
    pub accents: Vec<WorldAccent>,
    pub hints: Vec<String>,
    pub points: Vec<PickPoint>,
    pub signals: Vec<SignalArc>,
    pub context: Option<Vec3>,
    #[serde(default)]
    pub callouts: Vec<PawnCallout>,
    #[serde(default)]
    pub callout_mode: ViewportCalloutMode,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ViewportCmd {
    Select {
        ids: Vec<EntityId>,
        toggle: bool,
    },
    Context {
        entity: Option<EntityId>,
        position: Vec3,
    },
}
impl SliceContractCommand for ViewportCmd {
    const INTERFACE_ID: &'static str = "chromaturm:ui/viewport@0.1.0";
    const SCHEMA_HASH: u64 =
        fnv1a_64_str("viewport:v1:select(ids,toggle)|context(entity,position)");
    fn encode_contract(&self) -> Vec<u8> {
        postcard::to_allocvec(self).expect("serializable viewport command")
    }
    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let (cmd, tail) = postcard::take_from_bytes::<Self>(bytes)
            .map_err(|_| CodecError::InvalidValue("viewport command"))?;
        if !tail.is_empty()
            || matches!(cmd,Self::Context{position,..} if !position.distance(Vec3::ZERO).is_finite())
        {
            return Err(CodecError::InvalidValue("viewport position"));
        }
        Ok(cmd)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WorldAccent {
    pub anchor: Vec3,
    pub shape: lib_render_desc::Accent,
    pub rgb: [u8; 3],
    pub label: String,
}
