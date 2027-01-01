//! Pure stateless vertical UI projection for `slice-disassembly`.
//!
//! Renders an Approach B `FIELD CRAFT` HUD panel docked into `slice-ui-base`,
//! showing the focused pawn's live derived Assembly/Disassembly skill breakdown
//! (`Tempo` + `Assembly XP` + Tool Implants + Hand/Finger Dexterity), recovery
//! rate, speed multiplier, and field salvage/assembly counts.

use lib_disassembly_contract::DisassemblySummarySnapshot;
use lib_ui_contract::{
    RegisterUiPanelCmd, UiAccordionDetail, UiChip, UiDock, UiNode, UiPanel, UiSourceCardKind,
    UiTone,
};

use crate::SLICE_ID;

pub const DISASSEMBLY_PANEL_ID: &str = "disassembly";

/// Pure stateless projection of [`DisassemblySummarySnapshot`] into a docked [`UiPanel`].
pub fn project_disassembly_panel(snap: &DisassemblySummarySnapshot) -> RegisterUiPanelCmd {
    let mut nodes = Vec::new();

    if let Some(info) = snap.focused_pawn {
        let recovery_pct = (info.recovery_rate * 100.0).round() as u32;
        let dex_pct = (info.dexterity_factor * 100.0).round() as u32;
        let tone = if info.dexterity_factor < 0.75 {
            UiTone::Amber
        } else if info.effective_skill >= 20.0 {
            UiTone::Cyan
        } else {
            UiTone::Green
        };

        let detail = UiAccordionDetail {
            summary: format!(
                "Derived Assembly Skill {:.1} (no bench required)",
                info.effective_skill
            ),
            math_line: format!(
                "Tempo +{:.1} · XP +{:.1} · Tools +{:.1} · Dex {}%",
                info.tempo_component, info.xp_component, info.tool_component, dex_pct
            ),
            ceiling_line: format!(
                "Hands {}/2 · Fingers {}/10 · Speed {:.2}x",
                info.intact_hands, info.intact_fingers, info.speed_multiplier
            ),
            modifiers: Vec::new(),
            influences: vec![format!(
                "Scrap recovery: {}% proportional across all constituent materials",
                recovery_pct
            )],
        };

        nodes.push(UiNode::SourceCard {
            item_id: "disassembly:derived_skill".into(),
            title: "Field Assembly Skill".into(),
            source_slice: SLICE_ID.into(),
            accent_tag: tone,
            kind: UiSourceCardKind::PassiveAugment {
                badge: format!("{:.1}", info.effective_skill),
                damaged_hp: None,
            },
            chips: vec![
                UiChip::new(format!("REC {}%", recovery_pct), tone),
                UiChip::new(format!("{:.2}x", info.speed_multiplier), UiTone::Neutral),
                UiChip::new(format!("DEX {}%", dex_pct), tone),
            ],
            detail: Some(detail),
        });
    }

    nodes.push(UiNode::KeyValue {
        key: "Field Ops".into(),
        value: format!(
            "{} disasm · {} asm · {:.1}kg scrap",
            snap.completed_disassemblies, snap.completed_assemblies, snap.total_scrap_spawned_kg
        ),
    });

    nodes.push(UiNode::KeyValue {
        key: "Recipes".into(),
        value: format!(
            "{} disasm · {} asm",
            snap.registered_disassembly_recipes, snap.registered_assembly_recipes
        ),
    });

    let panel = UiPanel {
        panel_id: DISASSEMBLY_PANEL_ID.into(),
        owner_slice: SLICE_ID.into(),
        title: lib_i18n_contract::LocalizedText::key("disassembly.title").wire(),
        dock: UiDock::Right,
        order: 6,
        nodes,
    };
    RegisterUiPanelCmd::new(panel)
}
