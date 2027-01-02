//! Stateless vertical UI projection for `slice-story`.
//!
//! Enforces **Zero Exposition** in Act 1 (only cryptic `ORIGIN // [REDACTED]` serial telemetry
//! until the player organically breaches a Megacorp basement and uncovers Fabrication Vats).
//! Strictly uses `LocalizedText` (`lib-i18n-contract`) and `lib-ui-contract` semantic tokens.

use lib_i18n_contract::LocalizedText;
use lib_story_contract::{StoryAct, StoryResolution, StorySummarySnapshot};
use lib_ui_contract::{
    RegisterUiPanelCmd, UiAccordionDetail, UiChip, UiDock, UiNode, UiPanel, UiSourceCardKind,
    UiTone,
};

use crate::SLICE_ID;

pub const STORY_PANEL_ID: &str = "story";

/// Projects live overarching story & city ecology telemetry into a compact right-docked panel.
pub fn project_story_panel(snap: &StorySummarySnapshot) -> RegisterUiPanelCmd {
    let mut nodes = Vec::new();

    let act_value = match snap.act {
        StoryAct::Act1BlankSerial => LocalizedText::key("story.act_blank_serial").wire(),
        StoryAct::Act2BasementRevelation => LocalizedText::key("story.act_basement").wire(),
        StoryAct::Act3RecallProtocol => LocalizedText::key("story.act_recall").wire(),
        StoryAct::Resolved => resolution_localized_label(snap),
    };
    nodes.push(UiNode::KeyValue {
        key: LocalizedText::key("story.act_label").wire(),
        value: act_value,
    });

    // Zero exposition in Act 1: do not reveal Megacorp basement vats or ecology before discovery.
    if snap.act != StoryAct::Act1BlankSerial {
        // Recall Protocol / Broadcast Spire status
        let recall_val = if snap.root_patch_transmitted {
            LocalizedText::key("story.recall_broken").wire()
        } else if snap.recall.fired {
            LocalizedText::key("story.recall_fired")
                .arg("affected", snap.recall.affected_pawn_count)
                .arg("spared", snap.recall.spared_open_faceplate_count)
                .wire()
        } else if snap.recall.armed {
            LocalizedText::key("story.recall_armed")
                .arg("tick", snap.recall.deadline_tick)
                .wire()
        } else {
            LocalizedText::key("story.act_basement").wire()
        };
        nodes.push(UiNode::KeyValue {
            key: LocalizedText::key("story.recall_label").wire(),
            value: recall_val,
        });

        // Fabrication Vats & Root Keys
        let vats_val = LocalizedText::key("story.vats_summary")
            .arg("corp", snap.active_megacorp_vat_count() as u32)
            .arg("player", snap.active_player_vat_count() as u32)
            .arg("keys", snap.root_keys_extracted)
            .wire();
        nodes.push(UiNode::KeyValue {
            key: LocalizedText::key("story.vats_label").wire(),
            value: vats_val,
        });

        // City Ecology telemetry
        let eco_val = LocalizedText::key("story.ecology_summary")
            .arg("fabricated", snap.total_fabricated)
            .arg("deserters", snap.total_deserters)
            .arg("wars", snap.total_proxy_wars)
            .wire();
        nodes.push(UiNode::KeyValue {
            key: LocalizedText::key("story.ecology_label").wire(),
            value: eco_val,
        });

        // Yield telemetry card discovered in breached Megacorp basement
        nodes.push(UiNode::SourceCard {
            item_id: "story:vat_yield_telemetry".into(),
            title: LocalizedText::key("story.yield_title").wire(),
            source_slice: SLICE_ID.into(),
            accent_tag: if snap.root_patch_transmitted {
                UiTone::Green
            } else {
                UiTone::Amber
            },
            kind: UiSourceCardKind::PassiveAugment {
                badge: "67/33".into(),
                damaged_hp: None,
            },
            chips: vec![UiChip::new(
                LocalizedText::key("story.world_chip")
                    .arg("gen", snap.world_generation_index)
                    .wire(),
                UiTone::Cyan,
            )],
            detail: Some(UiAccordionDetail {
                summary: LocalizedText::key("story.yield_summary").wire(),
                math_line: LocalizedText::key("story.yield_math")
                    .arg("fabricated", snap.total_fabricated)
                    .arg("deserters", snap.total_deserters)
                    .wire(),
                ceiling_line: LocalizedText::key("story.yield_ceiling")
                    .arg("wars", snap.total_proxy_wars)
                    .arg("burned", snap.total_excess_burned)
                    .wire(),
                modifiers: Vec::new(),
                influences: Vec::new(),
            }),
        });
    }

    // Hijacked Sky-Liner status (visible whenever a shuttle is hijacked)
    if let Some(shuttle) = snap
        .shuttles
        .iter()
        .find(|s| s.hijacked_by.is_some() && !s.launched)
    {
        let exodus_val = LocalizedText::key("story.exodus_ready")
            .arg("boarded", shuttle.boarded_count)
            .wire();
        nodes.push(UiNode::KeyValue {
            key: LocalizedText::key("story.exodus_label").wire(),
            value: exodus_val,
        });
    }

    RegisterUiPanelCmd::new(UiPanel {
        panel_id: STORY_PANEL_ID.into(),
        owner_slice: SLICE_ID.into(),
        title: LocalizedText::key("story.title").wire(),
        dock: UiDock::Right,
        order: 2,
        nodes,
    })
}

fn resolution_localized_label(snap: &StorySummarySnapshot) -> String {
    match snap.resolution {
        StoryResolution::LiberationUsurpation => LocalizedText::key("story.res_liberation").wire(),
        StoryResolution::ScorchedEarth => LocalizedText::key("story.res_scorched").wire(),
        StoryResolution::ExodusDifferentCity => LocalizedText::key("story.res_exodus_city")
            .arg("gen", snap.world_generation_index)
            .wire(),
        StoryResolution::ExodusDifferentPlanet => LocalizedText::key("story.res_exodus_planet")
            .arg("gen", snap.world_generation_index)
            .wire(),
        StoryResolution::None => LocalizedText::key("story.act_resolved").wire(),
    }
}
