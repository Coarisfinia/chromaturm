//! Tier 3 `SchemaTyped` snapshots & Tier 4 contract commands/events for `lib-ui-contract`.

use chromaturm_slice_sdk::{
    CodecError, EntityId, SchemaTyped, SliceContractCommand, SliceContractEvent, fnv1a_64_str,
};

use crate::codec::{UiByteReader, write_opt_entity, write_opt_str, write_str, write_u32_len};
use crate::{MAX_PANELS, MAX_POPOVERS_PER_PANEL, UiPanel, UiPopover};

/// Composed HUD snapshot published by `slice-ui-base` and rendered by `core-shell`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct UiTree {
    pub top_bar_title: String,
    pub selected_pawn: Option<EntityId>,
    pub panels: Vec<UiPanel>,
    pub active_popover: Option<UiPopover>,
}

impl SchemaTyped for UiTree {
    const SCHEMA_NAME: &'static str = "chromaturm:lib_ui_contract/ui_tree:v1";

    fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(256);
        write_str(&mut out, &self.top_bar_title);
        write_opt_entity(&mut out, self.selected_pawn);
        write_u32_len(&mut out, self.panels.len());
        for panel in &self.panels {
            panel.encode_bytes(&mut out);
        }
        match &self.active_popover {
            Some(pop) => {
                out.push(1);
                pop.encode_bytes(&mut out);
            }
            None => out.push(0),
        }
        out
    }

    fn decode(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut reader = UiByteReader::new(bytes);
        let top_bar_title = reader.read_text()?;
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
        let active_popover = match reader.read_u8()? {
            0 => None,
            1 => Some(UiPopover::decode_from(&mut reader)?),
            _ => return Err(CodecError::InvalidValue("Option tag must be 0 or 1")),
        };
        reader.finish()?;
        Ok(Self {
            top_bar_title,
            selected_pawn,
            panels,
            active_popover,
        })
    }
}

/// Lightweight focus/popover state published at [`crate::UI_FOCUS_KEY`] for feature slices.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UiFocusState {
    pub selected_pawn: Option<EntityId>,
    pub open_popover_topic: Option<String>,
}

impl SchemaTyped for UiFocusState {
    const SCHEMA_NAME: &'static str = "chromaturm:lib_ui_contract/ui_focus_state:v1";

    fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(32);
        write_opt_entity(&mut out, self.selected_pawn);
        write_opt_str(&mut out, self.open_popover_topic.as_deref());
        out
    }

    fn decode(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut reader = UiByteReader::new(bytes);
        let selected_pawn = reader.read_opt_entity()?;
        let open_popover_topic = reader.read_opt_id()?;
        reader.finish()?;
        Ok(Self {
            selected_pawn,
            open_popover_topic,
        })
    }
}

/// Registers or replaces a vertical feature slice's UI panel (and any live `(?)` popovers it provides).
#[derive(Debug, Clone, PartialEq)]
pub struct RegisterUiPanelCmd {
    pub panel: UiPanel,
    pub popovers: Vec<UiPopover>,
}

impl RegisterUiPanelCmd {
    pub fn new(panel: UiPanel) -> Self {
        Self {
            panel,
            popovers: Vec::new(),
        }
    }

    pub fn with_popovers(mut self, popovers: Vec<UiPopover>) -> Self {
        self.popovers = popovers;
        self
    }
}

impl SliceContractCommand for RegisterUiPanelCmd {
    const INTERFACE_ID: &'static str = "chromaturm:ui-base/register-panel@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:ui-base/register-panel@0.1.0|RegisterUiPanelCmd(panel:UiPanel,popovers:Vec<UiPopover>)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(256);
        self.panel.encode_bytes(&mut out);
        write_u32_len(&mut out, self.popovers.len());
        for pop in &self.popovers {
            pop.encode_bytes(&mut out);
        }
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut reader = UiByteReader::new(bytes);
        let panel = UiPanel::decode_from(&mut reader)?;
        let pop_count = reader.read_u32()? as usize;
        if pop_count > MAX_POPOVERS_PER_PANEL {
            return Err(CodecError::InvalidValue(
                "RegisterUiPanelCmd popovers count exceeds maximum",
            ));
        }
        let mut popovers = Vec::with_capacity(pop_count);
        for _ in 0..pop_count {
            popovers.push(UiPopover::decode_from(&mut reader)?);
        }
        reader.finish()?;
        Ok(Self { panel, popovers })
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

/// Opens a `(?)` live docs popover by topic ID in `slice-ui-base`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenDocsPopoverCmd {
    pub topic_id: String,
}

impl OpenDocsPopoverCmd {
    pub fn new(topic_id: impl Into<String>) -> Self {
        Self {
            topic_id: topic_id.into(),
        }
    }
}

impl SliceContractCommand for OpenDocsPopoverCmd {
    const INTERFACE_ID: &'static str = "chromaturm:ui-base/open-docs-popover@0.1.0";
    const SCHEMA_HASH: u64 =
        fnv1a_64_str("chromaturm:ui-base/open-docs-popover@0.1.0|OpenDocsPopoverCmd(topic_id:str)");

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(4 + self.topic_id.len());
        write_str(&mut out, &self.topic_id);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut reader = UiByteReader::new(bytes);
        let topic_id = reader.read_non_empty_id()?;
        reader.finish()?;
        Ok(Self { topic_id })
    }
}

/// Closes any currently open `(?)` docs popover in `slice-ui-base`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CloseDocsPopoverCmd;

impl SliceContractCommand for CloseDocsPopoverCmd {
    const INTERFACE_ID: &'static str = "chromaturm:ui-base/close-docs-popover@0.1.0";
    const SCHEMA_HASH: u64 =
        fnv1a_64_str("chromaturm:ui-base/close-docs-popover@0.1.0|CloseDocsPopoverCmd()");

    fn encode_contract(&self) -> Vec<u8> {
        Vec::new()
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        if !bytes.is_empty() {
            return Err(CodecError::TrailingBytes);
        }
        Ok(Self)
    }
}

/// Published on the Central Event Bus whenever `slice-ui-base` updates [`crate::UI_TREE_KEY`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UiTreeUpdatedEvent {
    pub tick: u64,
    pub panel_count: u32,
    pub selected_pawn: Option<EntityId>,
    pub active_popover_topic: Option<String>,
}

impl SliceContractEvent for UiTreeUpdatedEvent {
    const INTERFACE_ID: &'static str = "chromaturm:ui-base/ui-tree-updated@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:ui-base/ui-tree-updated@0.1.0|UiTreeUpdatedEvent(tick:u64,panel_count:u32,selected_pawn:opt_u64,active_popover_topic:opt_str)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(32);
        out.extend_from_slice(&self.tick.to_le_bytes());
        out.extend_from_slice(&self.panel_count.to_le_bytes());
        write_opt_entity(&mut out, self.selected_pawn);
        write_opt_str(&mut out, self.active_popover_topic.as_deref());
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut reader = UiByteReader::new(bytes);
        let tick = reader.read_u64()?;
        let panel_count = reader.read_u32()?;
        let selected_pawn = reader.read_opt_entity()?;
        let active_popover_topic = reader.read_opt_id()?;
        reader.finish()?;
        Ok(Self {
            tick,
            panel_count,
            selected_pawn,
            active_popover_topic,
        })
    }
}
