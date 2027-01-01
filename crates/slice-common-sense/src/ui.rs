//! Pure stateless vertical UI projection for `slice-common-sense`.
//!
//! Renders an Approach B `COMMON SENSE` HUD panel docked on the right side
//! showing opportunistic pocket-fill counts, Shrink Ray preps, active visibility
//! and hazard guards, and slice-registered opportunity rules.

use lib_common_sense_contract::CommonSenseSummarySnapshot;
use lib_ui_contract::{
    RegisterUiPanelCmd, UiAccordionDetail, UiChip, UiDock, UiNode, UiPanel, UiSourceCardKind,
    UiTone,
};

use crate::SLICE_ID;

pub const COMMON_SENSE_PANEL_ID: &str = "common-sense";

/// Pure stateless projection of [`CommonSenseSummarySnapshot`] into a docked [`UiPanel`].
pub fn project_common_sense_panel(snap: &CommonSenseSummarySnapshot) -> RegisterUiPanelCmd {
    let total_ops = snap
        .pocket_fills_completed
        .saturating_add(snap.shrink_preps_completed)
        .saturating_add(snap.custom_rules_triggered);
    let tone = if snap.active_hazard_tiles > 0 {
        UiTone::Amber
    } else if total_ops > 0 {
        UiTone::Cyan
    } else {
        UiTone::Green
    };

    let fog_label = if snap.require_revealed_fog {
        "FOG GATE"
    } else {
        "FOG FREE"
    };
    let safe_label = if snap.require_safe_tiles {
        "SAFE GATE"
    } else {
        "HAZARD OK"
    };

    let detail = UiAccordionDetail {
        summary: format!(
            "Opportunistic haul prep within {:.1}m (strict fog & hazard gates)",
            snap.search_radius
        ),
        math_line: format!(
            "Pocket-fills {}/{} · Shrink preps {}/{}",
            snap.pocket_fills_completed,
            snap.pocket_fills_queued,
            snap.shrink_preps_completed,
            snap.shrink_preps_queued
        ),
        ceiling_line: format!(
            "Blocked: {} fog · {} hazard · {} full",
            snap.fog_blocked_candidates,
            snap.hazard_blocked_candidates,
            snap.capacity_blocked_candidates
        ),
        modifiers: Vec::new(),
        influences: vec![format!(
            "Custom slice rules: {} registered ({} triggered)",
            snap.custom_rules_registered, snap.custom_rules_triggered
        )],
    };

    let nodes = vec![
        UiNode::SourceCard {
            item_id: "common_sense:planner".into(),
            title: "Opportunistic AI".into(),
            source_slice: SLICE_ID.into(),
            accent_tag: tone,
            kind: UiSourceCardKind::PassiveAugment {
                badge: format!("{total_ops} OPS"),
                damaged_hp: None,
            },
            chips: vec![
                UiChip::new(format!("RAD {:.0}m", snap.search_radius), UiTone::Cyan),
                UiChip::new(fog_label, UiTone::Neutral),
                UiChip::new(safe_label, tone),
            ],
            detail: Some(detail),
        },
        UiNode::KeyValue {
            key: "Prep Ops".into(),
            value: format!(
                "{} pocket · {} shrink · {} rules",
                snap.pocket_fills_completed,
                snap.shrink_preps_completed,
                snap.custom_rules_triggered
            ),
        },
        UiNode::KeyValue {
            key: "Safety".into(),
            value: format!(
                "{} hazards · {} fog blk · {} haz blk",
                snap.active_hazard_tiles,
                snap.fog_blocked_candidates,
                snap.hazard_blocked_candidates
            ),
        },
    ];

    let panel = UiPanel {
        panel_id: COMMON_SENSE_PANEL_ID.into(),
        owner_slice: SLICE_ID.into(),
        title: lib_i18n_contract::LocalizedText::key("common-sense.title").wire(),
        dock: UiDock::Right,
        order: 7,
        nodes,
    };
    RegisterUiPanelCmd::new(panel)
}
