//! Tier 3 snapshot types, open metadata tags, and open role-pip definitions for `slice-pawn-identity`.

use std::collections::BTreeSet;

use chromaturm_slice_sdk::{
    CodecError, EntityId, SchemaTyped, TypedKey, fnv1a_64_pair, fnv1a_64_str,
};
use lib_render_desc::{
    ConsumerChassisStyle, FaceplateLineage, OledGlyph, PawnPalette, SilhouetteProfile,
};
use serde::{Deserialize, Serialize};

/// Canonical Tier 3 `TypedStore` namespace owned by `slice-pawn-identity`.
pub const PAWN_IDENTITY_NAMESPACE: &str = "slice_pawn_identity";

/// Deterministic key salt combined with `EntityId` for per-pawn identity snapshots.
const PAWN_IDENTITY_KEY_SALT: u64 = 0x4944_454E_5449_5459;

/// Open metadata tags for faceplate lineage & security integration (`#66`/`#67`).
pub const TAG_FACEPLATE_MEGACORP_VAT: &str = "faceplate:megacorp_vat";
pub const TAG_FACEPLATE_CONSUMER_STREET: &str = "faceplate:consumer_street";
pub const TAG_FACEPLATE_WORKSHOP_DIY: &str = "faceplate:diy_workshop";
pub const TAG_FACEPLATE_BACKDOOR_FREE: &str = "faceplate:backdoor_free";
pub const TAG_FACEPLATE_FACTORY_BACKDOOR: &str = "faceplate:factory_backdoor";

pub const MAX_CALLSIGN_LEN: usize = 64;
pub const MAX_TAG_LEN: usize = 64;
pub const MAX_METADATA_TAGS: usize = 16;

/// Global summary snapshot key published by `slice-pawn-identity`.
pub const PAWN_IDENTITY_SUMMARY_KEY: TypedKey<PawnIdentitySummarySnapshot> =
    TypedKey::new(PAWN_IDENTITY_NAMESPACE, 1);

/// Per-pawn Tier 3 identity snapshot key (`TypedStore` namespace `slice_pawn_identity`).
pub const fn entity_pawn_identity_key(entity: EntityId) -> TypedKey<PawnIdentitySnapshot> {
    TypedKey::new(
        PAWN_IDENTITY_NAMESPACE,
        fnv1a_64_pair(PAWN_IDENTITY_KEY_SALT, entity.to_u64()),
    )
}

/// Display mode for the subtle world-space callsign + role pip helper.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize,
)]
#[repr(u8)]
pub enum CalloutDisplayMode {
    /// Show on hover, selection, or zoomed-out combat / tower zoom.
    #[default]
    Auto = 0,
    /// Always show callsign + role pip for all visible pawns.
    Always = 1,
    /// Hide callsign + role pip overlays.
    Off = 2,
}

impl CalloutDisplayMode {
    pub const fn next(self) -> Self {
        match self {
            Self::Auto => Self::Always,
            Self::Always => Self::Off,
            Self::Off => Self::Auto,
        }
    }
}

/// Open, data-driven role pip definition resolved from manifest `tags` (zero closed enums).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RolePipDef {
    /// Manifest tag that activates this role pip (e.g. `"ranged"`, `"cyberdeck"`, `"melee"`).
    pub tag: String,
    /// Open role identifier (e.g. `"ranged"`, `"netrunner"`, `"melee"`).
    pub role_id: String,
    /// Localization key for the role label (e.g. `"identity.role.ranged"`).
    pub label_key: String,
    /// Short crisp glyph rendered inside the role pip badge (e.g. `"+"`, `"#"`, `"/"`).
    pub glyph: String,
    /// Accent sRGB color for the role pip badge.
    pub rgb: [u8; 3],
}

/// Authoritative per-pawn visual identity & faceplate metadata snapshot published to `TypedStore`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PawnIdentitySnapshot {
    pub entity: EntityId,
    pub callsign: String,
    pub palette: PawnPalette,
    pub lineage: FaceplateLineage,
    pub consumer_chassis: ConsumerChassisStyle,
    pub glyph: OledGlyph,
    pub mod_flags: u8,
    pub silhouette: SilhouetteProfile,
    pub role_pip: Option<RolePipDef>,
    /// `#31` Provenance attribution for player-crafted faceplates (e.g. `"Crafted by Kestrel"`).
    pub crafted_by: Option<String>,
    /// Open metadata tags (e.g. `"faceplate:backdoor_free"`, `"faceplate:diy_workshop"`).
    pub metadata_tags: BTreeSet<String>,
    pub is_player_controlled: bool,
    pub faction_livery_tag: Option<String>,
}

impl PawnIdentitySnapshot {
    /// Returns `true` when this pawn's faceplate carries the open backdoor-free metadata tag.
    pub fn is_backdoor_free(&self) -> bool {
        self.metadata_tags.contains(TAG_FACEPLATE_BACKDOOR_FREE)
    }
}

impl SchemaTyped for PawnIdentitySnapshot {
    const SCHEMA_NAME: &'static str = "slice_pawn_identity:PawnIdentitySnapshot:v1";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "pawn_identity_snapshot:v1:entity,callsign,palette,lineage,chassis,glyph,mods,silhouette,role,crafted_by,tags,player,livery",
    );

    fn encode(&self) -> Vec<u8> {
        postcard::to_allocvec(self).expect("serializable PawnIdentitySnapshot")
    }

    fn decode(bytes: &[u8]) -> Result<Self, CodecError> {
        let (snap, tail) = postcard::take_from_bytes::<Self>(bytes)
            .map_err(|_| CodecError::InvalidValue("PawnIdentitySnapshot"))?;
        if !tail.is_empty()
            || !snap.silhouette.height_scale.is_finite()
            || !snap.silhouette.shoulder_scale.is_finite()
        {
            return Err(CodecError::InvalidValue("PawnIdentitySnapshot"));
        }
        Ok(snap)
    }
}

/// Global summary published by `slice-pawn-identity` for HUD & telemetry consumers.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PawnIdentitySummarySnapshot {
    pub tracked_pawns: u32,
    pub megacorp_vat_faceplates: u32,
    pub consumer_street_faceplates: u32,
    pub workshop_faceplates: u32,
    pub callout_mode: CalloutDisplayMode,
}

impl SchemaTyped for PawnIdentitySummarySnapshot {
    const SCHEMA_NAME: &'static str = "slice_pawn_identity:PawnIdentitySummarySnapshot:v1";
    const SCHEMA_HASH: u64 =
        fnv1a_64_str("pawn_identity_summary:v1:tracked,megacorp,consumer,workshop,callout_mode");

    fn encode(&self) -> Vec<u8> {
        postcard::to_allocvec(self).expect("serializable PawnIdentitySummarySnapshot")
    }

    fn decode(bytes: &[u8]) -> Result<Self, CodecError> {
        let (snap, tail) = postcard::take_from_bytes::<Self>(bytes)
            .map_err(|_| CodecError::InvalidValue("PawnIdentitySummarySnapshot"))?;
        if !tail.is_empty() {
            return Err(CodecError::InvalidValue("PawnIdentitySummarySnapshot"));
        }
        Ok(snap)
    }
}
