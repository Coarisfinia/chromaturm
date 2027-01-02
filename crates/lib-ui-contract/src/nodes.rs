//! Declarative HUD panel, node, source-card, and inline accordion detail types.

use chromaturm_slice_sdk::CodecError;

use crate::codec::{UiByteReader, write_f32, write_opt_u32, write_str, write_u32_len};
use crate::{
    MAX_CHIPS_PER_CARD, MAX_INFLUENCE_LINES, MAX_MODIFIER_DOCS, MAX_PANEL_NODES, UiAction, UiDock,
    UiTone,
};

/// Compact inline tradeoff chip rendered on a [`UiNode::SourceCard`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UiChip {
    pub text: String,
    pub tone: UiTone,
}

impl UiChip {
    pub fn new(text: impl Into<String>, tone: UiTone) -> Self {
        Self {
            text: text.into(),
            tone,
        }
    }

    fn encode_bytes(&self, out: &mut Vec<u8>) {
        write_str(out, &self.text);
        out.push(self.tone.as_u8());
    }

    fn decode_from(reader: &mut UiByteReader<'_>) -> Result<Self, CodecError> {
        Ok(Self {
            text: reader.read_text()?,
            tone: UiTone::from_u8(reader.read_u8()?)?,
        })
    }
}

/// Presentation mode for a unified [`UiNode::SourceCard`] under `CONDITIONS & AUGMENTS`.
#[derive(Debug, Clone, PartialEq)]
pub enum UiSourceCardKind {
    /// Decaying timed condition (e.g., Canned Synth-Coffee / Caffeinated) with a single timer bar.
    TimedCondition {
        remaining_ticks: u32,
        max_ticks: u32,
    },
    /// Passive cyberware augment, physical equipment, or ceiling-raising overclock badge.
    ///
    /// When `damaged_hp` is `Some((hp, max_hp))` (`hp < max_hp`), renders a durability HP bar and
    /// `hp / max_hp` readout so damaged gear stands out immediately. When `None` (full HP or
    /// non-durability effect), renders cleanly with no HP bar and no numbers.
    PassiveAugment {
        badge: String,
        damaged_hp: Option<(f32, f32)>,
    },
}

impl UiSourceCardKind {
    fn encode_bytes(&self, out: &mut Vec<u8>) {
        match self {
            Self::TimedCondition {
                remaining_ticks,
                max_ticks,
            } => {
                out.push(0);
                out.extend_from_slice(&remaining_ticks.to_le_bytes());
                out.extend_from_slice(&max_ticks.to_le_bytes());
            }
            Self::PassiveAugment { badge, damaged_hp } => {
                out.push(1);
                write_str(out, badge);
                match damaged_hp {
                    Some((hp, max_hp)) => {
                        out.push(1);
                        write_f32(out, *hp);
                        write_f32(out, *max_hp);
                    }
                    None => out.push(0),
                }
            }
        }
    }

    fn decode_from(reader: &mut UiByteReader<'_>) -> Result<Self, CodecError> {
        match reader.read_u8()? {
            0 => Ok(Self::TimedCondition {
                remaining_ticks: reader.read_u32()?,
                max_ticks: reader.read_u32()?,
            }),
            1 => {
                let badge = reader.read_text()?;
                let damaged_hp = match reader.read_u8()? {
                    0 => None,
                    1 => Some((reader.read_finite_f32()?, reader.read_finite_f32()?)),
                    _ => return Err(CodecError::InvalidValue("Option tag must be 0 or 1")),
                };
                Ok(Self::PassiveAugment { badge, damaged_hp })
            }
            _ => Err(CodecError::InvalidValue(
                "unknown UiSourceCardKind discriminant",
            )),
        }
    }
}

/// Live modifier breakdown row shown inside an unfolded [`UiAccordionDetail`].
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

/// Inline click-to-unfold accordion payload attached to a stat row or source card.
#[derive(Debug, Clone, PartialEq)]
pub struct UiAccordionDetail {
    pub summary: String,
    pub math_line: String,
    pub ceiling_line: String,
    pub modifiers: Vec<UiModifierDoc>,
    pub influences: Vec<String>,
}

impl UiAccordionDetail {
    pub fn encode_bytes(&self, out: &mut Vec<u8>) {
        write_str(out, &self.summary);
        write_str(out, &self.math_line);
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
        let summary = reader.read_text()?;
        let math_line = reader.read_text()?;
        let ceiling_line = reader.read_text()?;
        let mod_count = reader.read_u32()? as usize;
        if mod_count > MAX_MODIFIER_DOCS {
            return Err(CodecError::InvalidValue(
                "UiAccordionDetail modifiers count exceeds maximum",
            ));
        }
        let mut modifiers = Vec::with_capacity(mod_count);
        for _ in 0..mod_count {
            modifiers.push(UiModifierDoc::decode_from(reader)?);
        }
        let inf_count = reader.read_u32()? as usize;
        if inf_count > MAX_INFLUENCE_LINES {
            return Err(CodecError::InvalidValue(
                "UiAccordionDetail influences count exceeds maximum",
            ));
        }
        let mut influences = Vec::with_capacity(inf_count);
        for _ in 0..inf_count {
            influences.push(reader.read_text()?);
        }
        Ok(Self {
            summary,
            math_line,
            ceiling_line,
            modifiers,
            influences,
        })
    }
}

/// Declarative node inside a [`UiPanel`].
#[derive(Debug, Clone, PartialEq)]
pub enum UiNode {
    Viewport(crate::viewport::Viewport),
    SectionHeader(String),
    StatRow {
        item_id: String,
        stat_id: u64,
        label: String,
        value: f32,
        net_delta: f32,
        min: f32,
        base_max: f32,
        effective_max: f32,
        accent_tag: UiTone,
        detail: Option<UiAccordionDetail>,
    },
    SourceCard {
        item_id: String,
        title: String,
        source_slice: String,
        accent_tag: UiTone,
        kind: UiSourceCardKind,
        chips: Vec<UiChip>,
        detail: Option<UiAccordionDetail>,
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
    /// Returns the expandable accordion item ID if this node supports click-to-unfold.
    pub fn expandable_item_id(&self) -> Option<&str> {
        match self {
            Self::StatRow { item_id, .. } | Self::SourceCard { item_id, .. } => {
                Some(item_id.as_str())
            }
            _ => None,
        }
    }

    fn encode_bytes(&self, out: &mut Vec<u8>) {
        match self {
            Self::SectionHeader(title) => {
                out.push(0);
                write_str(out, title);
            }
            Self::StatRow {
                item_id,
                stat_id,
                label,
                value,
                net_delta,
                min,
                base_max,
                effective_max,
                accent_tag,
                detail,
            } => {
                out.push(1);
                write_str(out, item_id);
                out.extend_from_slice(&stat_id.to_le_bytes());
                write_str(out, label);
                write_f32(out, *value);
                write_f32(out, *net_delta);
                write_f32(out, *min);
                write_f32(out, *base_max);
                write_f32(out, *effective_max);
                out.push(accent_tag.as_u8());
                encode_opt_detail(out, detail.as_ref());
            }
            Self::SourceCard {
                item_id,
                title,
                source_slice,
                accent_tag,
                kind,
                chips,
                detail,
            } => {
                out.push(2);
                write_str(out, item_id);
                write_str(out, title);
                write_str(out, source_slice);
                out.push(accent_tag.as_u8());
                kind.encode_bytes(out);
                write_u32_len(out, chips.len());
                for chip in chips {
                    chip.encode_bytes(out);
                }
                encode_opt_detail(out, detail.as_ref());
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
            Self::Viewport(v) => {
                let bytes = if v.accents.is_empty()
                    && v.hints.is_empty()
                    && v.callouts.is_empty()
                    && v.callout_mode == crate::viewport::ViewportCalloutMode::Auto
                {
                    out.push(6);
                    postcard::to_allocvec(&(&v.points, &v.signals, v.context))
                } else {
                    out.push(7);
                    postcard::to_allocvec(v)
                }
                .expect("serializable viewport");
                write_u32_len(out, bytes.len());
                out.extend(bytes);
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
                item_id: reader.read_non_empty_id()?,
                stat_id: reader.read_u64()?,
                label: reader.read_text()?,
                value: reader.read_finite_f32()?,
                net_delta: reader.read_finite_f32()?,
                min: reader.read_finite_f32()?,
                base_max: reader.read_finite_f32()?,
                effective_max: reader.read_finite_f32()?,
                accent_tag: UiTone::from_u8(reader.read_u8()?)?,
                detail: decode_opt_detail(reader)?,
            }),
            2 => {
                let item_id = reader.read_non_empty_id()?;
                let title = reader.read_text()?;
                let source_slice = reader.read_id()?;
                let accent_tag = UiTone::from_u8(reader.read_u8()?)?;
                let kind = UiSourceCardKind::decode_from(reader)?;
                let chip_count = reader.read_u32()? as usize;
                if chip_count > MAX_CHIPS_PER_CARD {
                    return Err(CodecError::InvalidValue(
                        "SourceCard chips count exceeds maximum",
                    ));
                }
                let mut chips = Vec::with_capacity(chip_count);
                for _ in 0..chip_count {
                    chips.push(UiChip::decode_from(reader)?);
                }
                let detail = decode_opt_detail(reader)?;
                Ok(Self::SourceCard {
                    item_id,
                    title,
                    source_slice,
                    accent_tag,
                    kind,
                    chips,
                    detail,
                })
            }
            3 => Ok(Self::KeyValue {
                key: reader.read_text()?,
                value: reader.read_text()?,
            }),
            4 => Ok(Self::Badge {
                text: reader.read_text()?,
                tone: UiTone::from_u8(reader.read_u8()?)?,
            }),
            6 => {
                let len = reader.read_u32()? as usize;
                let (points, signals, context) = postcard::from_bytes(reader.read_slice(len)?)
                    .map_err(|_| CodecError::InvalidValue("legacy viewport"))?;
                Ok(Self::Viewport(crate::viewport::Viewport {
                    points,
                    signals,
                    context,
                    ..Default::default()
                }))
            }
            7 => {
                let len = reader.read_u32()? as usize;
                Ok(Self::Viewport(
                    postcard::from_bytes(reader.read_slice(len)?)
                        .map_err(|_| CodecError::InvalidValue("viewport"))?,
                ))
            }
            5 => Ok(Self::Button {
                label: reader.read_text()?,
                action: UiAction::decode_from(reader)?,
            }),
            _ => Err(CodecError::InvalidValue("unknown UiNode discriminant")),
        }
    }
}

fn encode_opt_detail(out: &mut Vec<u8>, detail: Option<&UiAccordionDetail>) {
    match detail {
        Some(d) => {
            out.push(1);
            d.encode_bytes(out);
        }
        None => out.push(0),
    }
}

fn decode_opt_detail(
    reader: &mut UiByteReader<'_>,
) -> Result<Option<UiAccordionDetail>, CodecError> {
    match reader.read_u8()? {
        0 => Ok(None),
        1 => Ok(Some(UiAccordionDetail::decode_from(reader)?)),
        _ => Err(CodecError::InvalidValue("Option tag must be 0 or 1")),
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
