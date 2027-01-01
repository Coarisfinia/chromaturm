//! Pure stateless vertical UI projection for `slice-provenance`.
//!
//! Renders an Approach B `PROVENANCE` HUD panel docked on the right side displaying
//! the focused entity's persistent cyberpunk name, clickable inline accordion with
//! its recent "Ship of Theseus" provenance chronicle lines, and active field jury-rigs.

use lib_provenance_contract::ProvenanceSummarySnapshot;
use lib_ui_contract::{
    RegisterUiPanelCmd, UiAccordionDetail, UiChip, UiDock, UiNode, UiPanel, UiSourceCardKind,
    UiTone,
};

use crate::SLICE_ID;

pub const PROVENANCE_PANEL_ID: &str = "provenance";

/// Pure stateless projection of [`ProvenanceSummarySnapshot`] into a docked [`UiPanel`].
pub fn project_provenance_panel(snap: &ProvenanceSummarySnapshot) -> RegisterUiPanelCmd {
    let rig_count = snap.focused_jury_rigs.len();
    let total_stab: f32 = snap
        .focused_jury_rigs
        .iter()
        .map(|r| r.stability_penalty)
        .sum();
    let tone = if rig_count > 0 {
        UiTone::Amber
    } else if !snap.focused_recent_lines.is_empty() {
        UiTone::Cyan
    } else {
        UiTone::Green
    };

    let title = if snap.focused_name.is_empty() {
        "Unregistered Entity".to_string()
    } else {
        snap.focused_name.clone()
    };

    let badge = if rig_count > 0 {
        format!("{rig_count} RIG")
    } else {
        format!("{} LOG", snap.focused_recent_lines.len())
    };

    let ceiling_line = if rig_count > 0 {
        let sockets: Vec<&str> = snap
            .focused_jury_rigs
            .iter()
            .map(|r| r.part.display_name())
            .collect();
        format!(
            "Jury-rigged: {} ({total_stab:.1} Stability)",
            sockets.join(", ")
        )
    } else {
        "No field jury-rigged sockets on focused runner".to_string()
    };

    let influences = if snap.focused_recent_lines.is_empty() {
        vec!["No provenance entries recorded yet".to_string()]
    } else {
        snap.focused_recent_lines.clone()
    };

    let detail = UiAccordionDetail {
        summary: "Persistent entity lineage & field salvage record (survives despawn)".into(),
        math_line: format!(
            "Named {} · Tracked {} · {} total logs",
            snap.named_entities, snap.tracked_lineages, snap.total_history_entries
        ),
        ceiling_line,
        modifiers: Vec::new(),
        influences,
    };

    let latest_line = snap
        .focused_recent_lines
        .first()
        .cloned()
        .unwrap_or_else(|| "None recorded".to_string());

    let rig_summary = if rig_count > 0 {
        format!("{rig_count} active ({total_stab:.1} Stab)")
    } else {
        format!(
            "{} colony · {} blocked",
            snap.active_jury_rigs, snap.rejected_jury_rigs
        )
    };

    let nodes = vec![
        UiNode::SourceCard {
            item_id: "provenance:focused_lineage".into(),
            title,
            source_slice: SLICE_ID.into(),
            accent_tag: tone,
            kind: UiSourceCardKind::PassiveAugment {
                badge,
                damaged_hp: None,
            },
            chips: vec![
                UiChip::new(format!("{} NAMED", snap.named_entities), UiTone::Cyan),
                UiChip::new(format!("{} RIGS", snap.active_jury_rigs), tone),
            ],
            detail: Some(detail),
        },
        UiNode::KeyValue {
            key: "Latest".into(),
            value: latest_line,
        },
        UiNode::KeyValue {
            key: "Jury-Rigs".into(),
            value: rig_summary,
        },
    ];

    let panel = UiPanel {
        panel_id: PROVENANCE_PANEL_ID.into(),
        owner_slice: SLICE_ID.into(),
        title: lib_i18n_contract::LocalizedText::key("provenance.title").wire(),
        dock: UiDock::Right,
        order: 8,
        nodes,
    };
    RegisterUiPanelCmd::new(panel)
}
