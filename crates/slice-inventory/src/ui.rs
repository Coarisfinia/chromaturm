//! Pure stateless vertical UI projection for `slice-inventory`.
//!
//! Renders a clean Approach B `INVENTORY` panel displaying transparent **Weight (`kg`) +
//! Volume (`L`)** usage (no grid Tetris), active containers, equipped multi-material gear
//! with click-to-unfold composition/armor details, and hands-carried entities.

use std::collections::BTreeMap;

use chromaturm_slice_sdk::{EntityId, fnv1a_64_str};
use lib_inventory_contract::{ContainerKind, MaterialId, MaterialSpec, PawnInventorySnapshot};
use lib_ui_contract::{
    RegisterUiPanelCmd, UiAccordionDetail, UiChip, UiDock, UiNode, UiPanel, UiSourceCardKind,
    UiTone,
};

use crate::SLICE_ID;

pub const INVENTORY_PANEL_ID: &str = "inventory";
const STAT_WEIGHT_UI_ID: u64 = fnv1a_64_str("slice_inventory:ui_weight_kg");
const STAT_VOLUME_UI_ID: u64 = fnv1a_64_str("slice_inventory:ui_volume_l");

/// Pure stateless projection of a focused pawn's [`PawnInventorySnapshot`] into a docked [`UiPanel`].
pub fn project_inventory_panel(
    _pawn: EntityId,
    snap: &PawnInventorySnapshot,
    materials: &BTreeMap<MaterialId, MaterialSpec>,
) -> RegisterUiPanelCmd {
    let mut nodes = Vec::new();

    let weight_tone = capacity_tone(snap.total_weight_kg, snap.max_weight_kg);
    let volume_tone = capacity_tone(snap.total_volume_l, snap.max_volume_l);

    let container_lines: Vec<String> = snap
        .containers
        .iter()
        .map(|c| {
            format!(
                "{}: {:.1}/{:.0} kg · {:.1}/{:.0} L ({} items)",
                c.name,
                c.used_weight_kg,
                c.max_weight_kg,
                c.used_volume_l,
                c.max_volume_l,
                c.item_count
            )
        })
        .collect();

    nodes.push(UiNode::StatRow {
        item_id: "inventory:weight_kg".into(),
        stat_id: STAT_WEIGHT_UI_ID,
        label: "Weight (kg)".into(),
        value: snap.total_weight_kg,
        net_delta: 0.0,
        min: 0.0,
        base_max: snap.max_weight_kg.max(1.0),
        effective_max: snap.max_weight_kg.max(1.0),
        accent_tag: weight_tone,
        detail: Some(UiAccordionDetail {
            summary: "Total physical weight of equipped gear, hands cargo, and stored items."
                .into(),
            math_line: format!(
                "{:.1} / {:.1} kg carried",
                snap.total_weight_kg, snap.max_weight_kg
            ),
            ceiling_line: "Weight capacity scales with worn packs & chrome storage upgrades."
                .into(),
            modifiers: Vec::new(),
            influences: container_lines.clone(),
        }),
    });

    nodes.push(UiNode::StatRow {
        item_id: "inventory:volume_l".into(),
        stat_id: STAT_VOLUME_UI_ID,
        label: "Volume (L)".into(),
        value: snap.total_volume_l,
        net_delta: 0.0,
        min: 0.0,
        base_max: snap.max_volume_l.max(1.0),
        effective_max: snap.max_volume_l.max(1.0),
        accent_tag: volume_tone,
        detail: Some(UiAccordionDetail {
            summary: "Container cargo volume in liters (no grid Tetris).".into(),
            math_line: format!(
                "{:.1} / {:.1} L used",
                snap.total_volume_l, snap.max_volume_l
            ),
            ceiling_line:
                "Shrinking device compresses effective weight & volume while preserving EntityId."
                    .into(),
            modifiers: Vec::new(),
            influences: container_lines,
        }),
    });

    if !snap.equipped.is_empty() {
        nodes.push(UiNode::SectionHeader(
            lib_i18n_contract::LocalizedText::key("inventory.equipped").wire(),
        ));
        for item in &snap.equipped {
            let comp_label = item.composition.format_label(materials);
            let mut chips = vec![UiChip::new(
                format!("{:.1} kg", item.effective_weight_kg),
                UiTone::Neutral,
            )];
            if item.armor_summary > 0.05 {
                chips.push(UiChip::new(
                    format!("ARM {:.0}", item.armor_summary),
                    UiTone::Cyan,
                ));
            }
            if item.is_container {
                chips.push(UiChip::new("PACK", UiTone::Amber));
            }
            if item.shrink_scale < 0.99 {
                chips.push(UiChip::new(
                    format!("SHRUNK {:.0}%", item.shrink_scale * 100.0),
                    UiTone::Magenta,
                ));
            }

            let detail = UiAccordionDetail {
                summary: format!("Composition: {comp_label}"),
                math_line: format!(
                    "Mass: {:.2} kg | Vol: {:.1} L | Armor: {:.1}",
                    item.effective_weight_kg, item.effective_volume_l, item.armor_summary
                ),
                ceiling_line: format!("EntityId #{:x} (zero-clone)", item.entity.to_u64()),
                modifiers: Vec::new(),
                influences: vec![format!("Materials: {comp_label}")],
            };
            nodes.push(UiNode::SourceCard {
                item_id: format!("inventory:item_{:x}", item.entity.to_u64()),
                title: item.name.clone(),
                source_slice: SLICE_ID.into(),
                accent_tag: UiTone::Cyan,
                kind: UiSourceCardKind::PassiveAugment {
                    badge: if item.is_container {
                        "WORN PACK".into()
                    } else {
                        "EQUIPPED".into()
                    },
                    damaged_hp: None,
                },
                chips,
                detail: Some(detail),
            });
        }
    }

    if !snap.carried_in_hands.is_empty() {
        nodes.push(UiNode::SectionHeader(
            lib_i18n_contract::LocalizedText::key("inventory.carried").wire(),
        ));
        for item in &snap.carried_in_hands {
            let comp_label = item.composition.format_label(materials);
            nodes.push(UiNode::SourceCard {
                item_id: format!("inventory:hands_{:x}", item.entity.to_u64()),
                title: item.name.clone(),
                source_slice: SLICE_ID.into(),
                accent_tag: UiTone::Amber,
                kind: UiSourceCardKind::PassiveAugment {
                    badge: "HANDS".into(),
                    damaged_hp: None,
                },
                chips: vec![
                    UiChip::new(format!("{:.1} kg", item.effective_weight_kg), UiTone::Amber),
                    UiChip::new(format!("{:.1} L", item.effective_volume_l), UiTone::Neutral),
                ],
                detail: Some(UiAccordionDetail {
                    summary: format!("Direct carry ({comp_label})"),
                    math_line: format!(
                        "EntityId #{:x} | Scale {:.0}%",
                        item.entity.to_u64(),
                        item.shrink_scale * 100.0
                    ),
                    ceiling_line: "Zero-clone entity handle preserved".into(),
                    modifiers: Vec::new(),
                    influences: Vec::new(),
                }),
            });
        }
    }

    if !snap.containers.is_empty() {
        nodes.push(UiNode::SectionHeader(
            lib_i18n_contract::LocalizedText::key("inventory.containers").wire(),
        ));
        for c in &snap.containers {
            let badge = match c.kind {
                ContainerKind::DefaultPockets => "POCKETS",
                ContainerKind::WornPack => "PACK",
                ContainerKind::ChromeImplant => "CHROME",
                ContainerKind::WorldContainer => "CRATE",
            };
            nodes.push(UiNode::KeyValue {
                key: format!("{} [{}]", c.name, badge),
                value: format!(
                    "{:.1}/{:.0}kg · {:.1}/{:.0}L ({})",
                    c.used_weight_kg,
                    c.max_weight_kg,
                    c.used_volume_l,
                    c.max_volume_l,
                    c.item_count
                ),
            });
        }
    }

    let panel = UiPanel {
        panel_id: INVENTORY_PANEL_ID.into(),
        owner_slice: SLICE_ID.into(),
        title: lib_i18n_contract::LocalizedText::key("inventory.title").wire(),
        dock: UiDock::Left,
        order: 20,
        nodes,
    };
    RegisterUiPanelCmd::new(panel)
}

fn capacity_tone(used: f32, max: f32) -> UiTone {
    let ratio = if max > 1e-4 { used / max } else { 0.0 };
    if ratio >= 0.90 {
        UiTone::Danger
    } else if ratio >= 0.70 {
        UiTone::Amber
    } else {
        UiTone::Cyan
    }
}
