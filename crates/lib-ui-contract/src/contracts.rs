//! Tier 3 `SchemaTyped` snapshots & Tier 4 contract commands/events for `lib-ui-contract`.

use std::collections::BTreeSet;

use chromaturm_slice_sdk::{
    CodecError, EntityId, SchemaTyped, SliceContractCommand, SliceContractEvent, fnv1a_64_str,
};

use crate::codec::{UiByteReader, write_opt_entity, write_str, write_u32_len};
use crate::{MAX_EXPANDED_IDS, MAX_PANELS, UiPanel};

/// Composed HUD snapshot published by `slice-ui-base` and rendered by `core-shell`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct UiTree {
    pub top_bar_title: String,
    pub focus_label: String,
    pub selected_pawn: Option<EntityId>,
    pub panels: Vec<UiPanel>,
    /// Accordion item IDs currently unfolded in-place.
    pub expanded_ids: BTreeSet<String>,
}

impl SchemaTyped for UiTree {
    const SCHEMA_NAME: &'static str = "chromaturm:lib_ui_contract/ui_tree:v3";

    fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(256);
        write_str(&mut out, &self.top_bar_title);
        write_str(&mut out, &self.focus_label);
        write_opt_entity(&mut out, self.selected_pawn);
        write_u32_len(&mut out, self.panels.len());
        for panel in &self.panels {
            panel.encode_bytes(&mut out);
        }
        write_u32_len(&mut out, self.expanded_ids.len());
        for id in &self.expanded_ids {
            write_str(&mut out, id);
        }
        out
    }

    fn decode(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut reader = UiByteReader::new(bytes);
        let top_bar_title = reader.read_text()?;
        let focus_label = reader.read_text()?;
        let selected_pawn = reader.read_opt_entity()?;
        let panel_count = reader.read_u32()? as usize;
        if panel_count > MAX_PANELS {
            return Err(CodecError::InvalidValue(
                "UiTree panel count exceeds maximum",
            ));
        }
        let mut panels = Vec::with_capacity(panel_count);
        for _ in 0..panel_count {
            panels.push(UiPanel::decode_from(&mut reader)?);
        }
        let expanded_count = reader.read_u32()? as usize;
        if expanded_count > MAX_EXPANDED_IDS {
            return Err(CodecError::InvalidValue(
                "UiTree expanded_ids count exceeds maximum",
            ));
        }
        let mut expanded_ids = BTreeSet::new();
        for _ in 0..expanded_count {
            expanded_ids.insert(reader.read_non_empty_id()?);
        }
        reader.finish()?;
        Ok(Self {
            top_bar_title,
            focus_label,
            selected_pawn,
            panels,
            expanded_ids,
        })
    }
}

/// Lightweight focus & expanded-accordion state published at [`crate::UI_FOCUS_KEY`] for slices.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UiFocusState {
    pub selected_pawn: Option<EntityId>,
    pub expanded_ids: BTreeSet<String>,
}

impl SchemaTyped for UiFocusState {
    const SCHEMA_NAME: &'static str = "chromaturm:lib_ui_contract/ui_focus_state:v2";

    fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(32);
        write_opt_entity(&mut out, self.selected_pawn);
        write_u32_len(&mut out, self.expanded_ids.len());
        for id in &self.expanded_ids {
            write_str(&mut out, id);
        }
        out
    }

    fn decode(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut reader = UiByteReader::new(bytes);
        let selected_pawn = reader.read_opt_entity()?;
        let expanded_count = reader.read_u32()? as usize;
        if expanded_count > MAX_EXPANDED_IDS {
            return Err(CodecError::InvalidValue(
                "UiFocusState expanded_ids count exceeds maximum",
            ));
        }
        let mut expanded_ids = BTreeSet::new();
        for _ in 0..expanded_count {
            expanded_ids.insert(reader.read_non_empty_id()?);
        }
        reader.finish()?;
        Ok(Self {
            selected_pawn,
            expanded_ids,
        })
    }
}

/// Registers or replaces a vertical feature slice's UI panel (including inline accordion details).
#[derive(Debug, Clone, PartialEq)]
pub struct RegisterUiPanelCmd {
    pub panel: UiPanel,
}

impl RegisterUiPanelCmd {
    pub fn new(panel: UiPanel) -> Self {
        Self { panel }
    }
}

impl SliceContractCommand for RegisterUiPanelCmd {
    const INTERFACE_ID: &'static str = "chromaturm:ui-base/register-panel@0.2.0";
    const SCHEMA_HASH: u64 =
        fnv1a_64_str("chromaturm:ui-base/register-panel@0.2.0|RegisterUiPanelCmd(panel:UiPanel)");

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(256);
        self.panel.encode_bytes(&mut out);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut reader = UiByteReader::new(bytes);
        let panel = UiPanel::decode_from(&mut reader)?;
        reader.finish()?;
        Ok(Self { panel })
    }
}

/// Removes a previously registered UI panel owned by `owner_slice`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoveUiPanelCmd {
    pub panel_id: String,
    pub owner_slice: String,
}

impl RemoveUiPanelCmd {
    pub fn new(panel_id: impl Into<String>, owner_slice: impl Into<String>) -> Self {
        Self {
            panel_id: panel_id.into(),
            owner_slice: owner_slice.into(),
        }
    }
}

impl SliceContractCommand for RemoveUiPanelCmd {
    const INTERFACE_ID: &'static str = "chromaturm:ui-base/remove-panel@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:ui-base/remove-panel@0.1.0|RemoveUiPanelCmd(panel_id:str,owner_slice:str)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(16 + self.panel_id.len() + self.owner_slice.len());
        write_str(&mut out, &self.panel_id);
        write_str(&mut out, &self.owner_slice);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut reader = UiByteReader::new(bytes);
        let panel_id = reader.read_non_empty_id()?;
        let owner_slice = reader.read_non_empty_id()?;
        reader.finish()?;
        Ok(Self {
            panel_id,
            owner_slice,
        })
    }
}

/// Focuses (or clears focus on) a pawn in `slice-ui-base`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SelectPawnCmd {
    pub pawn: Option<EntityId>,
}

impl SliceContractCommand for SelectPawnCmd {
    const INTERFACE_ID: &'static str = "chromaturm:ui-base/select-pawn@0.1.0";
    const SCHEMA_HASH: u64 =
        fnv1a_64_str("chromaturm:ui-base/select-pawn@0.1.0|SelectPawnCmd(pawn:opt_u64)");

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(9);
        write_opt_entity(&mut out, self.pawn);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut reader = UiByteReader::new(bytes);
        let pawn = reader.read_opt_entity()?;
        reader.finish()?;
        Ok(Self { pawn })
    }
}

/// Toggles an inline click-to-unfold accordion item (`StatRow` or `SourceCard`) in `slice-ui-base`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToggleExpandCmd {
    pub item_id: String,
}

impl ToggleExpandCmd {
    pub fn new(item_id: impl Into<String>) -> Self {
        Self {
            item_id: item_id.into(),
        }
    }
}

impl SliceContractCommand for ToggleExpandCmd {
    const INTERFACE_ID: &'static str = "chromaturm:ui-base/toggle-expand@0.1.0";
    const SCHEMA_HASH: u64 =
        fnv1a_64_str("chromaturm:ui-base/toggle-expand@0.1.0|ToggleExpandCmd(item_id:str)");

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(4 + self.item_id.len());
        write_str(&mut out, &self.item_id);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut reader = UiByteReader::new(bytes);
        let item_id = reader.read_non_empty_id()?;
        reader.finish()?;
        Ok(Self { item_id })
    }
}

/// Published on the Central Event Bus whenever `slice-ui-base` updates [`crate::UI_TREE_KEY`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UiTreeUpdatedEvent {
    pub tick: u64,
    pub panel_count: u32,
    pub selected_pawn: Option<EntityId>,
    pub expanded_count: u32,
}

impl SliceContractEvent for UiTreeUpdatedEvent {
    const INTERFACE_ID: &'static str = "chromaturm:ui-base/ui-tree-updated@0.2.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:ui-base/ui-tree-updated@0.2.0|UiTreeUpdatedEvent(tick:u64,panel_count:u32,selected_pawn:opt_u64,expanded_count:u32)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(28);
        out.extend_from_slice(&self.tick.to_le_bytes());
        out.extend_from_slice(&self.panel_count.to_le_bytes());
        write_opt_entity(&mut out, self.selected_pawn);
        out.extend_from_slice(&self.expanded_count.to_le_bytes());
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut reader = UiByteReader::new(bytes);
        let tick = reader.read_u64()?;
        let panel_count = reader.read_u32()?;
        let selected_pawn = reader.read_opt_entity()?;
        let expanded_count = reader.read_u32()?;
        reader.finish()?;
        Ok(Self {
            tick,
            panel_count,
            selected_pawn,
            expanded_count,
        })
    }
}
