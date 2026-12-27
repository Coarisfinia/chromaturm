//! Co-located pure-Rust content authoring primitives: [`EntrySpec`], [`ContentEntry`],
//! [`SliceBuilder`], and [`BuiltSlice`].
//!
//! Enables any vertical slice to co-locate an element's canonical ID, display name,
//! semantic tags, [`FallbackChain`], optional imported asset path, declared stat names,
//! and optional `on_tick` / `on_event` behavior inside a single Rust struct, while static
//! props/items can be registered with zero boilerplate via [`SliceBuilder::static_entry`].

use core::fmt;

use crate::bus::{CoreEvent, EventTopic, TickOutput};
use crate::contract::ContractTopic;
use crate::fallback::{ElementRegistration, FallbackChain};
use crate::slice::{Slice, SliceError};
use crate::typed_key::RawTypedStore;
use crate::types::Snapshot;
use crate::world_query::WorldQuery;

const BUILT_SLICE_SNAPSHOT_VERSION: u32 = 1;

/// Pure-data specification for a content element declared by a slice.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EntrySpec {
    pub id: &'static str,
    pub display_name: &'static str,
    pub tags: Vec<String>,
    pub fallbacks: FallbackChain,
    pub asset_path: Option<String>,
    pub declared_stats: Vec<String>,
}

impl EntrySpec {
    /// Creates a new [`EntrySpec`] with the required canonical ID, display name,
    /// and compile-time-validated [`FallbackChain`].
    pub fn new(id: &'static str, display_name: &'static str, fallbacks: FallbackChain) -> Self {
        Self {
            id,
            display_name,
            tags: Vec::new(),
            fallbacks,
            asset_path: None,
            declared_stats: Vec::new(),
        }
    }

    /// Attaches a semantic tag (normalizing any leading `"tag:"` prefix).
    pub fn with_tag(mut self, tag: impl Into<String>) -> Self {
        let raw = tag.into();
        let normalized = raw.strip_prefix("tag:").unwrap_or(&raw).to_string();
        if !normalized.is_empty() && !self.tags.contains(&normalized) {
            self.tags.push(normalized);
        }
        self
    }

    /// Attaches multiple semantic tags.
    pub fn with_tags<I, S>(mut self, tags: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        for tag in tags {
            self = self.with_tag(tag);
        }
        self
    }

    /// Associates a slice-relative asset path (e.g. `"assets/canned_coffee.glb"`).
    pub fn with_asset(mut self, path: impl Into<String>) -> Self {
        self.asset_path = Some(path.into());
        self
    }

    /// Records a canonical stat name declared or driven by this entry (metadata for tools/HUD).
    pub fn with_stat(mut self, canonical_stat_name: impl Into<String>) -> Self {
        let name = canonical_stat_name.into();
        if !name.is_empty() && !self.declared_stats.contains(&name) {
            self.declared_stats.push(name);
        }
        self
    }

    /// Converts this specification into a Thin Core [`ElementRegistration`].
    pub fn to_element_registration(&self) -> ElementRegistration {
        let mut reg = ElementRegistration::new(self.id, self.fallbacks.clone());
        for tag in &self.tags {
            reg = reg.with_tag(tag.clone());
        }
        reg
    }
}

/// Co-located pure-Rust content entry uniting static metadata ([`EntrySpec`]) and
/// optional reactive simulation behavior (`on_event` / `on_tick`).
pub trait ContentEntry: Send + fmt::Debug {
    /// Returns this entry's static content specification.
    fn spec(&self) -> EntrySpec;

    /// Core event topics required by this entry.
    fn subscriptions(&self) -> &[EventTopic] {
        &[]
    }

    /// Tier 4 contract events published by this entry.
    fn published_contracts(&self) -> &[ContractTopic] {
        &[]
    }

    /// Tier 4 contract events subscribed to by this entry.
    fn contract_subscriptions(&self) -> &[ContractTopic] {
        &[]
    }

    /// Tier 4 contract commands handled by this entry.
    fn handled_contract_commands(&self) -> &[ContractTopic] {
        &[]
    }

    /// Invoked once when the enclosing slice is mounted.
    fn on_load(&mut self, _store: &mut dyn RawTypedStore) -> Result<(), SliceError> {
        Ok(())
    }

    /// Invoked when the enclosing slice is unmounted.
    fn on_unload(&mut self) {}

    /// Per-event reactive hook invoked for each event delivered to the enclosing slice.
    fn on_event(
        &mut self,
        _tick: u64,
        _event: &CoreEvent,
        _query: &dyn WorldQuery,
        _store: &mut dyn RawTypedStore,
        _out: &mut TickOutput,
    ) {
    }

    /// Per-tick batch hook invoked after all `on_event` calls for the current pass.
    fn on_tick(
        &mut self,
        _tick: u64,
        _events: &[CoreEvent],
        _query: &dyn WorldQuery,
        _store: &mut dyn RawTypedStore,
        _out: &mut TickOutput,
    ) {
    }

    /// Serializes optional entry-owned state.
    fn save(&self) -> Result<Snapshot, SliceError> {
        Ok(Snapshot::empty(1))
    }

    /// Restores optional entry-owned state.
    fn load(&mut self, _snapshot: Snapshot) -> Result<(), SliceError> {
        Ok(())
    }
}

/// Zero-boilerplate wrapper for static content entries that need no custom behavior.
#[derive(Debug, Clone)]
struct StaticEntry(EntrySpec);

impl ContentEntry for StaticEntry {
    fn spec(&self) -> EntrySpec {
        self.0.clone()
    }
}

/// Ergonomic builder that assembles one or more [`ContentEntry`] items and static
/// [`EntrySpec`]s into a ready-to-mount [`BuiltSlice`] implementing [`Slice`].
#[derive(Debug)]
pub struct SliceBuilder {
    id: &'static str,
    entries: Vec<Box<dyn ContentEntry>>,
    extra_subscriptions: Vec<EventTopic>,
    extra_published_contracts: Vec<ContractTopic>,
    extra_contract_subscriptions: Vec<ContractTopic>,
    extra_handled_commands: Vec<ContractTopic>,
}

impl SliceBuilder {
    /// Starts building a vertical slice with canonical `id`.
    pub fn new(id: &'static str) -> Self {
        Self {
            id,
            entries: Vec::new(),
            extra_subscriptions: Vec::new(),
            extra_published_contracts: Vec::new(),
            extra_contract_subscriptions: Vec::new(),
            extra_handled_commands: Vec::new(),
        }
    }

    /// Registers a co-located [`ContentEntry`] with metadata and optional behavior.
    pub fn entry(mut self, entry: impl ContentEntry + 'static) -> Self {
        self.entries.push(Box::new(entry));
        self
    }

    /// Registers a purely static content entry (props, furniture, items) with zero boilerplate.
    pub fn static_entry(mut self, spec: EntrySpec) -> Self {
        self.entries.push(Box::new(StaticEntry(spec)));
        self
    }

    /// Adds an extra [`EventTopic`] subscription at the slice level.
    pub fn subscribe(mut self, topic: EventTopic) -> Self {
        push_unique(&mut self.extra_subscriptions, topic);
        self
    }

    /// Adds an extra published Tier 4 [`ContractTopic`] at the slice level.
    pub fn publish_contract(mut self, topic: ContractTopic) -> Self {
        push_unique(&mut self.extra_published_contracts, topic);
        self
    }

    /// Adds an extra subscribed Tier 4 [`ContractTopic`] at the slice level.
    pub fn subscribe_contract(mut self, topic: ContractTopic) -> Self {
        push_unique(&mut self.extra_contract_subscriptions, topic);
        self
    }

    /// Adds an extra handled Tier 4 command [`ContractTopic`] at the slice level.
    pub fn handle_contract_command(mut self, topic: ContractTopic) -> Self {
        push_unique(&mut self.extra_handled_commands, topic);
        self
    }

    /// Finalizes the builder into a [`BuiltSlice`] implementing [`Slice`].
    pub fn build(self) -> BuiltSlice {
        let mut subscriptions = self.extra_subscriptions;
        let mut published_contracts = self.extra_published_contracts;
        let mut contract_subscriptions = self.extra_contract_subscriptions;
        let mut handled_contract_commands = self.extra_handled_commands;

        for entry in &self.entries {
            for &t in entry.subscriptions() {
                push_unique(&mut subscriptions, t);
            }
            for &t in entry.published_contracts() {
                push_unique(&mut published_contracts, t);
            }
            for &t in entry.contract_subscriptions() {
                push_unique(&mut contract_subscriptions, t);
            }
            for &t in entry.handled_contract_commands() {
                push_unique(&mut handled_contract_commands, t);
            }
        }

        BuiltSlice {
            id: self.id,
            entries: self.entries,
            subscriptions,
            published_contracts,
            contract_subscriptions,
            handled_contract_commands,
        }
    }
}

/// Concrete [`Slice`] implementation produced by [`SliceBuilder::build`].
#[derive(Debug)]
pub struct BuiltSlice {
    id: &'static str,
    entries: Vec<Box<dyn ContentEntry>>,
    subscriptions: Vec<EventTopic>,
    published_contracts: Vec<ContractTopic>,
    contract_subscriptions: Vec<ContractTopic>,
    handled_contract_commands: Vec<ContractTopic>,
}

impl BuiltSlice {
    /// Returns the [`EntrySpec`]s declared by all entries in this slice.
    pub fn entry_specs(&self) -> Vec<EntrySpec> {
        self.entries.iter().map(|e| e.spec()).collect()
    }

    /// Returns the number of registered content entries.
    pub fn entry_count(&self) -> usize {
        self.entries.len()
    }
}

impl Slice for BuiltSlice {
    fn id(&self) -> &'static str {
        self.id
    }

    fn subscriptions(&self) -> &[EventTopic] {
        &self.subscriptions
    }

    fn published_contracts(&self) -> &[ContractTopic] {
        &self.published_contracts
    }

    fn contract_subscriptions(&self) -> &[ContractTopic] {
        &self.contract_subscriptions
    }

    fn handled_contract_commands(&self) -> &[ContractTopic] {
        &self.handled_contract_commands
    }

    fn registered_elements(&self) -> Vec<ElementRegistration> {
        self.entries
            .iter()
            .map(|e| e.spec().to_element_registration())
            .collect()
    }

    fn on_load(&mut self, store: &mut dyn RawTypedStore) -> Result<(), SliceError> {
        for entry in &mut self.entries {
            entry.on_load(store)?;
        }
        Ok(())
    }

    fn on_unload(&mut self) {
        for entry in &mut self.entries {
            entry.on_unload();
        }
    }

    fn on_tick(
        &mut self,
        tick: u64,
        events: &[CoreEvent],
        query: &dyn WorldQuery,
        store: &mut dyn RawTypedStore,
    ) -> TickOutput {
        let mut out = TickOutput::new();
        for entry in &mut self.entries {
            for event in events {
                entry.on_event(tick, event, query, store, &mut out);
            }
            entry.on_tick(tick, events, query, store, &mut out);
        }
        out
    }

    fn save(&self) -> Result<Snapshot, SliceError> {
        let count = u32::try_from(self.entries.len())
            .map_err(|_| SliceError::new("BuiltSlice entry count overflow"))?;
        let mut payload = Vec::with_capacity(4 + self.entries.len() * 12);
        payload.extend_from_slice(&count.to_le_bytes());
        for entry in &self.entries {
            let snap = entry.save()?;
            payload.extend_from_slice(&snap.schema_version.to_le_bytes());
            let len = u32::try_from(snap.payload.len())
                .map_err(|_| SliceError::new("BuiltSlice entry snapshot payload overflow"))?;
            payload.extend_from_slice(&len.to_le_bytes());
            payload.extend_from_slice(&snap.payload);
        }
        Ok(Snapshot::new(BUILT_SLICE_SNAPSHOT_VERSION, payload))
    }

    fn load(&mut self, snapshot: Snapshot) -> Result<(), SliceError> {
        if snapshot.schema_version != BUILT_SLICE_SNAPSHOT_VERSION {
            return Err(SliceError::new(format!(
                "unsupported BuiltSlice snapshot version {}",
                snapshot.schema_version
            )));
        }
        let bytes = &snapshot.payload;
        if bytes.len() < 4 {
            return Err(SliceError::new("truncated BuiltSlice snapshot header"));
        }
        let count = u32::from_le_bytes(bytes[0..4].try_into().expect("4 bytes")) as usize;
        if count != self.entries.len() {
            return Err(SliceError::new(format!(
                "BuiltSlice snapshot entry count mismatch: expected {}, got {count}",
                self.entries.len()
            )));
        }
        let mut offset = 4;
        for entry in &mut self.entries {
            if offset + 8 > bytes.len() {
                return Err(SliceError::new("truncated BuiltSlice entry header"));
            }
            let schema_version =
                u32::from_le_bytes(bytes[offset..offset + 4].try_into().expect("4 bytes"));
            let len = u32::from_le_bytes(bytes[offset + 4..offset + 8].try_into().expect("4 bytes"))
                as usize;
            offset += 8;
            let end = offset
                .checked_add(len)
                .ok_or_else(|| SliceError::new("BuiltSlice entry length overflow"))?;
            if end > bytes.len() {
                return Err(SliceError::new("truncated BuiltSlice entry payload"));
            }
            let entry_snap = Snapshot::new(schema_version, bytes[offset..end].to_vec());
            entry.load(entry_snap)?;
            offset = end;
        }
        if offset != bytes.len() {
            return Err(SliceError::new("trailing bytes in BuiltSlice snapshot"));
        }
        Ok(())
    }
}

fn push_unique<T: PartialEq>(vec: &mut Vec<T>, item: T) {
    if !vec.contains(&item) {
        vec.push(item);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fallback::CorePrimitive;

    #[derive(Debug, Default)]
    struct CounterEntry {
        ticks: u32,
    }

    impl ContentEntry for CounterEntry {
        fn spec(&self) -> EntrySpec {
            EntrySpec::new(
                "slice_demo:counter_terminal",
                "Counter Terminal",
                FallbackChain::builder()
                    .prefer_tag("tag:terminal")
                    .floor(CorePrimitive::PropStatic),
            )
            .with_tag("terminal")
            .with_asset("assets/counter_terminal.glb")
            .with_stat("slice_demo:uptime")
        }

        fn subscriptions(&self) -> &[EventTopic] {
            &[EventTopic::TickStarted]
        }

        fn on_event(
            &mut self,
            _tick: u64,
            event: &CoreEvent,
            _query: &dyn WorldQuery,
            _store: &mut dyn RawTypedStore,
            _out: &mut TickOutput,
        ) {
            if matches!(event, CoreEvent::TickStarted(_)) {
                self.ticks += 1;
            }
        }

        fn save(&self) -> Result<Snapshot, SliceError> {
            Ok(Snapshot::new(1, self.ticks.to_le_bytes().to_vec()))
        }

        fn load(&mut self, snapshot: Snapshot) -> Result<(), SliceError> {
            if snapshot.payload.len() != 4 {
                return Err(SliceError::new("expected 4 bytes"));
            }
            self.ticks = u32::from_le_bytes(snapshot.payload.try_into().expect("4 bytes"));
            Ok(())
        }
    }

    #[test]
    fn slice_builder_combines_static_and_active_entries_with_save_load() {
        let static_spec = EntrySpec::new(
            "slice_demo:plastic_stool",
            "Plastic Stool",
            FallbackChain::builder().floor(CorePrimitive::PropStatic),
        )
        .with_tags(["furniture", "seat"]);

        let mut slice = SliceBuilder::new("slice-demo")
            .static_entry(static_spec)
            .entry(CounterEntry::default())
            .build();

        assert_eq!(slice.id(), "slice-demo");
        assert_eq!(slice.entry_count(), 2);
        assert_eq!(slice.subscriptions(), &[EventTopic::TickStarted]);

        let elems = slice.registered_elements();
        assert_eq!(elems.len(), 2);
        assert_eq!(elems[0].element_id, "slice_demo:plastic_stool");
        assert_eq!(elems[0].tags, vec!["furniture", "seat"]);
        assert_eq!(elems[1].element_id, "slice_demo:counter_terminal");
        assert_eq!(elems[1].tags, vec!["terminal"]);

        let specs = slice.entry_specs();
        assert_eq!(
            specs[1].asset_path.as_deref(),
            Some("assets/counter_terminal.glb")
        );
        assert_eq!(specs[1].declared_stats, vec!["slice_demo:uptime"]);

        // Save/load roundtrip preserves per-entry state.
        let snap = slice.save().unwrap();
        slice.load(snap).unwrap();
    }
}
