//! Stateless vertical UI projection for `slice-factions`.
//!
//! Uses DRY Approach B HUD primitives (`lib-ui-contract`) and `LocalizedText` (`lib-i18n-contract`)
//! with zero raw `Color32`, zero Unicode emojis, and concise wrap-safe labels.

use lib_factions_contract::{
    BountyCondition, BreakoutState, FactionsSummarySnapshot, RaidDoctrine, RescueQuestStatus,
};
use lib_i18n_contract::LocalizedText;
use lib_ui_contract::{
    RegisterUiPanelCmd, UiAccordionDetail, UiChip, UiDock, UiNode, UiPanel, UiSourceCardKind,
    UiTone,
};

use crate::SLICE_ID;

pub const FACTIONS_PANEL_ID: &str = "factions";

/// Projects live breakout, Public Bounty Board, active `"Rescue <Pawn>"` quests, and Megacorp/Faction
/// state into a compact vertical `FACTIONS` HUD panel.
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
        key: LocalizedText::key("factions.breakout_label").wire(),
        value: breakout_label,
    });

    let open_bounties = snap.open_bounties();
    nodes.push(UiNode::KeyValue {
        key: LocalizedText::key("factions.bounties_label").wire(),
        value: format!(
            "{} open · {} kiosks · {} raids",
            open_bounties.len(),
            snap.kiosks.len(),
            snap.total_raids_dispatched
        ),
    });

    // Active `"Rescue <Pawn>"` quests (points to Megacorp building, NOT exact room).
    let active_rescues = snap.active_rescue_quests();
    if !active_rescues.is_empty() {
        nodes.push(UiNode::KeyValue {
            key: LocalizedText::key("factions.rescue_label").wire(),
            value: format!("{} active", active_rescues.len()),
        });
        for quest in active_rescues.into_iter().take(2) {
            if quest.status != RescueQuestStatus::Active {
                continue;
            }
            let title = LocalizedText::key("factions.rescue_quest_title")
                .arg("pawn", &quest.pawn_display_name)
                .wire();
            let hint = LocalizedText::key("factions.rescue_building_hint")
                .arg("corp", &quest.megacorp_name)
                .wire();
            nodes.push(UiNode::SourceCard {
                item_id: format!("factions:rescue_{}", quest.quest_id.as_u64()),
                title,
                source_slice: SLICE_ID.into(),
                accent_tag: UiTone::Amber,
                kind: UiSourceCardKind::PassiveAugment {
                    badge: "RESCUE".into(),
                    damaged_hp: None,
                },
                chips: vec![UiChip::new(quest.megacorp_name.clone(), UiTone::Magenta)],
                detail: Some(UiAccordionDetail {
                    summary: hint,
                    math_line: format!("Pawn #{}", quest.target_pawn.to_u64()),
                    ceiling_line: "Exact room hidden until recon".into(),
                    modifiers: Vec::new(),
                    influences: Vec::new(),
                }),
            });
        }
    }

    // Top open bounties on the Public Bounty Board.
    for bounty in open_bounties.into_iter().take(2) {
        let tone = match bounty.condition {
            BountyCondition::Alive => UiTone::Amber,
            BountyCondition::Dead | BountyCondition::DeadOrAlive => UiTone::Danger,
        };
        let issuer_name = snap
            .faction(bounty.issuer_faction)
            .map_or("Faction", |f| f.name.as_str());
        let title = LocalizedText::key("factions.bounty_card_title")
            .arg("credits", bounty.amount_credits)
            .arg("condition", bounty.condition.label())
            .wire();
        nodes.push(UiNode::SourceCard {
            item_id: format!("factions:bounty_{}", bounty.id.as_u64()),
            title,
            source_slice: SLICE_ID.into(),
            accent_tag: tone,
            kind: UiSourceCardKind::PassiveAugment {
                badge: bounty.condition.label().into(),
                damaged_hp: None,
            },
            chips: vec![
                UiChip::new(issuer_name, UiTone::Cyan),
                UiChip::new(bounty.target_faceplate_id.clone(), UiTone::Magenta),
            ],
            detail: Some(UiAccordionDetail {
                summary: bounty.reason.clone(),
                math_line: format!("Target #{}", bounty.target_pawn.to_u64()),
                ceiling_line: "Highest-bounty doctrine wins".into(),
                modifiers: Vec::new(),
                influences: Vec::new(),
            }),
        });
    }

    for faction in snap.factions.iter().take(4) {
        let (badge, tone) = match faction.doctrine {
            RaidDoctrine::Peaceful => ("PEACEFUL", UiTone::Green),
            RaidDoctrine::NonLethalStunBonkLootCapture => ("ALIVE", UiTone::Amber),
            RaidDoctrine::LethalBladesFirearms => ("LETHAL", UiTone::Danger),
        };
        let mut chips = vec![
            UiChip::new(faction.kind.label(), UiTone::Cyan),
            UiChip::new(
                format!("{} cr", faction.highest_active_bounty_credits),
                tone,
            ),
        ];

        let base_info = faction
            .base_id
            .and_then(|bid| snap.base(bid))
            .map(|b| {
                chips.push(UiChip::new(b.hydration_state.label(), UiTone::Magenta));
                format!(
                    "Base #{} · {} · {} garrison · {} sup",
                    b.id.as_u64(),
                    b.hydration_state.label(),
                    b.garrison_ids.len(),
                    b.supplies
                )
            })
            .unwrap_or_else(|| "No persistent base registered".into());

        let summary = match faction.doctrine {
            RaidDoctrine::Peaceful => "Zero active bounties; ruin ecology remains active".into(),
            RaidDoctrine::NonLethalStunBonkLootCapture => {
                "Alive bounty active: less-lethal capture & kiosk haul".into()
            }
            RaidDoctrine::LethalBladesFirearms => {
                "Dead/DeadOrAlive bounty active: lethal hit squads".into()
            }
        };

        let detail = UiAccordionDetail {
            summary,
            math_line: base_info,
            ceiling_line: format!(
                "Bounties: {} · Active raids: {}",
                faction.active_bounty_count, faction.active_raid_count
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
        title: LocalizedText::key("factions.title").wire(),
        dock: UiDock::Right,
        order: 1,
        nodes,
    })
}
