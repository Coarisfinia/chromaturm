//! Headless integration tests for `slice-ui-base`.

use chromaturm_core::{
    CoreCommand, CoreEvent, EventTopic, RawTypedStore, Simulation, SimulationConfig, Slice,
    SliceError, Snapshot, SpawnEntityCmd, TickOutput, Transform, TypedStore, WorldQuery,
};
use lib_ui_contract::{
    CloseDocsPopoverCmd, OpenDocsPopoverCmd, RegisterUiPanelCmd, RemoveUiPanelCmd, UI_FOCUS_KEY,
    UI_TREE_KEY, UiDock, UiNode, UiPanel, UiPopover,
};
use slice_ui_base::UiBaseSlice;

fn test_panel(panel_id: &str, owner: &str, dock: UiDock, order: i32) -> UiPanel {
    UiPanel {
        panel_id: panel_id.into(),
        owner_slice: owner.into(),
        title: panel_id.to_uppercase(),
        dock,
        order,
        nodes: vec![UiNode::SectionHeader("HEADER".into())],
    }
}

fn test_popover(topic_id: &str, title: &str) -> UiPopover {
    UiPopover {
        topic_id: topic_id.into(),
        title: title.into(),
        summary: "Summary text".into(),
        value_line: "15.0 / 30.0".into(),
        ceiling_line: "Base 30.0".into(),
        modifiers: Vec::new(),
        influences: vec!["Influence A".into()],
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
fn panel_registration_ordering_popover_open_close_and_removal() {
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
    )));
    sim.dispatch_contract_command(
        &RegisterUiPanelCmd::new(test_panel("alpha", "slice-alpha", UiDock::Right, 10))
            .with_popovers(vec![test_popover("stat:tempo", "Tempo")]),
    );
    sim.dispatch_contract_command(&RegisterUiPanelCmd::new(test_panel(
        "left-nav",
        "slice-alpha",
        UiDock::Left,
        5,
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
    assert!(tree.active_popover.is_none());

    sim.dispatch_contract_command(&OpenDocsPopoverCmd::new("stat:tempo"));
    sim.sim_tick();
    let tree = sim.store().get(UI_TREE_KEY).unwrap().unwrap();
    assert_eq!(
        tree.active_popover.as_ref().map(|p| p.title.as_str()),
        Some("Tempo")
    );

    sim.dispatch_contract_command(&CloseDocsPopoverCmd);
    sim.sim_tick();
    let tree = sim.store().get(UI_TREE_KEY).unwrap().unwrap();
    assert!(tree.active_popover.is_none());

    sim.dispatch_contract_command(&RemoveUiPanelCmd::new("beta", "slice-beta"));
    sim.sim_tick();
    let tree = sim.store().get(UI_TREE_KEY).unwrap().unwrap();
    assert_eq!(tree.panels.len(), 2);
}

#[test]
fn unmount_event_strips_owned_panels_and_closes_orphaned_popover_and_save_load() {
    let mut sim = Simulation::new(SimulationConfig::default());
    sim.mount_slice(Box::new(UiBaseSlice::new())).unwrap();
    sim.mount_slice(Box::new(DummyFeatureSlice)).unwrap();

    let reg = RegisterUiPanelCmd::new(test_panel("p1", "slice-alpha", UiDock::Right, 1))
        .with_popovers(vec![test_popover("topic:a", "Topic A")]);
    sim.dispatch_contract_command(&reg);
    sim.dispatch_contract_command(&OpenDocsPopoverCmd::new("topic:a"));
    sim.sim_tick();

    let tree = sim.store().get(UI_TREE_KEY).unwrap().unwrap();
    assert_eq!(tree.panels.len(), 1);
    assert_eq!(
        tree.active_popover.as_ref().map(|p| p.title.as_str()),
        Some("Topic A")
    );

    // Unmount & remount `slice-ui-base` -> verifies lossless save()/load() snapshot!
    sim.queue_unmount_slice("slice-ui-base");
    sim.sim_tick();
    sim.queue_mount_slice(Box::new(UiBaseSlice::new()));
    sim.sim_tick();
    let restored_tree = sim.store().get(UI_TREE_KEY).unwrap().unwrap();
    assert_eq!(restored_tree.panels.len(), 1);
    assert_eq!(
        restored_tree
            .active_popover
            .as_ref()
            .map(|p| p.title.as_str()),
        Some("Topic A")
    );

    // Unmount `slice-alpha` -> Core emits SliceUnmounted -> UiBaseSlice strips panels & popover!
    sim.queue_unmount_slice("slice-alpha");
    sim.sim_tick();
    let tree_after = sim.store().get(UI_TREE_KEY).unwrap().unwrap();
    assert!(tree_after.panels.is_empty());
    assert!(tree_after.active_popover.is_none());
}

#[test]
fn remove_ui_panel_clears_orphaned_popover_topic_so_reregister_stays_closed() {
    let mut sim = Simulation::new(SimulationConfig::default());
    sim.mount_slice(Box::new(UiBaseSlice::new())).unwrap();

    let reg = RegisterUiPanelCmd::new(test_panel("p1", "slice-alpha", UiDock::Right, 1))
        .with_popovers(vec![test_popover("topic:a", "Topic A")]);
    sim.dispatch_contract_command(&reg);
    sim.dispatch_contract_command(&OpenDocsPopoverCmd::new("topic:a"));
    sim.sim_tick();
    assert_eq!(
        sim.store()
            .get(UI_FOCUS_KEY)
            .unwrap()
            .unwrap()
            .open_popover_topic
            .as_deref(),
        Some("topic:a")
    );

    // Removing the panel must clear BOTH active_popover and open_popover_topic.
    sim.dispatch_contract_command(&RemoveUiPanelCmd::new("p1", "slice-alpha"));
    sim.sim_tick();
    let tree = sim.store().get(UI_TREE_KEY).unwrap().unwrap();
    let focus = sim.store().get(UI_FOCUS_KEY).unwrap().unwrap();
    assert!(tree.panels.is_empty());
    assert!(tree.active_popover.is_none());
    assert!(focus.open_popover_topic.is_none());

    // Re-registering the panel must NOT unexpectedly re-open the previously closed popover.
    sim.dispatch_contract_command(&reg);
    sim.sim_tick();
    let tree_after = sim.store().get(UI_TREE_KEY).unwrap().unwrap();
    assert_eq!(tree_after.panels.len(), 1);
    assert!(tree_after.active_popover.is_none());
}
