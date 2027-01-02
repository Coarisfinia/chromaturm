//! Tier 4 Central Event Bus commands & events for `slice-pawn-identity`.

use std::collections::BTreeSet;

use chromaturm_slice_sdk::{
    CodecError, EntityId, SliceContractCommand, SliceContractEvent, fnv1a_64_str,
};
use lib_render_desc::{
    ConsumerChassisStyle, FaceplateLineage, OledGlyph, PawnPalette, SilhouetteProfile,
};
use serde::{Deserialize, Serialize};

use crate::types::{
    CalloutDisplayMode, MAX_CALLSIGN_LEN, MAX_METADATA_TAGS, MAX_TAG_LEN, RolePipDef,
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SetPawnPaletteCmd {
    pub entity: EntityId,
    pub palette: PawnPalette,
}

impl SliceContractCommand for SetPawnPaletteCmd {
    const INTERFACE_ID: &'static str = "chromaturm:identity/set-palette@0.1.0";
    const SCHEMA_HASH: u64 =
        fnv1a_64_str("identity:v1:set_palette(entity,primary,secondary,accent)");

    fn encode_contract(&self) -> Vec<u8> {
        postcard::to_allocvec(self).expect("serializable SetPawnPaletteCmd")
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let (cmd, tail) = postcard::take_from_bytes::<Self>(bytes)
            .map_err(|_| CodecError::InvalidValue("SetPawnPaletteCmd"))?;
        if !tail.is_empty() {
            return Err(CodecError::InvalidValue("SetPawnPaletteCmd trailing bytes"));
        }
        Ok(cmd)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SetPawnFaceplateCmd {
    pub entity: EntityId,
    pub lineage: FaceplateLineage,
    pub consumer_chassis: ConsumerChassisStyle,
    pub glyph: OledGlyph,
    pub mod_flags: u8,
    pub crafted_by: Option<String>,
    pub metadata_tags: BTreeSet<String>,
}

impl SliceContractCommand for SetPawnFaceplateCmd {
    const INTERFACE_ID: &'static str = "chromaturm:identity/set-faceplate@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "identity:v1:set_faceplate(entity,lineage,chassis,glyph,mod_flags,crafted_by,tags)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        postcard::to_allocvec(self).expect("serializable SetPawnFaceplateCmd")
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let (cmd, tail) = postcard::take_from_bytes::<Self>(bytes)
            .map_err(|_| CodecError::InvalidValue("SetPawnFaceplateCmd"))?;
        if !tail.is_empty()
            || cmd.metadata_tags.len() > MAX_METADATA_TAGS
            || cmd.metadata_tags.iter().any(|t| t.len() > MAX_TAG_LEN)
            || cmd
                .crafted_by
                .as_ref()
                .is_some_and(|s| s.len() > MAX_CALLSIGN_LEN)
        {
            return Err(CodecError::InvalidValue("SetPawnFaceplateCmd"));
        }
        Ok(cmd)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SetPawnSilhouetteCmd {
    pub entity: EntityId,
    pub silhouette: SilhouetteProfile,
}

impl SliceContractCommand for SetPawnSilhouetteCmd {
    const INTERFACE_ID: &'static str = "chromaturm:identity/set-silhouette@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str("identity:v1:set_silhouette(entity,silhouette)");

    fn encode_contract(&self) -> Vec<u8> {
        postcard::to_allocvec(self).expect("serializable SetPawnSilhouetteCmd")
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let (mut cmd, tail) = postcard::take_from_bytes::<Self>(bytes)
            .map_err(|_| CodecError::InvalidValue("SetPawnSilhouetteCmd"))?;
        if !tail.is_empty()
            || !cmd.silhouette.height_scale.is_finite()
            || !cmd.silhouette.shoulder_scale.is_finite()
        {
            return Err(CodecError::InvalidValue("SetPawnSilhouetteCmd"));
        }
        cmd.silhouette = cmd.silhouette.clamped();
        Ok(cmd)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SetPawnCallsignCmd {
    pub entity: EntityId,
    pub callsign: String,
}

impl SliceContractCommand for SetPawnCallsignCmd {
    const INTERFACE_ID: &'static str = "chromaturm:identity/set-callsign@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str("identity:v1:set_callsign(entity,callsign)");

    fn encode_contract(&self) -> Vec<u8> {
        postcard::to_allocvec(self).expect("serializable SetPawnCallsignCmd")
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let (cmd, tail) = postcard::take_from_bytes::<Self>(bytes)
            .map_err(|_| CodecError::InvalidValue("SetPawnCallsignCmd"))?;
        if !tail.is_empty()
            || cmd.callsign.trim().is_empty()
            || cmd.callsign.len() > MAX_CALLSIGN_LEN
        {
            return Err(CodecError::InvalidValue("SetPawnCallsignCmd"));
        }
        Ok(cmd)
    }
}

/// Crafts & installs a player-made DIY Colony Workshop faceplate (free of Megacorp backdoors,
/// carrying `#31` `"Crafted by [Pawn]"` provenance).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CraftWorkshopFaceplateCmd {
    pub crafter: EntityId,
    pub target: EntityId,
    pub glyph: OledGlyph,
    pub mod_flags: u8,
}

impl SliceContractCommand for CraftWorkshopFaceplateCmd {
    const INTERFACE_ID: &'static str = "chromaturm:identity/craft-workshop-faceplate@0.1.0";
    const SCHEMA_HASH: u64 =
        fnv1a_64_str("identity:v1:craft_workshop_faceplate(crafter,target,glyph,mod_flags)");

    fn encode_contract(&self) -> Vec<u8> {
        postcard::to_allocvec(self).expect("serializable CraftWorkshopFaceplateCmd")
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let (cmd, tail) = postcard::take_from_bytes::<Self>(bytes)
            .map_err(|_| CodecError::InvalidValue("CraftWorkshopFaceplateCmd"))?;
        if !tail.is_empty() {
            return Err(CodecError::InvalidValue("CraftWorkshopFaceplateCmd"));
        }
        Ok(cmd)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToggleCallsignOverlayCmd {
    pub mode: CalloutDisplayMode,
}

impl SliceContractCommand for ToggleCallsignOverlayCmd {
    const INTERFACE_ID: &'static str = "chromaturm:identity/toggle-callout-mode@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str("identity:v1:toggle_callout_mode(mode)");

    fn encode_contract(&self) -> Vec<u8> {
        postcard::to_allocvec(self).expect("serializable ToggleCallsignOverlayCmd")
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let (cmd, tail) = postcard::take_from_bytes::<Self>(bytes)
            .map_err(|_| CodecError::InvalidValue("ToggleCallsignOverlayCmd"))?;
        if !tail.is_empty() {
            return Err(CodecError::InvalidValue("ToggleCallsignOverlayCmd"));
        }
        Ok(cmd)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RegisterRolePipCmd {
    pub def: RolePipDef,
}

impl SliceContractCommand for RegisterRolePipCmd {
    const INTERFACE_ID: &'static str = "chromaturm:identity/register-role-pip@0.1.0";
    const SCHEMA_HASH: u64 =
        fnv1a_64_str("identity:v1:register_role_pip(tag,role_id,label_key,glyph,rgb)");

    fn encode_contract(&self) -> Vec<u8> {
        postcard::to_allocvec(self).expect("serializable RegisterRolePipCmd")
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let (cmd, tail) = postcard::take_from_bytes::<Self>(bytes)
            .map_err(|_| CodecError::InvalidValue("RegisterRolePipCmd"))?;
        if !tail.is_empty()
            || cmd.def.tag.trim().is_empty()
            || cmd.def.tag.len() > MAX_TAG_LEN
            || cmd.def.role_id.trim().is_empty()
            || cmd.def.label_key.trim().is_empty()
            || cmd.def.glyph.trim().is_empty()
        {
            return Err(CodecError::InvalidValue("RegisterRolePipCmd"));
        }
        Ok(cmd)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PawnIdentityChangedEvent {
    pub entity: EntityId,
    pub lineage: FaceplateLineage,
    pub backdoor_free: bool,
}

impl SliceContractEvent for PawnIdentityChangedEvent {
    const INTERFACE_ID: &'static str = "chromaturm:identity/pawn-identity-changed@0.1.0";
    const SCHEMA_HASH: u64 =
        fnv1a_64_str("identity:v1:pawn_identity_changed(entity,lineage,backdoor_free)");

    fn encode_contract(&self) -> Vec<u8> {
        postcard::to_allocvec(self).expect("serializable PawnIdentityChangedEvent")
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let (ev, tail) = postcard::take_from_bytes::<Self>(bytes)
            .map_err(|_| CodecError::InvalidValue("PawnIdentityChangedEvent"))?;
        if !tail.is_empty() {
            return Err(CodecError::InvalidValue("PawnIdentityChangedEvent"));
        }
        Ok(ev)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkshopFaceplateCraftedEvent {
    pub crafter: EntityId,
    pub target: EntityId,
    pub crafter_name: String,
    pub glyph: OledGlyph,
}

impl SliceContractEvent for WorkshopFaceplateCraftedEvent {
    const INTERFACE_ID: &'static str = "chromaturm:identity/workshop-faceplate-crafted@0.1.0";
    const SCHEMA_HASH: u64 =
        fnv1a_64_str("identity:v1:workshop_faceplate_crafted(crafter,target,crafter_name,glyph)");

    fn encode_contract(&self) -> Vec<u8> {
        postcard::to_allocvec(self).expect("serializable WorkshopFaceplateCraftedEvent")
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let (ev, tail) = postcard::take_from_bytes::<Self>(bytes)
            .map_err(|_| CodecError::InvalidValue("WorkshopFaceplateCraftedEvent"))?;
        if !tail.is_empty() {
            return Err(CodecError::InvalidValue("WorkshopFaceplateCraftedEvent"));
        }
        Ok(ev)
    }
}
