//! Pure stateless vertical UI projection for `slice-vending`.
//!
//! Renders a compact, DRY `VENDING` HUD panel docked into `slice-ui-base`,
//! surfacing Ancient vs Living Megacorp vending state, dead-ledger credit sink,
//! and exact live Hack & Field Disassembly probability previews.

use lib_ui_contract::{
    RegisterUiPanelCmd, UiAccordionDetail, UiChip, UiDock, UiNode, UiPanel, UiSourceCardKind,
    UiTone,
};
use lib_vending_contract::{LockState, VendingMachineKind, VendingSummarySnapshot};

use crate::SLICE_ID;

pub const VENDING_PANEL_ID: &str = "vending";

/// Pure stateless projection of [`VendingSummarySnapshot`] into a docked [`UiPanel`].
pub fn project_vending_panel(snap: &VendingSummarySnapshot) -> RegisterUiPanelCmd {
    let mut nodes = Vec::new();

    if let Some(kind) = snap.focused_machine_kind {
        let tone = match (kind, snap.focused_lock_state) {
            (_, LockState::Permanent) => UiTone::Danger,
            (_, LockState::Timed { .. }) => UiTone::Amber,
            (VendingMachineKind::Ancient, LockState::Unlocked) => UiTone::Amber,
            (VendingMachineKind::LivingMegacorp, LockState::Unlocked) => UiTone::Cyan,
        };

        let title = if snap.focused_machine_label.is_empty() {
            "Vending Unit".to_string()
        } else {
            snap.focused_machine_label.clone()
        };

        let buy_chip = if snap.focused_allow_buying {
            UiChip::new("BUY ON", UiTone::Green)
        } else {
            UiChip::new("BUY OFF", UiTone::Amber)
        };
        let stock_chip = UiChip::new(
            format!(
                "{} STK ({} FREE)",
                snap.focused_stock_count, snap.focused_free_stock_count
            ),
            UiTone::Neutral,
        );

        let hack_line = snap.focused_hack_preview.map_or_else(
            || "Hack preview unavailable".to_string(),
            |h| {
                format!(
                    "Hack: Full {}% · Part {}% · Fail {}% · Crit {}%",
                    h.full_success_pct, h.partial_success_pct, h.fail_pct, h.crit_fail_pct
                )
            },
        );
        let disasm_line = snap.focused_disassembly_preview.map_or_else(
            || "Disasm preview unavailable".to_string(),
            |d| {
                format!(
                    "Disasm: Blow {}% · Burn {}% · Free {}% · {:.1}kg",
                    d.blow_up_pct, d.burn_items_pct, d.free_items_pct, d.scrap_kg
                )
            },
        );

        let retal_line = match (
            snap.focused_hack_preview,
            snap.focused_disassembly_preview,
            kind,
        ) {
            (Some(h), Some(d), VendingMachineKind::LivingMegacorp) => format!(
                "Corp retaliation: Hack {}% · Disasm {}% (restock off if tampered)",
                h.retaliation_pct, d.retaliation_pct
            ),
            _ => format!(
                "Dead-corp ledger sink: {} cr lost · zero corp retaliation",
                snap.dead_ledger_credits_lost
            ),
        };

        let detail = UiAccordionDetail {
            summary: format!(
                "{} unit · restock {}",
                kind.badge_label(),
                if snap.focused_restocking_disabled {
                    "disabled"
                } else {
                    "active"
                }
            ),
            math_line: hack_line,
            ceiling_line: disasm_line,
            modifiers: Vec::new(),
            influences: vec![retal_line],
        };

        nodes.push(UiNode::SourceCard {
            item_id: "vending:focused_machine".into(),
            title,
            source_slice: SLICE_ID.into(),
            accent_tag: tone,
            kind: UiSourceCardKind::PassiveAugment {
                badge: kind.badge_label().into(),
                damaged_hp: None,
            },
            chips: vec![buy_chip, stock_chip],
            detail: Some(detail),
        });
    }

    if let Some(d) = snap.focused_disassembly_preview {
        nodes.push(UiNode::KeyValue {
            key: "Disasm Odds".into(),
            value: format!(
                "Blow {}% · Burn {}% · Free {}% · {:.1}kg",
                d.blow_up_pct, d.burn_items_pct, d.free_items_pct, d.scrap_kg
            ),
        });
    }

    nodes.push(UiNode::KeyValue {
        key: "Units".into(),
        value: format!(
            "{} ancient · {} corp · {} cr lost",
            snap.ancient_count, snap.living_count, snap.dead_ledger_credits_lost
        ),
    });

    let panel = UiPanel {
        panel_id: VENDING_PANEL_ID.into(),
        owner_slice: SLICE_ID.into(),
        title: lib_i18n_contract::LocalizedText::key("vending.title").wire(),
        dock: UiDock::Right,
        order: 9,
        nodes,
    };
    RegisterUiPanelCmd::new(panel)
}
