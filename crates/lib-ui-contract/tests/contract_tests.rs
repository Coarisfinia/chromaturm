//! Roundtrip & wire-bounds tests for `lib-ui-contract`.

use chromaturm_slice_sdk::{
    CodecError, ContractError, EntityId, SchemaTyped, SliceContractCommand, SliceContractEvent,
};
use lib_ui_contract::{
    CloseDocsPopoverCmd, OpenDocsPopoverCmd, RegisterUiPanelCmd, RemoveUiPanelCmd, SelectPawnCmd,
    UiAction, UiDock, UiFocusState, UiModifierDoc, UiNode, UiPanel, UiPopover, UiTone, UiTree,
    UiTreeUpdatedEvent,
};

fn sample_popover() -> UiPopover {
    UiPopover {
        topic_id: "stat:slice_stat_baseline:tempo".into(),
        title: "Tempo".into(),
        summary: "Physical pace, reflexes, work & movement cadence.".into(),
        value_line: "Effective: 32.0 (Base 15.0 + Modifiers +17.0)".into(),
        ceiling_line: "Ceiling: 36.0 (Base 30.0 + Overclock +6.0)".into(),
        modifiers: vec![UiModifierDoc {
            label: "caffeine_tempo_jolt".into(),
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
                stat_id: 42,
                label: "Tempo".into(),
                value: 32.0,
                min: 0.0,
                base_max: 30.0,
                effective_max: 36.0,
                help_topic_id: Some("stat:slice_stat_baseline:tempo".into()),
                accent_tag: UiTone::Amber,
            },
            UiNode::ModifierRow {
                label: "caffeine_tempo_jolt".into(),
                delta: 4.0,
                max_delta: 0.0,
                source_slice: "slice-coffee".into(),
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
                label: "Inspect".into(),
                action: UiAction::OpenPopover("stat:slice_stat_baseline:tempo".into()),
            },
        ],
    }
}

#[test]
fn ui_tree_and_focus_state_roundtrip() {
    let pawn = EntityId::new(4, 1);
    let tree = UiTree {
        top_bar_title: "CHROMATURM // ENCLAVE HUD".into(),
        selected_pawn: Some(pawn),
        panels: vec![sample_panel()],
        active_popover: Some(sample_popover()),
    };
    let encoded = tree.encode();
    let decoded = UiTree::decode(&encoded).expect("UiTree decodes cleanly");
    assert_eq!(decoded, tree);

    let focus = UiFocusState {
        selected_pawn: Some(pawn),
        open_popover_topic: Some("stat:slice_stat_baseline:tempo".into()),
    };
    let encoded_focus = focus.encode();
    let decoded_focus = UiFocusState::decode(&encoded_focus).expect("UiFocusState decodes");
    assert_eq!(decoded_focus, focus);
}

#[test]
fn contract_commands_and_events_roundtrip_and_reject_corrupt_bytes() {
    let pawn = EntityId::new(2, 1);

    let reg = RegisterUiPanelCmd::new(sample_panel()).with_popovers(vec![sample_popover()]);
    assert_eq!(
        reg.to_envelope().decode::<RegisterUiPanelCmd>().unwrap(),
        reg
    );

    let rem = RemoveUiPanelCmd::new("pawn-stats", "slice-pawn-stats");
    assert_eq!(rem.to_envelope().decode::<RemoveUiPanelCmd>().unwrap(), rem);

    let sel = SelectPawnCmd { pawn: Some(pawn) };
    assert_eq!(sel.to_envelope().decode::<SelectPawnCmd>().unwrap(), sel);

    let open = OpenDocsPopoverCmd::new("stat:slice_stat_baseline:tempo");
    assert_eq!(
        open.to_envelope().decode::<OpenDocsPopoverCmd>().unwrap(),
        open
    );

    let close = CloseDocsPopoverCmd;
    assert_eq!(
        close.to_envelope().decode::<CloseDocsPopoverCmd>().unwrap(),
        close
    );
    assert_eq!(
        CloseDocsPopoverCmd::decode_contract(&[1]),
        Err(CodecError::TrailingBytes)
    );

    let evt = UiTreeUpdatedEvent {
        tick: 7,
        panel_count: 1,
        selected_pawn: Some(pawn),
        active_popover_topic: Some("stat:slice_stat_baseline:tempo".into()),
    };
    assert_eq!(
        evt.to_envelope().decode::<UiTreeUpdatedEvent>().unwrap(),
        evt
    );

    let mut bad = open.to_envelope();
    bad.schema_hash ^= 1;
    assert!(matches!(
        bad.decode::<OpenDocsPopoverCmd>(),
        Err(ContractError::SchemaMismatch { .. })
    ));
}
