//! Uniform vertical slice: `slice-ui-base`.
//!
//! Owns Chromaturm's shared HUD chrome without importing any feature slice:
//! - Top enclave bar title, dock regions (`TopBar`, `Left`, `Right`, `Bottom`)
//! - Selected pawn focus (`EntityId`) with automatic fallback to the first live pawn
//! - Reactive click-to-unfold accordion state (`expanded_ids: BTreeSet<String>`)
//! - Accepts [`RegisterUiPanelCmd`] / [`RemoveUiPanelCmd`] / [`ToggleExpandCmd`]
//! - Automatically removes a slice's panels & orphaned accordion IDs on [`CoreEvent::SliceUnmounted`]
//! - Publishes the composed [`UiTree`] at [`UI_TREE_KEY`] and [`UiFocusState`] at [`UI_FOCUS_KEY`]
//!   so `core-shell` can render the HUD cleanly without importing any `slice-*` crate.

use std::collections::{BTreeMap, BTreeSet};

use chromaturm_slice_sdk::{
    ContractTopic, CoreEvent, EntityId, EventTopic, RawTypedStore, Slice, SliceError, Snapshot,
    TAG_ACTOR_PAWN, TickOutput, TypedStore, WorldQuery, decode_contract_commands,
};
use lib_ui_contract::{
    MAX_EXPANDED_IDS, MAX_PANELS, RegisterUiPanelCmd, RemoveUiPanelCmd, SelectPawnCmd,
    ToggleExpandCmd, UI_FOCUS_KEY, UI_TREE_KEY, UiByteReader, UiFocusState, UiPanel, UiTree,
    UiTreeUpdatedEvent,
};

pub const SLICE_ID: &str = "slice-ui-base";

const SNAPSHOT_VERSION: u32 = 2;

/// Shared HUD chrome & dock compositor slice (`slice-ui-base`).
#[derive(Debug)]
pub struct UiBaseSlice {
    top_bar_title: String,
    selected_pawn: Option<EntityId>,
    expanded_ids: BTreeSet<String>,
    /// Keyed by `(owner_slice, panel_id)` so independent slices can never overwrite each other.
    panels: BTreeMap<(String, String), UiPanel>,
    last_published_tree: Option<UiTree>,
}

impl Default for UiBaseSlice {
    fn default() -> Self {
        Self::new()
    }
}

impl UiBaseSlice {
    pub fn new() -> Self {
        Self::with_title(lib_i18n_contract::LocalizedText::key("hud.title").wire())
    }

    pub fn with_title(title: impl Into<String>) -> Self {
        Self {
            top_bar_title: title.into(),
            selected_pawn: None,
            expanded_ids: BTreeSet::new(),
            panels: BTreeMap::new(),
            last_published_tree: None,
        }
    }

    pub fn selected_pawn(&self) -> Option<EntityId> {
        self.selected_pawn
    }

    pub fn expanded_ids(&self) -> &BTreeSet<String> {
        &self.expanded_ids
    }

    pub fn panel_count(&self) -> usize {
        self.panels.len()
    }

    /// Composes the deterministic [`UiTree`] sorted by `(dock, order, panel_id, owner_slice)`.
    pub fn compose_ui_tree(&self) -> UiTree {
        let mut panels: Vec<UiPanel> = self.panels.values().cloned().collect();
        panels.sort_by(|a, b| {
            a.dock
                .cmp(&b.dock)
                .then_with(|| a.order.cmp(&b.order))
                .then_with(|| a.panel_id.cmp(&b.panel_id))
                .then_with(|| a.owner_slice.cmp(&b.owner_slice))
        });

        UiTree {
            top_bar_title: self.top_bar_title.clone(),
            focus_label: self
                .selected_pawn
                .map(|pawn| {
                    lib_i18n_contract::LocalizedText::key("hud.focus")
                        .arg("pawn", pawn.index)
                        .wire()
                })
                .unwrap_or_default(),
            selected_pawn: self.selected_pawn,
            panels,
            expanded_ids: self.expanded_ids.clone(),
        }
    }

    /// Removes expanded accordion IDs owned by `removed_panels` that are no longer present in any
    /// remaining panel.
    fn prune_removed_panel_expansions(&mut self, removed_panels: &[UiPanel]) {
        if self.expanded_ids.is_empty() || removed_panels.is_empty() {
            return;
        }
        let mut live_ids: BTreeSet<&str> = BTreeSet::new();
        for panel in self.panels.values() {
            for node in &panel.nodes {
                if let Some(id) = node.expandable_item_id() {
                    live_ids.insert(id);
                }
            }
        }
        let mut to_remove: Vec<String> = Vec::new();
        for panel in removed_panels {
            for node in &panel.nodes {
                if let Some(id) = node.expandable_item_id()
                    && !live_ids.contains(id)
                {
                    to_remove.push(id.to_string());
                }
            }
        }
        for id in to_remove {
            self.expanded_ids.remove(&id);
        }
    }

    fn publish_state(&mut self, tick: u64, store: &mut dyn RawTypedStore, out: &mut TickOutput) {
        let focus = UiFocusState {
            selected_pawn: self.selected_pawn,
            expanded_ids: self.expanded_ids.clone(),
        };
        let _ = store.set(UI_FOCUS_KEY, &focus);

        let tree = self.compose_ui_tree();
        if self.last_published_tree.as_ref() != Some(&tree) {
            // The HUD is derived. Retire only the known v2 slot from older saves,
            // then rebuild it from the restored panel and focus state.
            if let Err(error) = store.set(UI_TREE_KEY, &tree) {
                let mut legacy = UI_TREE_KEY.to_header();
                legacy.schema_hash =
                    chromaturm_slice_sdk::fnv1a_64_str("chromaturm:lib_ui_contract/ui_tree:v2");
                if !matches!(
                    error,
                    chromaturm_slice_sdk::StoreError::SchemaMismatch { .. }
                ) || store.remove_raw(&legacy) != Ok(true)
                    || store.set(UI_TREE_KEY, &tree).is_err()
                {
                    return;
                }
            }
            out.push_contract_event(&UiTreeUpdatedEvent {
                tick,
                panel_count: u32::try_from(tree.panels.len()).unwrap_or(u32::MAX),
                selected_pawn: tree.selected_pawn,
                expanded_count: u32::try_from(tree.expanded_ids.len()).unwrap_or(u32::MAX),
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
            ContractTopic::of_command::<ToggleExpandCmd>(),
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
                    let mut removed = Vec::new();
                    self.panels.retain(|(owner, _), panel| {
                        if owner == unmounted_id {
                            removed.push(panel.clone());
                            false
                        } else {
                            true
                        }
                    });
                    self.prune_removed_panel_expansions(&removed);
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
            self.panels.insert(key, cmd.panel);
        }

        // 4. Handle RemoveUiPanelCmd.
        for cmd in decode_contract_commands::<RemoveUiPanelCmd>(events)
            .into_iter()
            .flatten()
        {
            if let Some(removed) = self.panels.remove(&(cmd.owner_slice, cmd.panel_id)) {
                self.prune_removed_panel_expansions(&[removed]);
            }
        }

        // 5. Handle ToggleExpandCmd (click-to-unfold / click-to-collapse accordion).
        for cmd in decode_contract_commands::<ToggleExpandCmd>(events)
            .into_iter()
            .flatten()
        {
            if !self.expanded_ids.remove(&cmd.item_id) && self.expanded_ids.len() < MAX_EXPANDED_IDS
            {
                self.expanded_ids.insert(cmd.item_id);
            }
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
        let exp_count = u32::try_from(self.expanded_ids.len())
            .map_err(|_| SliceError::new("too many expanded_ids in slice-ui-base snapshot"))?;
        out.extend_from_slice(&exp_count.to_le_bytes());
        for id in &self.expanded_ids {
            write_str(&mut out, id);
        }
        let panel_count = u32::try_from(self.panels.len())
            .map_err(|_| SliceError::new("too many panels in slice-ui-base snapshot"))?;
        out.extend_from_slice(&panel_count.to_le_bytes());
        for panel in self.panels.values() {
            panel.encode_bytes(&mut out);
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
        let exp_count = reader
            .read_u32()
            .map_err(|e| SliceError::new(format!("corrupt expanded_ids count: {e}")))?
            as usize;
        if exp_count > MAX_EXPANDED_IDS {
            return Err(SliceError::new("snapshot expanded_ids count exceeds limit"));
        }
        let mut expanded_ids = BTreeSet::new();
        for _ in 0..exp_count {
            let id = reader
                .read_non_empty_id()
                .map_err(|e| SliceError::new(format!("corrupt expanded_id: {e}")))?;
            expanded_ids.insert(id);
        }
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
            panels.insert((panel.owner_slice.clone(), panel.panel_id.clone()), panel);
        }
        reader
            .finish()
            .map_err(|e| SliceError::new(format!("trailing bytes in snapshot: {e}")))?;

        self.top_bar_title = if top_bar_title == "CHROMATURM // SECTOR 09 ENCLAVE" {
            lib_i18n_contract::LocalizedText::key("hud.title").wire()
        } else {
            top_bar_title
        };
        self.selected_pawn = selected_pawn;
        self.expanded_ids = expanded_ids;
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
