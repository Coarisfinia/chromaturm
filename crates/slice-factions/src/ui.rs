//! Stateless vertical UI projection for `slice-factions`.
//!
//! Uses DRY Approach B HUD primitives (`lib-ui-contract`) with zero raw `Color32`,
//! zero Unicode emojis, and concise wrap-safe labels.

use lib_factions_contract::{BreakoutState, FactionsSummarySnapshot, RaidDoctrine};
use lib_ui_contract::{
    RegisterUiPanelCmd, UiAccordionDetail, UiChip, UiDock, UiNode, UiPanel, UiSourceCardKind,
    UiTone,
};

use crate::SLICE_ID;

pub const FACTIONS_PANEL_ID: &str = "factions";

/// Projects live breakout, faction reputation, raid doctrine, and base hydration state
/// into a compact vertical `FACTIONS` HUD panel.
pub fn project_factions_panel(snap: &FactionsSummarySnapshot) -> RegisterUiPanelCmd {
    let mut nodes = Vec::new();
    let breakout_label = match snap.breakout_state {
        BreakoutState::Captive => format!(
            "CAPTIVE · Blade {}/{}",
            snap.elbow_blade_durability, snap.elbow_blade_max_durability
        ),
        BreakoutState::Free => format!(
            "FREE · Blade {}/{}",
            snap.elbow_blade_durability, snap.elbow_blade_max_durability
        ),
    };
    nodes.push(UiNode::KeyValue {
        key: "Breakout".into(),
        value: breakout_label,
    });
    nodes.push(UiNode::KeyValue {
        key: "Sim Tiers".into(),
        value: format!(
            "{} full · {} abstract · {} raids",
            snap.full_fidelity_npc_count, snap.abstract_npc_count, snap.total_raids_dispatched
        ),
    });

    for faction in snap.factions.iter().take(4) {
        let (badge, tone) = match faction.doctrine {
            RaidDoctrine::Peaceful => ("PEACEFUL", UiTone::Green),
            RaidDoctrine::NonLethalStunBonkLootCapture => ("NON-LETHAL", UiTone::Amber),
            RaidDoctrine::LethalBladesFirearms => ("LETHAL", UiTone::Danger),
        };
        let mut chips = vec![
            UiChip::new(faction.kind.label(), UiTone::Cyan),
            UiChip::new(format!("OP {}", faction.opinion), tone),
        ];

        let base_info = faction
            .base_id
            .and_then(|bid| snap.base(bid))
            .map(|b| {
                chips.push(UiChip::new(b.hydration_state.label(), UiTone::Magenta));
                format!(
                    "Base #{} · {} · {} garrison · {} sup · {} morale",
                    b.id.as_u64(),
                    b.hydration_state.label(),
                    b.garrison_ids.len(),
                    b.supplies,
                    b.morale
                )
            })
            .unwrap_or_else(|| "No persistent base registered".into());

        let summary = match faction.doctrine {
            RaidDoctrine::Peaceful => "Non-hostile; ruin ecology raids remain active".into(),
            RaidDoctrine::NonLethalStunBonkLootCapture => {
                "Tier 1 raid doctrine: stun, bonk, loot and capture only".into()
            }
            RaidDoctrine::LethalBladesFirearms => {
                "Tier 2 raid doctrine: lethal blades and firearms escalation".into()
            }
        };

        let detail = UiAccordionDetail {
            summary,
            math_line: base_info,
            ceiling_line: format!(
                "Active raids: {} · Async ticks: {}",
                faction.active_raid_count, snap.abstract_async_ticks
            ),
            modifiers: Vec::new(),
            influences: Vec::new(),
        };

        nodes.push(UiNode::SourceCard {
            item_id: format!("factions:faction_{}", faction.id.as_u64()),
            title: faction.name.clone(),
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
        panel_id: FACTIONS_PANEL_ID.into(),
        owner_slice: SLICE_ID.into(),
        title: lib_i18n_contract::LocalizedText::key("factions.title").wire(),
        dock: UiDock::Right,
        order: 1,
        nodes,
    })
}
