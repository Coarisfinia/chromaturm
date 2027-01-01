//! Stateless vertical UI projection for `slice-doors`.

use lib_door_contract::{DoorState, DoorsSummarySnapshot};
use lib_ui_contract::{
    RegisterUiPanelCmd, UiAccordionDetail, UiChip, UiDock, UiNode, UiPanel, UiSourceCardKind,
    UiTone,
};

use crate::SLICE_ID;
use lib_i18n_contract::LocalizedText;
fn text(id: &str) -> String {
    LocalizedText::key(id).wire()
}

pub const DOORS_PANEL_ID: &str = "doors";

/// Projects live interactive door states into a compact `DOORS` HUD panel.
pub fn project_doors_panel(snap: &DoorsSummarySnapshot) -> RegisterUiPanelCmd {
    let mut nodes = Vec::new();
    nodes.push(UiNode::KeyValue {
        key: text("doors.bulkheads"),
        value: LocalizedText::key("doors.count")
            .arg("open", snap.open_doors)
            .arg("closed", snap.closed_doors)
            .arg("cleared", snap.zones_revealed)
            .wire(),
    });

    for door in snap.doors.iter().take(4) {
        let (badge, tone) = match (door.state, door.pending_desired_state) {
            (_, Some(DoorState::Open)) => ("doors.opening", UiTone::Cyan),
            (_, Some(DoorState::Closed)) => ("doors.closing", UiTone::Amber),
            (DoorState::Open, None) => ("doors.open", UiTone::Green),
            (DoorState::Closed, None) => ("doors.closed", UiTone::Amber),
        };
        let mut chips = vec![UiChip::new(
            text(if door.state.is_closed() {
                "doors.closed"
            } else {
                "doors.open"
            }),
            tone,
        )];
        if door.linked_reveal_zone.is_some() {
            if door.exterior_revealed {
                chips.push(UiChip::new(text("doors.clear"), UiTone::Green));
            } else {
                chips.push(UiChip::new(text("doors.fog"), UiTone::Magenta));
            }
        }
        let summary = if door.linked_reveal_zone.is_some() && !door.exterior_revealed {
            text("doors.help")
        } else if door.state.is_closed() {
            text("doors.blocked")
        } else {
            text("doors.passage")
        };
        let detail = UiAccordionDetail {
            summary,
            math_line: LocalizedText::key("doors.grid")
                .arg("x", door.pos.x)
                .arg("y", door.pos.y)
                .arg("z", door.pos.z)
                .arg("height", door.height_voxels)
                .wire(),
            ceiling_line: match door.pending_order_pawn {
                Some(p) => LocalizedText::key("doors.pending")
                    .arg("pawn", p.index)
                    .wire(),
                None => text("doors.none"),
            },
            modifiers: Vec::new(),
            influences: Vec::new(),
        };

        nodes.push(UiNode::SourceCard {
            item_id: format!("doors:door_{}", door.door_id.to_u64()),
            title: door.label.clone(),
            source_slice: SLICE_ID.into(),
            accent_tag: tone,
            kind: UiSourceCardKind::PassiveAugment {
                badge: text(badge),
                damaged_hp: None,
            },
            chips,
            detail: Some(detail),
        });
    }

    RegisterUiPanelCmd::new(UiPanel {
        panel_id: DOORS_PANEL_ID.into(),
        owner_slice: SLICE_ID.into(),
        title: text("doors.title"),
        dock: UiDock::Right,
        order: 6,
        nodes,
    })
}
