//! Uniform vertical slice: `slice-ui-base`.
//!
//! Owns Chromaturm's shared HUD chrome without importing any feature slice:
//! - Top enclave bar title, dock regions (`TopBar`, `Left`, `Right`, `Bottom`)
//! - Selected pawn focus (`EntityId`) with automatic fallback to the first live pawn
//! - Active `(?)` docs popover state (`open_popover_topic: Option<String>`)
//! - Accepts [`RegisterUiPanelCmd`] / [`RemoveUiPanelCmd`] from any mounted feature slice
//! - Automatically removes a slice's panels & popovers on [`CoreEvent::SliceUnmounted`]
//! - Publishes the composed [`UiTree`] at [`UI_TREE_KEY`] and [`UiFocusState`] at [`UI_FOCUS_KEY`]
//!   so `core-shell` can render the HUD cleanly without importing any `slice-*` crate.

use std::collections::BTreeMap;

use chromaturm_slice_sdk::{
    ContractTopic, CoreEvent, EntityId, EventTopic, RawTypedStore, Slice, SliceError, Snapshot,
    TAG_ACTOR_PAWN, TickOutput, TypedStore, WorldQuery, decode_contract_commands,
};
use lib_ui_contract::{
    CloseDocsPopoverCmd, MAX_PANELS, MAX_POPOVERS_PER_PANEL, OpenDocsPopoverCmd,
    RegisterUiPanelCmd, RemoveUiPanelCmd, SelectPawnCmd, UI_FOCUS_KEY, UI_TREE_KEY, UiByteReader,
    UiFocusState, UiPanel, UiPopover, UiTree, UiTreeUpdatedEvent,
};

pub const SLICE_ID: &str = "slice-ui-base";
pub const DEFAULT_TOP_BAR_TITLE: &str = "CHROMATURM // SECTOR 09 ENCLAVE";

const SNAPSHOT_VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq)]
struct RegisteredPanel {
    panel: UiPanel,
    popovers: BTreeMap<String, UiPopover>,
}

/// Shared HUD chrome & dock compositor slice (`slice-ui-base`).
#[derive(Debug)]
pub struct UiBaseSlice {
    top_bar_title: String,
    selected_pawn: Option<EntityId>,
    open_popover_topic: Option<String>,
    /// Keyed by `(owner_slice, panel_id)` so independent slices can never overwrite each other.
    panels: BTreeMap<(String, String), RegisteredPanel>,
    last_published_tree: Option<UiTree>,
}

impl Default for UiBaseSlice {
    fn default() -> Self {
        Self::new()
    }
}

impl UiBaseSlice {
    pub fn new() -> Self {
        Self::with_title(DEFAULT_TOP_BAR_TITLE)
    }

    pub fn with_title(title: impl Into<String>) -> Self {
        Self {
            top_bar_title: title.into(),
            selected_pawn: None,
            open_popover_topic: None,
            panels: BTreeMap::new(),
            last_published_tree: None,
        }
    }

    pub fn selected_pawn(&self) -> Option<EntityId> {
        self.selected_pawn
    }

    pub fn open_popover_topic(&self) -> Option<&str> {
        self.open_popover_topic.as_deref()
    }

    pub fn panel_count(&self) -> usize {
        self.panels.len()
    }

    /// Composes the deterministic [`UiTree`] sorted by `(dock, order, panel_id, owner_slice)`.
    pub fn compose_ui_tree(&self) -> UiTree {
        let mut panels: Vec<UiPanel> = self.panels.values().map(|p| p.panel.clone()).collect();
        panels.sort_by(|a, b| {
            a.dock
                .cmp(&b.dock)
                .then_with(|| a.order.cmp(&b.order))
                .then_with(|| a.panel_id.cmp(&b.panel_id))
                .then_with(|| a.owner_slice.cmp(&b.owner_slice))
        });

        let active_popover = self.open_popover_topic.as_ref().and_then(|topic| {
            self.panels
                .values()
                .find_map(|entry| entry.popovers.get(topic).cloned())
        });

        UiTree {
            top_bar_title: self.top_bar_title.clone(),
            selected_pawn: self.selected_pawn,
            panels,
            active_popover,
        }
    }

    fn prune_orphaned_popover(&mut self) {
        if let Some(ref open_topic) = self.open_popover_topic {
            let still_exists = self
                .panels
                .values()
                .any(|entry| entry.popovers.contains_key(open_topic));
            if !still_exists {
                self.open_popover_topic = None;
            }
        }
    }

    fn publish_state(&mut self, tick: u64, store: &mut dyn RawTypedStore, out: &mut TickOutput) {
        let focus = UiFocusState {
            selected_pawn: self.selected_pawn,
            open_popover_topic: self.open_popover_topic.clone(),
        };
        let _ = store.set(UI_FOCUS_KEY, &focus);

        let tree = self.compose_ui_tree();
        if self.last_published_tree.as_ref() != Some(&tree) {
            let _ = store.set(UI_TREE_KEY, &tree);
            out.push_contract_event(&UiTreeUpdatedEvent {
                tick,
                panel_count: u32::try_from(tree.panels.len()).unwrap_or(u32::MAX),
                selected_pawn: tree.selected_pawn,
                active_popover_topic: tree.active_popover.as_ref().map(|p| p.topic_id.clone()),
            });
            self.last_published_tree = Some(tree);
        }
    }
}

impl Slice for UiBaseSlice {
    fn id(&self) -> &'static str {
        SLICE_ID
    }

    fn subscriptions(&self) -> &[EventTopic] {
        &[
            EventTopic::TickStarted,
            EventTopic::EntityLifecycle,
            EventTopic::SliceLifecycle,
        ]
    }

    fn published_contracts(&self) -> &[ContractTopic] {
        const PUBLISHED: &[ContractTopic] = &[ContractTopic::of::<UiTreeUpdatedEvent>()];
        PUBLISHED
    }

    fn handled_contract_commands(&self) -> &[ContractTopic] {
        const COMMANDS: &[ContractTopic] = &[
            ContractTopic::of_command::<RegisterUiPanelCmd>(),
            ContractTopic::of_command::<RemoveUiPanelCmd>(),
            ContractTopic::of_command::<SelectPawnCmd>(),
            ContractTopic::of_command::<OpenDocsPopoverCmd>(),
            ContractTopic::of_command::<CloseDocsPopoverCmd>(),
        ];
        COMMANDS
    }

    fn on_tick(
        &mut self,
        tick: u64,
        events: &[CoreEvent],
        query: &dyn WorldQuery,
        store: &mut dyn RawTypedStore,
    ) -> TickOutput {
        let mut out = TickOutput::new();
        let mut saw_tick_started = false;

        for event in events {
            match event {
                CoreEvent::TickStarted(_) => {
                    saw_tick_started = true;
                }
                CoreEvent::EntityDespawned(id) if self.selected_pawn == Some(*id) => {
                    self.selected_pawn = None;
                }
                CoreEvent::SliceUnmounted(unmounted_id) => {
                    self.panels.retain(|(owner, _), _| owner != unmounted_id);
                    self.prune_orphaned_popover();
                }
                _ => {}
            }
        }

        // 1. Handle SelectPawnCmd.
        for cmd in decode_contract_commands::<SelectPawnCmd>(events)
            .into_iter()
            .flatten()
        {
            self.selected_pawn = cmd.pawn;
        }

        // 2. Validate focused pawn & auto-select first live pawn if none selected.
        if saw_tick_started {
            if let Some(selected) = self.selected_pawn
                && query.entity_transform(selected).is_none()
            {
                self.selected_pawn = None;
            }
            if self.selected_pawn.is_none() {
                self.selected_pawn = query.entities_with_tag(TAG_ACTOR_PAWN).into_iter().next();
            }
        }

        // 3. Handle RegisterUiPanelCmd.
        for cmd in decode_contract_commands::<RegisterUiPanelCmd>(events)
            .into_iter()
            .flatten()
        {
            let key = (cmd.panel.owner_slice.clone(), cmd.panel.panel_id.clone());
            if !self.panels.contains_key(&key) && self.panels.len() >= MAX_PANELS {
                continue;
            }
            let mut popovers = BTreeMap::new();
            for pop in cmd.popovers.into_iter().take(MAX_POPOVERS_PER_PANEL) {
                popovers.insert(pop.topic_id.clone(), pop);
            }
            self.panels.insert(
                key,
                RegisteredPanel {
                    panel: cmd.panel,
                    popovers,
                },
            );
        }

        // 4. Handle RemoveUiPanelCmd.
        for cmd in decode_contract_commands::<RemoveUiPanelCmd>(events)
            .into_iter()
            .flatten()
        {
            if self
                .panels
                .remove(&(cmd.owner_slice, cmd.panel_id))
                .is_some()
            {
                self.prune_orphaned_popover();
            }
        }

        // 5. Handle OpenDocsPopoverCmd / CloseDocsPopoverCmd.
        for cmd in decode_contract_commands::<OpenDocsPopoverCmd>(events)
            .into_iter()
            .flatten()
        {
            self.open_popover_topic = Some(cmd.topic_id);
        }
        for _ in decode_contract_commands::<CloseDocsPopoverCmd>(events)
            .into_iter()
            .flatten()
        {
            self.open_popover_topic = None;
        }

        // 6. Publish UiFocusState & composed UiTree.
        self.publish_state(tick, store, &mut out);
        out
    }

    fn save(&self) -> Result<Snapshot, SliceError> {
        let mut out = Vec::with_capacity(256);
        write_str(&mut out, &self.top_bar_title);
        match self.selected_pawn {
            Some(id) => {
                out.push(1);
                out.extend_from_slice(&id.to_u64().to_le_bytes());
            }
            None => out.push(0),
        }
        match &self.open_popover_topic {
            Some(topic) => {
                out.push(1);
                write_str(&mut out, topic);
            }
            None => out.push(0),
        }
        let panel_count = u32::try_from(self.panels.len())
            .map_err(|_| SliceError::new("too many panels in slice-ui-base snapshot"))?;
        out.extend_from_slice(&panel_count.to_le_bytes());
        for entry in self.panels.values() {
            entry.panel.encode_bytes(&mut out);
            let pop_count = u32::try_from(entry.popovers.len())
                .map_err(|_| SliceError::new("too many popovers in slice-ui-base snapshot"))?;
            out.extend_from_slice(&pop_count.to_le_bytes());
            for pop in entry.popovers.values() {
                pop.encode_bytes(&mut out);
            }
        }
        Ok(Snapshot::new(SNAPSHOT_VERSION, out))
    }

    fn load(&mut self, snapshot: Snapshot) -> Result<(), SliceError> {
        if snapshot.schema_version != SNAPSHOT_VERSION {
            return Err(SliceError::new(format!(
                "unsupported slice-ui-base snapshot version {}",
                snapshot.schema_version
            )));
        }
        let mut reader = UiByteReader::new(&snapshot.payload);
        let top_bar_title = reader
            .read_text()
            .map_err(|e| SliceError::new(format!("corrupt top_bar_title: {e}")))?;
        let selected_pawn = reader
            .read_opt_entity()
            .map_err(|e| SliceError::new(format!("corrupt selected_pawn: {e}")))?;
        let open_popover_topic = reader
            .read_opt_id()
            .map_err(|e| SliceError::new(format!("corrupt open_popover_topic: {e}")))?;
        let panel_count = reader
            .read_u32()
            .map_err(|e| SliceError::new(format!("corrupt panel_count: {e}")))?
            as usize;
        if panel_count > MAX_PANELS {
            return Err(SliceError::new("snapshot panel_count exceeds limit"));
        }
        let mut panels = BTreeMap::new();
        for _ in 0..panel_count {
            let panel = UiPanel::decode_from(&mut reader)
                .map_err(|e| SliceError::new(format!("corrupt UiPanel: {e}")))?;
            let pop_count = reader
                .read_u32()
                .map_err(|e| SliceError::new(format!("corrupt popover_count: {e}")))?
                as usize;
            if pop_count > MAX_POPOVERS_PER_PANEL {
                return Err(SliceError::new("snapshot popover_count exceeds limit"));
            }
            let mut popovers = BTreeMap::new();
            for _ in 0..pop_count {
                let pop = UiPopover::decode_from(&mut reader)
                    .map_err(|e| SliceError::new(format!("corrupt UiPopover: {e}")))?;
                popovers.insert(pop.topic_id.clone(), pop);
            }
            panels.insert(
                (panel.owner_slice.clone(), panel.panel_id.clone()),
                RegisteredPanel { panel, popovers },
            );
        }
        reader
            .finish()
            .map_err(|e| SliceError::new(format!("trailing bytes in snapshot: {e}")))?;

        self.top_bar_title = top_bar_title;
        self.selected_pawn = selected_pawn;
        self.open_popover_topic = open_popover_topic;
        self.panels = panels;
        self.last_published_tree = None;
        Ok(())
    }
}

fn write_str(out: &mut Vec<u8>, s: &str) {
    let len = u32::try_from(s.len()).unwrap_or(u32::MAX);
    out.extend_from_slice(&len.to_le_bytes());
    out.extend_from_slice(s.as_bytes());
}
