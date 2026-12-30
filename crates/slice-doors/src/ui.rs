//! Stateless vertical UI projection for `slice-doors`.

use lib_door_contract::{DoorState, DoorsSummarySnapshot};
use lib_ui_contract::{
    RegisterUiPanelCmd, UiAccordionDetail, UiChip, UiDock, UiNode, UiPanel, UiSourceCardKind,
    UiTone,
};

use crate::SLICE_ID;

pub const DOORS_PANEL_ID: &str = "doors";

/// Projects live interactive door states into a compact `DOORS` HUD panel.
pub fn project_doors_panel(snap: &DoorsSummarySnapshot) -> RegisterUiPanelCmd {
    let mut nodes = Vec::new();
    nodes.push(UiNode::KeyValue {
        key: "Bulkheads".into(),
        value: format!(
            "{} open · {} closed · {} fog cleared",
            snap.open_doors, snap.closed_doors, snap.zones_revealed
        ),
    });

    for door in snap.doors.iter().take(4) {
        let (badge, tone) = match (door.state, door.pending_desired_state) {
            (_, Some(DoorState::Open)) => ("OPENING", UiTone::Cyan),
            (_, Some(DoorState::Closed)) => ("CLOSING", UiTone::Amber),
            (DoorState::Open, None) => ("OPEN", UiTone::Green),
            (DoorState::Closed, None) => ("CLOSED", UiTone::Amber),
        };
        let mut chips = vec![UiChip::new(door.state.label(), tone)];
        if door.linked_reveal_zone.is_some() {
            if door.exterior_revealed {
                chips.push(UiChip::new("STREET CLEAR", UiTone::Green));
            } else {
                chips.push(UiChip::new("FOGGED", UiTone::Magenta));
            }
        }
        let summary = if door.linked_reveal_zone.is_some() && !door.exterior_revealed {
            "Right-click door with selected pawn to open and reveal exterior street".into()
        } else if door.state.is_closed() {
            "Closed bulkhead blocks movement and occludes fog".into()
        } else {
            "Open bulkhead allows passage onto exterior street".into()
        };
        let detail = UiAccordionDetail {
            summary,
            math_line: format!(
                "Grid ({}, {}, {}) · Height {} tiles",
                door.pos.x, door.pos.y, door.pos.z, door.height_voxels
            ),
            ceiling_line: match door.pending_order_pawn {
                Some(p) => format!("Pending order: pawn #{:x}", p.index),
                None => "No pending toggle order".into(),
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
                badge: badge.into(),
                damaged_hp: None,
            },
            chips,
            detail: Some(detail),
        });
    }

    RegisterUiPanelCmd::new(UiPanel {
        panel_id: DOORS_PANEL_ID.into(),
        owner_slice: SLICE_ID.into(),
        title: "DOORS".into(),
        dock: UiDock::Right,
        order: 6,
        nodes,
    })
}
