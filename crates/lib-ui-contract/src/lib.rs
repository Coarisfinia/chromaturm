//! Pure shared Tier 3 / Tier 4 declarative UI contract library for Chromaturm.
//!
//! Zero `egui`, `wgpu`, or rendering dependencies — strictly typed data structures and
//! bounds-checked wire codecs so:
//! - Feature vertical slices (e.g., `slice-pawn-stats`) own their own UI vertically and
//!   register/update panels + live `(?)` docs popovers in `slice-ui-base`.
//! - `slice-ui-base` composes the shared HUD chrome (`UiTree`) and publishes it to `TypedStore`.
//! - `core-shell` renders `UiTree` via `egui` without importing any `slice-*` crate.

pub mod codec;
pub mod contracts;

use chromaturm_slice_sdk::{CodecError, EntityId, TypedKey};

pub use codec::UiByteReader;
pub use contracts::{
    CloseDocsPopoverCmd, OpenDocsPopoverCmd, RegisterUiPanelCmd, RemoveUiPanelCmd, SelectPawnCmd,
    UiFocusState, UiTree, UiTreeUpdatedEvent,
};

use codec::{write_f32, write_opt_str, write_opt_u32, write_str, write_u32_len};

/// Canonical Tier 3 `TypedStore` namespace owned by `slice-ui-base`.
pub const UI_BASE_NAMESPACE: &str = "slice_ui_base";

/// Tier 3 `TypedKey` publishing the composed [`UiTree`] for `core-shell` to render.
pub const UI_TREE_KEY: TypedKey<UiTree> = TypedKey::new(UI_BASE_NAMESPACE, 1);

/// Tier 3 `TypedKey` publishing lightweight focus/popover state for feature slices to read.
pub const UI_FOCUS_KEY: TypedKey<UiFocusState> = TypedKey::new(UI_BASE_NAMESPACE, 2);

pub const MAX_TEXT_LEN: usize = 2048;
pub const MAX_ID_LEN: usize = 512;
pub const MAX_PANEL_NODES: usize = 512;
pub const MAX_PANELS: usize = 64;
pub const MAX_POPOVERS_PER_PANEL: usize = 128;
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

/// Typed interactive UI action emitted when a player clicks a button or `(?)` icon.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UiAction {
    OpenPopover(String),
    ClosePopover,
    SelectPawn(EntityId),
    Custom { action_id: String },
}

impl UiAction {
    fn encode_bytes(&self, out: &mut Vec<u8>) {
        match self {
            Self::OpenPopover(topic) => {
                out.push(0);
                write_str(out, topic);
            }
            Self::ClosePopover => out.push(1),
            Self::SelectPawn(entity) => {
                out.push(2);
                out.extend_from_slice(&entity.to_u64().to_le_bytes());
            }
            Self::Custom { action_id } => {
                out.push(3);
                write_str(out, action_id);
            }
        }
    }

    fn decode_from(reader: &mut UiByteReader<'_>) -> Result<Self, CodecError> {
        match reader.read_u8()? {
            0 => Ok(Self::OpenPopover(reader.read_non_empty_id()?)),
            1 => Ok(Self::ClosePopover),
            2 => Ok(Self::SelectPawn(EntityId::from_u64(reader.read_u64()?))),
            3 => Ok(Self::Custom {
                action_id: reader.read_non_empty_id()?,
            }),
            _ => Err(CodecError::InvalidValue("unknown UiAction discriminant")),
        }
    }
}

/// Declarative node inside a [`UiPanel`].
#[derive(Debug, Clone, PartialEq)]
pub enum UiNode {
    SectionHeader(String),
    StatRow {
        stat_id: u64,
        label: String,
        value: f32,
        min: f32,
        base_max: f32,
        effective_max: f32,
        help_topic_id: Option<String>,
        accent_tag: UiTone,
    },
    ModifierRow {
        label: String,
        delta: f32,
        max_delta: f32,
        source_slice: String,
    },
    KeyValue {
        key: String,
        value: String,
    },
    Badge {
        text: String,
        tone: UiTone,
    },
    Button {
        label: String,
        action: UiAction,
    },
}

impl UiNode {
    fn encode_bytes(&self, out: &mut Vec<u8>) {
        match self {
            Self::SectionHeader(title) => {
                out.push(0);
                write_str(out, title);
            }
            Self::StatRow {
                stat_id,
                label,
                value,
                min,
                base_max,
                effective_max,
                help_topic_id,
                accent_tag,
            } => {
                out.push(1);
                out.extend_from_slice(&stat_id.to_le_bytes());
                write_str(out, label);
                write_f32(out, *value);
                write_f32(out, *min);
                write_f32(out, *base_max);
                write_f32(out, *effective_max);
                write_opt_str(out, help_topic_id.as_deref());
                out.push(accent_tag.as_u8());
            }
            Self::ModifierRow {
                label,
                delta,
                max_delta,
                source_slice,
            } => {
                out.push(2);
                write_str(out, label);
                write_f32(out, *delta);
                write_f32(out, *max_delta);
                write_str(out, source_slice);
            }
            Self::KeyValue { key, value } => {
                out.push(3);
                write_str(out, key);
                write_str(out, value);
            }
            Self::Badge { text, tone } => {
                out.push(4);
                write_str(out, text);
                out.push(tone.as_u8());
            }
            Self::Button { label, action } => {
                out.push(5);
                write_str(out, label);
                action.encode_bytes(out);
            }
        }
    }

    fn decode_from(reader: &mut UiByteReader<'_>) -> Result<Self, CodecError> {
        match reader.read_u8()? {
            0 => Ok(Self::SectionHeader(reader.read_text()?)),
            1 => Ok(Self::StatRow {
                stat_id: reader.read_u64()?,
                label: reader.read_text()?,
                value: reader.read_finite_f32()?,
                min: reader.read_finite_f32()?,
                base_max: reader.read_finite_f32()?,
                effective_max: reader.read_finite_f32()?,
                help_topic_id: reader.read_opt_id()?,
                accent_tag: UiTone::from_u8(reader.read_u8()?)?,
            }),
            2 => Ok(Self::ModifierRow {
                label: reader.read_text()?,
                delta: reader.read_finite_f32()?,
                max_delta: reader.read_finite_f32()?,
                source_slice: reader.read_id()?,
            }),
            3 => Ok(Self::KeyValue {
                key: reader.read_text()?,
                value: reader.read_text()?,
            }),
            4 => Ok(Self::Badge {
                text: reader.read_text()?,
                tone: UiTone::from_u8(reader.read_u8()?)?,
            }),
            5 => Ok(Self::Button {
                label: reader.read_text()?,
                action: UiAction::decode_from(reader)?,
            }),
            _ => Err(CodecError::InvalidValue("unknown UiNode discriminant")),
        }
    }
}

/// Live modifier breakdown row shown inside a [`UiPopover`].
#[derive(Debug, Clone, PartialEq)]
pub struct UiModifierDoc {
    pub label: String,
    pub flat_delta: f32,
    pub max_delta: f32,
    pub remaining_ticks: Option<u32>,
    pub source_slice: String,
}

impl UiModifierDoc {
    fn encode_bytes(&self, out: &mut Vec<u8>) {
        write_str(out, &self.label);
        write_f32(out, self.flat_delta);
        write_f32(out, self.max_delta);
        write_opt_u32(out, self.remaining_ticks);
        write_str(out, &self.source_slice);
    }

    fn decode_from(reader: &mut UiByteReader<'_>) -> Result<Self, CodecError> {
        Ok(Self {
            label: reader.read_text()?,
            flat_delta: reader.read_finite_f32()?,
            max_delta: reader.read_finite_f32()?,
            remaining_ticks: reader.read_opt_u32()?,
            source_slice: reader.read_id()?,
        })
    }
}

/// Live `(?)` docs popover populated directly from registered slice metadata and live modifiers.
#[derive(Debug, Clone, PartialEq)]
pub struct UiPopover {
    pub topic_id: String,
    pub title: String,
    pub summary: String,
    pub value_line: String,
    pub ceiling_line: String,
    pub modifiers: Vec<UiModifierDoc>,
    pub influences: Vec<String>,
}

impl UiPopover {
    pub fn encode_bytes(&self, out: &mut Vec<u8>) {
        write_str(out, &self.topic_id);
        write_str(out, &self.title);
        write_str(out, &self.summary);
        write_str(out, &self.value_line);
        write_str(out, &self.ceiling_line);
        write_u32_len(out, self.modifiers.len());
        for m in &self.modifiers {
            m.encode_bytes(out);
        }
        write_u32_len(out, self.influences.len());
        for line in &self.influences {
            write_str(out, line);
        }
    }

    pub fn decode_from(reader: &mut UiByteReader<'_>) -> Result<Self, CodecError> {
        let topic_id = reader.read_non_empty_id()?;
        let title = reader.read_text()?;
        let summary = reader.read_text()?;
        let value_line = reader.read_text()?;
        let ceiling_line = reader.read_text()?;
        let mod_count = reader.read_u32()? as usize;
        if mod_count > MAX_MODIFIER_DOCS {
            return Err(CodecError::InvalidValue(
                "UiPopover modifiers count exceeds maximum",
            ));
        }
        let mut modifiers = Vec::with_capacity(mod_count);
        for _ in 0..mod_count {
            modifiers.push(UiModifierDoc::decode_from(reader)?);
        }
        let inf_count = reader.read_u32()? as usize;
        if inf_count > MAX_INFLUENCE_LINES {
            return Err(CodecError::InvalidValue(
                "UiPopover influences count exceeds maximum",
            ));
        }
        let mut influences = Vec::with_capacity(inf_count);
        for _ in 0..inf_count {
            influences.push(reader.read_text()?);
        }
        Ok(Self {
            topic_id,
            title,
            summary,
            value_line,
            ceiling_line,
            modifiers,
            influences,
        })
    }
}

/// Dockable UI panel owned vertically by a single feature slice.
#[derive(Debug, Clone, PartialEq)]
pub struct UiPanel {
    pub panel_id: String,
    pub owner_slice: String,
    pub title: String,
    pub dock: UiDock,
    pub order: i32,
    pub nodes: Vec<UiNode>,
}

impl UiPanel {
    pub fn encode_bytes(&self, out: &mut Vec<u8>) {
        write_str(out, &self.panel_id);
        write_str(out, &self.owner_slice);
        write_str(out, &self.title);
        out.push(self.dock.as_u8());
        out.extend_from_slice(&self.order.to_le_bytes());
        write_u32_len(out, self.nodes.len());
        for node in &self.nodes {
            node.encode_bytes(out);
        }
    }

    pub fn decode_from(reader: &mut UiByteReader<'_>) -> Result<Self, CodecError> {
        let panel_id = reader.read_non_empty_id()?;
        let owner_slice = reader.read_non_empty_id()?;
        let title = reader.read_text()?;
        let dock = UiDock::from_u8(reader.read_u8()?)?;
        let order = reader.read_i32()?;
        let node_count = reader.read_u32()? as usize;
        if node_count > MAX_PANEL_NODES {
            return Err(CodecError::InvalidValue(
                "UiPanel nodes count exceeds maximum",
            ));
        }
        let mut nodes = Vec::with_capacity(node_count);
        for _ in 0..node_count {
            nodes.push(UiNode::decode_from(reader)?);
        }
        Ok(Self {
            panel_id,
            owner_slice,
            title,
            dock,
            order,
            nodes,
        })
    }
}
