//! Stateless vertical UI projection for `slice-foreground-transit`.
//!
//! Uses DRY Approach B HUD primitives (`lib-ui-contract`) with zero raw `Color32`,
//! zero Unicode emojis, and concise wrap-safe labels.

use lib_transit_contract::{TransitMission, TransitSummarySnapshot, VehiclePhase};
use lib_ui_contract::{
    RegisterUiPanelCmd, UiAccordionDetail, UiChip, UiDock, UiNode, UiPanel, UiSourceCardKind,
    UiTone,
};

use crate::SLICE_ID;

pub const TRANSIT_PANEL_ID: &str = "transit";

/// Projects live foreground `+Z` boulevard & sky-lane traffic into a compact vertical `TRANSIT` HUD panel.
pub fn project_transit_panel(snap: &TransitSummarySnapshot) -> RegisterUiPanelCmd {
    let mut nodes = Vec::new();
    let ground_count = snap.ground_vehicle_count();
    let sky_count = snap.sky_vehicle_count();
    let faded_count = snap.faded_vehicle_count();

    nodes.push(UiNode::KeyValue {
        key: "Corridor +Z".into(),
        value: format!(
            "{} lanes · {} ground · {} sky",
            snap.lanes.len(),
            ground_count,
            sky_count
        ),
    });
    nodes.push(UiNode::KeyValue {
        key: "Transit Log".into(),
        value: format!(
            "{} disp · {} drops · {} board · {} fade",
            snap.total_dispatched, snap.total_disembarked, snap.total_boarded, faded_count
        ),
    });

    // Prioritize active mission vehicles, then ambient foreground traffic (cap to 3 compact cards).
    let mut ordered: Vec<_> = snap.vehicles.iter().collect();
    ordered.sort_by_key(|v| (v.mission == TransitMission::AmbientTraffic, v.id.as_u64()));

    for veh in ordered.into_iter().take(3) {
        let tone = match veh.mission {
            TransitMission::AmbientTraffic => UiTone::Cyan,
            TransitMission::RaiderArrival => UiTone::Danger,
            TransitMission::MegacorpRetaliation => UiTone::Magenta,
            TransitMission::MegacorpRestock => UiTone::Amber,
            TransitMission::InterTowerHail => UiTone::Green,
        };
        let lane_label = snap
            .lane(veh.lane_id)
            .map_or("CORRIDOR", |l| l.kind.label());
        let mut chips = vec![
            UiChip::new(lane_label, UiTone::Cyan),
            UiChip::new(veh.phase.label(), UiTone::Cyan),
        ];
        if veh.depth_fade_alpha < 0.99 {
            chips.push(UiChip::new("FADED", UiTone::Amber));
        }
        let status_summary = match veh.phase {
            VehiclePhase::Cruising => "Streaming across +Z facade (click-through)".into(),
            VehiclePhase::ApproachingDrop => "Inbound to tower curb or sky-dock".into(),
            VehiclePhase::Disembarking => "Active drop/boarding window at tower facade".into(),
            VehiclePhase::Departing => "Accelerating out of +Z transit corridor".into(),
        };
        let detail = UiAccordionDetail {
            summary: status_summary,
            math_line: format!(
                "Pos ({:.1}, {:.1}, +{:.1}) · vx {:.2} · alpha {:.2}",
                veh.pos[0], veh.pos[1], veh.pos[2], veh.vel_x, veh.depth_fade_alpha
            ),
            ceiling_line: format!(
                "Lane #{} · {} passengers · click-through {}",
                veh.lane_id.as_u32(),
                veh.passenger_ids.len(),
                if veh.click_through { "ON" } else { "OFF" }
            ),
            modifiers: Vec::new(),
            influences: Vec::new(),
        };

        nodes.push(UiNode::SourceCard {
            item_id: format!("transit:veh_{}", veh.id.as_u64()),
            title: veh.kind.label().into(),
            source_slice: SLICE_ID.into(),
            accent_tag: tone,
            kind: UiSourceCardKind::PassiveAugment {
                badge: veh.mission.label().into(),
                damaged_hp: None,
            },
            chips,
            detail: Some(detail),
        });
    }

    RegisterUiPanelCmd::new(UiPanel {
        panel_id: TRANSIT_PANEL_ID.into(),
        owner_slice: SLICE_ID.into(),
        title: lib_i18n_contract::LocalizedText::key("foreground-transit.title").wire(),
        dock: UiDock::Right,
        order: 2,
        nodes,
    })
}
