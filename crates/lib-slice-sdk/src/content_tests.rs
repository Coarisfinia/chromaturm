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
