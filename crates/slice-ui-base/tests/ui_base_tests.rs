//! Headless integration tests for `slice-ui-base`.

use chromaturm_core::{
    CoreCommand, CoreEvent, EventTopic, RawTypedStore, Simulation, SimulationConfig, Slice,
    SliceError, Snapshot, SpawnEntityCmd, TickOutput, Transform, TypedStore, WorldQuery,
};
use lib_ui_contract::{
    RegisterUiPanelCmd, RemoveUiPanelCmd, ToggleExpandCmd, UI_FOCUS_KEY, UI_TREE_KEY,
    UiAccordionDetail, UiDock, UiNode, UiPanel, UiTone,
};
use slice_ui_base::UiBaseSlice;

fn test_panel(panel_id: &str, owner: &str, dock: UiDock, order: i32, item_id: &str) -> UiPanel {
    UiPanel {
        panel_id: panel_id.into(),
        owner_slice: owner.into(),
        title: panel_id.to_uppercase(),
        dock,
        order,
        nodes: vec![
            UiNode::SectionHeader("HEADER".into()),
            UiNode::StatRow {
                item_id: item_id.into(),
                stat_id: 1,
                label: "Tempo".into(),
                value: 15.0,
                net_delta: 0.0,
                min: 0.0,
                base_max: 30.0,
                effective_max: 30.0,
                accent_tag: UiTone::Amber,
                detail: Some(UiAccordionDetail {
                    summary: "Summary text".into(),
                    math_line: "Base 15.0 = 15.0".into(),
                    ceiling_line: "Ceiling 30.0".into(),
                    modifiers: Vec::new(),
                    influences: vec!["Influence A".into()],
                }),
            },
        ],
    }
}

#[derive(Debug)]
struct DummyFeatureSlice;

impl Slice for DummyFeatureSlice {
    fn id(&self) -> &'static str {
        "slice-alpha"
    }

    fn subscriptions(&self) -> &[EventTopic] {
        &[]
    }

    fn on_tick(
        &mut self,
        _tick: u64,
        _events: &[CoreEvent],
        _query: &dyn WorldQuery,
        _store: &mut dyn RawTypedStore,
    ) -> TickOutput {
        TickOutput::new()
    }

    fn save(&self) -> Result<Snapshot, SliceError> {
        Ok(Snapshot::new(1, Vec::new()))
    }

    fn load(&mut self, _snapshot: Snapshot) -> Result<(), SliceError> {
        Ok(())
    }
}

#[test]
fn panel_registration_ordering_accordion_toggle_and_removal() {
    let mut sim = Simulation::new(SimulationConfig::default());
    sim.mount_slice(Box::new(UiBaseSlice::new())).unwrap();

    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "core:actor_pawn".into(),
        transform: Transform::from_xyz(1.0, 1.0, 1.0),
        mesh: None,
    }));
    sim.sim_tick();
    let pawn = sim.entity_ids()[0];

    sim.dispatch_contract_command(&RegisterUiPanelCmd::new(test_panel(
        "beta",
        "slice-beta",
        UiDock::Right,
        20,
        "stat:beta",
    )));
    sim.dispatch_contract_command(&RegisterUiPanelCmd::new(test_panel(
        "alpha",
        "slice-alpha",
        UiDock::Right,
        10,
        "stat:tempo",
    )));
    sim.dispatch_contract_command(&RegisterUiPanelCmd::new(test_panel(
        "left-nav",
        "slice-alpha",
        UiDock::Left,
        5,
        "stat:nav",
    )));
    sim.sim_tick();

    let tree = sim
        .store()
        .get(UI_TREE_KEY)
        .unwrap()
        .expect("UiTree published");
    assert_eq!(tree.selected_pawn, Some(pawn));
    let ordered_ids: Vec<&str> = tree.panels.iter().map(|p| p.panel_id.as_str()).collect();
    assert_eq!(ordered_ids, vec!["left-nav", "alpha", "beta"]);
    assert!(tree.expanded_ids.is_empty());

    // Toggle ON -> item_id added to expanded_ids.
    sim.dispatch_contract_command(&ToggleExpandCmd::new("stat:tempo"));
    sim.sim_tick();
    let tree = sim.store().get(UI_TREE_KEY).unwrap().unwrap();
    assert!(tree.expanded_ids.contains("stat:tempo"));

    // Toggle same item again -> collapses cleanly!
    sim.dispatch_contract_command(&ToggleExpandCmd::new("stat:tempo"));
    sim.sim_tick();
    let tree = sim.store().get(UI_TREE_KEY).unwrap().unwrap();
    assert!(!tree.expanded_ids.contains("stat:tempo"));

    sim.dispatch_contract_command(&RemoveUiPanelCmd::new("beta", "slice-beta"));
    sim.sim_tick();
    let tree = sim.store().get(UI_TREE_KEY).unwrap().unwrap();
    assert_eq!(tree.panels.len(), 2);
}

#[test]
fn unmount_event_strips_owned_panels_and_expanded_ids_and_save_load() {
    let mut sim = Simulation::new(SimulationConfig::default());
    sim.mount_slice(Box::new(UiBaseSlice::new())).unwrap();
    sim.mount_slice(Box::new(DummyFeatureSlice)).unwrap();

    let reg = RegisterUiPanelCmd::new(test_panel(
        "p1",
        "slice-alpha",
        UiDock::Right,
        1,
        "stat:alpha_tempo",
    ));
    sim.dispatch_contract_command(&reg);
    sim.dispatch_contract_command(&ToggleExpandCmd::new("stat:alpha_tempo"));
    sim.sim_tick();

    let tree = sim.store().get(UI_TREE_KEY).unwrap().unwrap();
    assert_eq!(tree.panels.len(), 1);
    assert!(tree.expanded_ids.contains("stat:alpha_tempo"));

    // Unmount & remount `slice-ui-base` -> verifies lossless save()/load() snapshot!
    sim.queue_unmount_slice("slice-ui-base");
    sim.sim_tick();
    sim.queue_mount_slice(Box::new(UiBaseSlice::new()));
    sim.sim_tick();
    let restored_tree = sim.store().get(UI_TREE_KEY).unwrap().unwrap();
    assert_eq!(restored_tree.panels.len(), 1);
    assert!(restored_tree.expanded_ids.contains("stat:alpha_tempo"));

    // Unmount `slice-alpha` -> Core emits SliceUnmounted -> UiBaseSlice strips panels & expanded_ids!
    sim.queue_unmount_slice("slice-alpha");
    sim.sim_tick();
    let tree_after = sim.store().get(UI_TREE_KEY).unwrap().unwrap();
    assert!(tree_after.panels.is_empty());
    assert!(tree_after.expanded_ids.is_empty());
}

#[test]
fn remove_ui_panel_clears_orphaned_expanded_ids_so_reregister_stays_collapsed() {
    let mut sim = Simulation::new(SimulationConfig::default());
    sim.mount_slice(Box::new(UiBaseSlice::new())).unwrap();

    let reg = RegisterUiPanelCmd::new(test_panel(
        "p1",
        "slice-alpha",
        UiDock::Right,
        1,
        "stat:alpha_tempo",
    ));
    sim.dispatch_contract_command(&reg);
    sim.dispatch_contract_command(&ToggleExpandCmd::new("stat:alpha_tempo"));
    sim.sim_tick();
    assert!(
        sim.store()
            .get(UI_FOCUS_KEY)
            .unwrap()
            .unwrap()
            .expanded_ids
            .contains("stat:alpha_tempo")
    );

    // Removing the panel must clear expanded_ids belonging to that panel.
    sim.dispatch_contract_command(&RemoveUiPanelCmd::new("p1", "slice-alpha"));
    sim.sim_tick();
    let tree = sim.store().get(UI_TREE_KEY).unwrap().unwrap();
    let focus = sim.store().get(UI_FOCUS_KEY).unwrap().unwrap();
    assert!(tree.panels.is_empty());
    assert!(tree.expanded_ids.is_empty());
    assert!(focus.expanded_ids.is_empty());

    // Re-registering the panel must NOT unexpectedly re-expand the previously cleared item.
    sim.dispatch_contract_command(&reg);
    sim.sim_tick();
    let tree_after = sim.store().get(UI_TREE_KEY).unwrap().unwrap();
    assert_eq!(tree_after.panels.len(), 1);
    assert!(tree_after.expanded_ids.is_empty());
}

#[test]
fn restored_v2_tree_is_rebuilt_from_authoritative_state() {
    let mut sim = Simulation::new(Default::default());
    sim.mount_slice(Box::new(UiBaseSlice::with_title("Legacy enclave")))
        .unwrap();
    let mut old = UI_TREE_KEY.to_header();
    old.schema_hash = chromaturm_slice_sdk::fnv1a_64_str("chromaturm:lib_ui_contract/ui_tree:v2");
    // Empty v2 title, absent focus, no panels, no expansions.
    sim.store_mut().set_raw(&old, vec![0; 13]).unwrap();
    let save = sim.capture_save_snapshot().encode();
    sim.restore_save_bytes(&save).unwrap();
    sim.sim_tick();
    assert_eq!(
        sim.store().get(UI_TREE_KEY).unwrap().unwrap().top_bar_title,
        "Legacy enclave"
    );
}
