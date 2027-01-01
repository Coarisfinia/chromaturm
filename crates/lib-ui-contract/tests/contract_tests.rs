//! Roundtrip & wire-bounds tests for `lib-ui-contract`.

use std::collections::BTreeSet;

use chromaturm_slice_sdk::{
    CodecError, ContractError, EntityId, SchemaTyped, SliceContractCommand, SliceContractEvent,
};
use lib_ui_contract::{
    RegisterUiPanelCmd, RemoveUiPanelCmd, SelectPawnCmd, ToggleExpandCmd, UiAccordionDetail,
    UiAction, UiChip, UiDock, UiFocusState, UiModifierDoc, UiNode, UiPanel, UiSourceCardKind,
    UiTone, UiTree, UiTreeUpdatedEvent,
};

fn sample_detail() -> UiAccordionDetail {
    UiAccordionDetail {
        summary: "Physical pace, reflexes, work & movement cadence.".into(),
        math_line: "Base 15.0 + Modifiers +17.0 = 32.0".into(),
        ceiling_line: "Ceiling 36.0 = Base 30 + Overclock +6.0 — 30+ ACTIVE".into(),
        modifiers: vec![UiModifierDoc {
            label: "Caffeine Tempo Jolt".into(),
            flat_delta: 4.0,
            max_delta: 0.0,
            remaining_ticks: Some(18),
            source_slice: "slice-coffee".into(),
        }],
        influences: vec![
            "Canned Synth-Coffee: +4 Tempo / -3 Stability (20 ticks)".into(),
            "Drives pawn work & movement cadence".into(),
        ],
    }
}

fn sample_panel() -> UiPanel {
    UiPanel {
        panel_id: "pawn-stats".into(),
        owner_slice: "slice-pawn-stats".into(),
        title: "PAWN STATS".into(),
        dock: UiDock::Right,
        order: 10,
        nodes: vec![
            UiNode::SectionHeader("CORE BASELINE (0-30+)".into()),
            UiNode::StatRow {
                item_id: "stat:slice_stat_baseline:tempo".into(),
                stat_id: 42,
                label: "Tempo".into(),
                value: 32.0,
                net_delta: 17.0,
                min: 0.0,
                base_max: 30.0,
                effective_max: 36.0,
                accent_tag: UiTone::Magenta,
                detail: Some(sample_detail()),
            },
            UiNode::SourceCard {
                item_id: "source:slice-coffee".into(),
                title: "Caffeinated".into(),
                source_slice: "slice-coffee".into(),
                accent_tag: UiTone::Amber,
                kind: UiSourceCardKind::TimedCondition {
                    remaining_ticks: 18,
                    max_ticks: 20,
                },
                chips: vec![
                    UiChip::new("+4 Tempo", UiTone::Green),
                    UiChip::new("-3 Stability", UiTone::Danger),
                ],
                detail: Some(sample_detail()),
            },
            UiNode::SourceCard {
                item_id: "source:slice-nanomesh".into(),
                title: "Nanomesh Active".into(),
                source_slice: "slice-nanomesh".into(),
                accent_tag: UiTone::Cyan,
                kind: UiSourceCardKind::PassiveAugment {
                    badge: "AUGMENT".into(),
                    damaged_hp: Some((22.0, 30.0)),
                },
                chips: vec![
                    UiChip::new("+5 Stability", UiTone::Green),
                    UiChip::new("-3 Bandwidth", UiTone::Danger),
                ],
                detail: None,
            },
            UiNode::KeyValue {
                key: "Focus".into(),
                value: "Pawn #2".into(),
            },
            UiNode::Badge {
                text: "30+ OVERCLOCK".into(),
                tone: UiTone::Magenta,
            },
            UiNode::Button {
                label: "Toggle Tempo".into(),
                action: UiAction::ToggleExpand("stat:slice_stat_baseline:tempo".into()),
            },
        ],
    }
}

#[test]
fn ui_tree_and_focus_state_roundtrip() {
    let pawn = EntityId::new(4, 1);
    let mut expanded_ids = BTreeSet::new();
    expanded_ids.insert("stat:slice_stat_baseline:tempo".into());
    expanded_ids.insert("source:slice-coffee".into());

    let tree = UiTree {
        top_bar_title: "CHROMATURM // ENCLAVE HUD".into(),
        focus_label: String::new(),
        selected_pawn: Some(pawn),
        panels: vec![sample_panel()],
        expanded_ids: expanded_ids.clone(),
    };
    let encoded = tree.encode();
    let decoded = UiTree::decode(&encoded).expect("UiTree decodes cleanly");
    assert_eq!(decoded, tree);

    let focus = UiFocusState {
        selected_pawn: Some(pawn),
        expanded_ids,
    };
    let encoded_focus = focus.encode();
    let decoded_focus = UiFocusState::decode(&encoded_focus).expect("UiFocusState decodes");
    assert_eq!(decoded_focus, focus);
}

#[test]
fn contract_commands_and_events_roundtrip_and_reject_corrupt_bytes() {
    let pawn = EntityId::new(2, 1);

    let reg = RegisterUiPanelCmd::new(sample_panel());
    assert_eq!(
        reg.to_envelope().decode::<RegisterUiPanelCmd>().unwrap(),
        reg
    );

    let rem = RemoveUiPanelCmd::new("pawn-stats", "slice-pawn-stats");
    assert_eq!(rem.to_envelope().decode::<RemoveUiPanelCmd>().unwrap(), rem);

    let sel = SelectPawnCmd { pawn: Some(pawn) };
    assert_eq!(sel.to_envelope().decode::<SelectPawnCmd>().unwrap(), sel);

    let toggle = ToggleExpandCmd::new("stat:slice_stat_baseline:tempo");
    assert_eq!(
        toggle.to_envelope().decode::<ToggleExpandCmd>().unwrap(),
        toggle
    );
    assert_eq!(
        ToggleExpandCmd::decode_contract(&[0, 0, 0, 0]),
        Err(CodecError::InvalidValue("identifier must not be empty"))
    );

    let evt = UiTreeUpdatedEvent {
        tick: 7,
        panel_count: 1,
        selected_pawn: Some(pawn),
        expanded_count: 1,
    };
    assert_eq!(
        evt.to_envelope().decode::<UiTreeUpdatedEvent>().unwrap(),
        evt
    );

    let mut bad = toggle.to_envelope();
    bad.schema_hash ^= 1;
    assert!(matches!(
        bad.decode::<ToggleExpandCmd>(),
        Err(ContractError::SchemaMismatch { .. })
    ));
}
