//! Pure shared Tier 3 / Tier 4 declarative UI contract library for Chromaturm.
//!
//! Zero `egui`, `wgpu`, or rendering dependencies — strictly typed data structures and
//! bounds-checked wire codecs so:
//! - Feature vertical slices (e.g., `slice-pawn-stats`) own their own UI vertically and
//!   register/update panels with inline click-to-unfold accordion details in `slice-ui-base`.
//! - `slice-ui-base` composes the shared HUD chrome (`UiTree`) and publishes it to `TypedStore`.
//! - `core-shell` renders `UiTree` via `egui` without importing any `slice-*` crate.

pub mod codec;
pub mod contracts;
pub mod nodes;
pub mod viewport;

use chromaturm_slice_sdk::{CodecError, EntityId, TypedKey};

pub use codec::UiByteReader;
pub use contracts::{
    RegisterUiPanelCmd, RemoveUiPanelCmd, SelectPawnCmd, ToggleExpandCmd, UiFocusState, UiTree,
    UiTreeUpdatedEvent,
};
pub use nodes::{UiAccordionDetail, UiChip, UiModifierDoc, UiNode, UiPanel, UiSourceCardKind};

use codec::write_str;

/// Canonical Tier 3 `TypedStore` namespace owned by `slice-ui-base`.
pub const UI_BASE_NAMESPACE: &str = "slice_ui_base";

/// Tier 3 `TypedKey` publishing the composed [`UiTree`] for `core-shell` to render.
pub const UI_TREE_KEY: TypedKey<UiTree> = TypedKey::new(UI_BASE_NAMESPACE, 1);

/// Tier 3 `TypedKey` publishing lightweight focus & expanded-accordion state for feature slices.
pub const UI_FOCUS_KEY: TypedKey<UiFocusState> = TypedKey::new(UI_BASE_NAMESPACE, 2);

pub const MAX_TEXT_LEN: usize = 2048;
pub const MAX_ID_LEN: usize = 512;
pub const MAX_PANEL_NODES: usize = 512;
pub const MAX_PANELS: usize = 64;
pub const MAX_EXPANDED_IDS: usize = 128;
pub const MAX_CHIPS_PER_CARD: usize = 16;
pub const MAX_MODIFIER_DOCS: usize = 64;
pub const MAX_INFLUENCE_LINES: usize = 32;

/// Screen dock region managed by `slice-ui-base`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u8)]
pub enum UiDock {
    TopBar = 0,
    Left = 1,
    Right = 2,
    Bottom = 3,
    Context = 4,
}

impl UiDock {
    pub const fn as_u8(self) -> u8 {
        self as u8
    }

    pub const fn from_u8(raw: u8) -> Result<Self, CodecError> {
        match raw {
            0 => Ok(Self::TopBar),
            1 => Ok(Self::Left),
            2 => Ok(Self::Right),
            3 => Ok(Self::Bottom),
            4 => Ok(Self::Context),
            _ => Err(CodecError::InvalidValue("unknown UiDock discriminant")),
        }
    }
}

/// Semantic accent tone interpreted by `core-shell`'s cyberpunk theme.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
#[repr(u8)]
pub enum UiTone {
    #[default]
    Neutral = 0,
    Cyan = 1,
    Magenta = 2,
    Amber = 3,
    Green = 4,
    Danger = 5,
}

impl UiTone {
    pub const fn as_u8(self) -> u8 {
        self as u8
    }

    pub const fn from_u8(raw: u8) -> Result<Self, CodecError> {
        match raw {
            0 => Ok(Self::Neutral),
            1 => Ok(Self::Cyan),
            2 => Ok(Self::Magenta),
            3 => Ok(Self::Amber),
            4 => Ok(Self::Green),
            5 => Ok(Self::Danger),
            _ => Err(CodecError::InvalidValue("unknown UiTone discriminant")),
        }
    }
}

/// Typed interactive UI action emitted when a player clicks an accordion row/card or button.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UiAction {
    ToggleExpand(String),
    SelectPawn(EntityId),
    Custom { action_id: String },
    Project(chromaturm_slice_sdk::ContractCommandEnvelope),
    Dispatch(chromaturm_slice_sdk::ContractCommandEnvelope),
    Focus(EntityId),
}

impl UiAction {
    pub(crate) fn encode_bytes(&self, out: &mut Vec<u8>) {
        match self {
            Self::ToggleExpand(item_id) => {
                out.push(0);
                write_str(out, item_id);
            }
            Self::SelectPawn(entity) => {
                out.push(1);
                out.extend_from_slice(&entity.to_u64().to_le_bytes());
            }
            Self::Focus(id) => {
                out.push(5);
                out.extend_from_slice(&id.to_u64().to_le_bytes());
            }
            Self::Project(cmd) | Self::Dispatch(cmd) => {
                out.push(if matches!(self, Self::Project(_)) {
                    3
                } else {
                    4
                });
                write_str(out, &cmd.interface_id);
                out.extend_from_slice(&cmd.schema_hash.to_le_bytes());
                codec::write_u32_len(out, cmd.payload.len());
                out.extend_from_slice(&cmd.payload);
            }
            Self::Custom { action_id } => {
                out.push(2);
                write_str(out, action_id);
            }
        }
    }

    pub(crate) fn decode_from(reader: &mut UiByteReader<'_>) -> Result<Self, CodecError> {
        match reader.read_u8()? {
            0 => Ok(Self::ToggleExpand(reader.read_non_empty_id()?)),
            1 => Ok(Self::SelectPawn(EntityId::from_u64(reader.read_u64()?))),
            2 => Ok(Self::Custom {
                action_id: reader.read_non_empty_id()?,
            }),
            5 => Ok(Self::Focus(EntityId::from_u64(reader.read_u64()?))),
            kind @ (3 | 4) => {
                let interface_id = reader.read_non_empty_id()?;
                let schema_hash = reader.read_u64()?;
                let len = reader.read_u32()? as usize;
                let wrap = if kind == 3 {
                    Self::Project
                } else {
                    Self::Dispatch
                };
                Ok(wrap(chromaturm_slice_sdk::ContractCommandEnvelope::new(
                    interface_id,
                    schema_hash,
                    reader.read_slice(len)?.to_vec(),
                )))
            }
            _ => Err(CodecError::InvalidValue("unknown UiAction discriminant")),
        }
    }
}

impl UiTree {
    /// Transform visible fields without touching stable IDs, commands, or gameplay values.
    pub fn map_text(&mut self, mut map: impl FnMut(&str) -> String) {
        let mut apply = |s: &mut String| *s = map(s);
        apply(&mut self.top_bar_title);
        apply(&mut self.focus_label);
        for panel in &mut self.panels {
            apply(&mut panel.title);
            for node in &mut panel.nodes {
                let detail = match node {
                    UiNode::Viewport(v) => {
                        for a in &mut v.accents {
                            apply(&mut a.label);
                        }
                        for h in &mut v.hints {
                            apply(h);
                        }
                        for callout in &mut v.callouts {
                            apply(&mut callout.role_label);
                            apply(&mut callout.callsign);
                        }
                        continue;
                    }
                    UiNode::SectionHeader(text)
                    | UiNode::Badge { text, .. }
                    | UiNode::Button { label: text, .. } => {
                        apply(text);
                        continue;
                    }
                    UiNode::KeyValue { key, value } => {
                        apply(key);
                        apply(value);
                        continue;
                    }
                    UiNode::StatRow { label, detail, .. } => {
                        apply(label);
                        detail
                    }
                    UiNode::SourceCard {
                        title,
                        kind,
                        chips,
                        detail,
                        ..
                    } => {
                        apply(title);
                        if let UiSourceCardKind::PassiveAugment { badge, .. } = kind {
                            apply(badge);
                        }
                        for chip in chips {
                            apply(&mut chip.text);
                        }
                        detail
                    }
                };
                if let Some(d) = detail {
                    apply(&mut d.summary);
                    apply(&mut d.math_line);
                    apply(&mut d.ceiling_line);
                    for m in &mut d.modifiers {
                        apply(&mut m.label);
                    }
                    for line in &mut d.influences {
                        apply(line);
                    }
                }
            }
        }
    }
}
