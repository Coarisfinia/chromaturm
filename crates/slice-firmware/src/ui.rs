//! Pure stateless vertical UI projection for `slice-firmware`.
//!
//! Renders a compact, DRY `SIGNAL / FIRMWARE` HUD panel docked into `slice-ui-base`,
//! surfacing active wireless emitters, rogue firmware contagion, faceplate status,
//! firewall resistance, and friendly chrome overclock timers.

use lib_firmware_contract::FirmwareSummarySnapshot;
use lib_ui_contract::{
    RegisterUiPanelCmd, UiAccordionDetail, UiChip, UiDock, UiNode, UiPanel, UiSourceCardKind,
    UiTone,
};

use crate::SLICE_ID;

pub const FIRMWARE_PANEL_ID: &str = "signal-firmware";

/// Pure stateless projection of [`FirmwareSummarySnapshot`] into a docked [`UiPanel`].
pub fn project_firmware_panel(snap: &FirmwareSummarySnapshot) -> RegisterUiPanelCmd {
    let mut nodes = Vec::new();

    if let Some(inf) = snap.focused_infection {
        let strain_chip = UiChip::new(inf.strain.badge_label(), UiTone::Danger);
        let glitch_chip = UiChip::new(format!("{} GLITCH", inf.glitch_count), UiTone::Amber);

        let detail = UiAccordionDetail {
            summary: format!(
                "{} active · faceplate pop-up corruption",
                inf.strain.display_name()
            ),
            math_line: format!(
                "Stab {:.1} · BW {:.1} · Repeater {}",
                inf.strain.stability_penalty(),
                inf.strain.bandwidth_penalty(),
                if inf.strain.is_repeater_capable() {
                    "ON"
                } else {
                    "OFF"
                }
            ),
            ceiling_line: format!(
                "Firewall {}% · Sev {}",
                snap.focused_firewall_score, inf.severity
            ),
            modifiers: Vec::new(),
            influences: vec!["Patch with high-Bandwidth Netrunner to clear & immunize".into()],
        };

        nodes.push(UiNode::SourceCard {
            item_id: "firmware:focused_infection".into(),
            title: inf.strain.display_name().into(),
            source_slice: SLICE_ID.into(),
            accent_tag: UiTone::Danger,
            kind: UiSourceCardKind::PassiveAugment {
                badge: "INFECTED".into(),
                damaged_hp: None,
            },
            chips: vec![strain_chip, glitch_chip],
            detail: Some(detail),
        });
    }
    if let Some(oc) = snap.focused_overclock {
        let tempo_chip = UiChip::new(format!("+{:.1} TMP", oc.tempo_bonus), UiTone::Cyan);
        let stab_chip = UiChip::new(format!("-{:.1} STB", oc.stability_cost), UiTone::Amber);

        let detail = UiAccordionDetail {
            summary: "Friendly Netrunner chrome overclock active".into(),
            math_line: format!(
                "+{:.1} Tempo · -{:.1} Stability",
                oc.tempo_bonus, oc.stability_cost
            ),
            ceiling_line: format!(
                "Expires tick {} · Firewall {}%",
                oc.expires_tick, snap.focused_firewall_score
            ),
            modifiers: Vec::new(),
            influences: vec!["Modifiers clear automatically on expiry".into()],
        };

        nodes.push(UiNode::SourceCard {
            item_id: "firmware:focused_overclock".into(),
            title: "Chrome Overclock".into(),
            source_slice: SLICE_ID.into(),
            accent_tag: UiTone::Cyan,
            kind: UiSourceCardKind::PassiveAugment {
                badge: "BOOST".into(),
                damaged_hp: None,
            },
            chips: vec![tempo_chip, stab_chip],
            detail: Some(detail),
        });
    }

    nodes.push(UiNode::KeyValue {
        key: "Firewall".into(),
        value: format!(
            "{}% · {} immune",
            snap.focused_firewall_score, snap.focused_immunity_count
        ),
    });

    nodes.push(UiNode::KeyValue {
        key: "Signal Net".into(),
        value: format!(
            "{} emit · {} inf · {} boost",
            snap.active_emitters, snap.infected_entities, snap.active_overclocks
        ),
    });

    let panel = UiPanel {
        panel_id: FIRMWARE_PANEL_ID.into(),
        owner_slice: SLICE_ID.into(),
        title: lib_i18n_contract::LocalizedText::key("firmware.title").wire(),
        dock: UiDock::Right,
        order: 10,
        nodes,
    };
    RegisterUiPanelCmd::new(panel)
}
