//! Uniform vertical slice: `slice-stat-baseline`.
//!
//! Sole authoritative owner of Chromaturm's 3-stat baseline triangle, built with co-located
//! pure-Rust [`ContentEntry`] + [`SliceBuilder`] + strictly typed [`StatKey<S>`]:
//! - **`BANDWIDTH`** (`"slice_stat_baseline:bandwidth"`) — cognitive/neural/tech/social throughput
//! - **`TEMPO`** (`"slice_stat_baseline:tempo"`) — physical pace, reflexes, work & movement cadence
//! - **`STABILITY`** (`"slice_stat_baseline:stability"`) — mental & physical resilience against stress,
//!   acid rain, withdrawal, and cyberpsychosis
//!
//! All three baseline stats register with `slice-pawn-stats` on mount (`0.0..=30.0`, default
//! `15.0`, `decay_per_tick = 0.0`, `low: 6.0`, `critical: 3.0`), cleanly unregister on unmount,
//! and support lossless `save()`/`load()`. Advanced late-game modifiers may raise the ceiling
//! past `30.0` via `ApplyStatModifierCmd::with_max_delta`.

use chromaturm_slice_sdk::{
    BuiltSlice, ContentEntry, CoreEvent, CorePrimitive, EntrySpec, EventTopic, FallbackChain,
    RawTypedStore, SliceBuilder, SliceError, Snapshot, TickOutput, WorldQuery,
};
use lib_stat_contract::tags::{BANDWIDTH, STABILITY, TEMPO};
use lib_stat_contract::{RegisterStatCmd, UnregisterStatCmd};

pub const SLICE_ID: &str = "slice-stat-baseline";
pub const ELEMENT_PAWN_BASELINE: &str = "slice_stat_baseline:pawn_baseline";

pub const BASELINE_MIN: f32 = 0.0;
pub const BASELINE_MAX: f32 = 30.0;
pub const BASELINE_DEFAULT: f32 = 15.0;
pub const BASELINE_DECAY_PER_TICK: f32 = 0.0;
pub const BASELINE_LOW_THRESHOLD: f32 = 6.0;
pub const BASELINE_CRITICAL_THRESHOLD: f32 = 3.0;

const ENTRY_SNAPSHOT_VERSION: u32 = 1;

/// Co-located pure-Rust [`ContentEntry`] registering Chromaturm's 3-stat baseline triangle.
#[derive(Debug, Default)]
pub struct BaselineStatsEntry {
    registered: bool,
    pending_unregister: bool,
}

impl BaselineStatsEntry {
    pub fn new() -> Self {
        Self::default()
    }

    /// Requests explicit stat unregistration on the next tick.
    pub fn request_unregister(&mut self) {
        self.pending_unregister = true;
    }

    fn emit_registrations(&self, out: &mut TickOutput) {
        out.push_contract_command(
            &RegisterStatCmd::for_key(
                BANDWIDTH,
                "Bandwidth",
                BASELINE_MIN,
                BASELINE_MAX,
                BASELINE_DEFAULT,
                BASELINE_DECAY_PER_TICK,
                SLICE_ID,
            )
            .with_thresholds(
                Some(BASELINE_LOW_THRESHOLD),
                Some(BASELINE_CRITICAL_THRESHOLD),
                None,
            )
            .with_tags(["baseline"])
            .with_description(
                "Cognitive, neural, and social-net throughput governing hacking, tech diagnostics, and complex enclave jobs.",
            )
            .with_influences([
                "Heavy implants like Dermal Nanomesh draw -3 Bandwidth in exchange for Stability",
                "Base cap 30; neural overclock decks can push the ceiling into 30+ territory",
            ]),
        );
        out.push_contract_command(
            &RegisterStatCmd::for_key(
                TEMPO,
                "Tempo",
                BASELINE_MIN,
                BASELINE_MAX,
                BASELINE_DEFAULT,
                BASELINE_DECAY_PER_TICK,
                SLICE_ID,
            )
            .with_thresholds(
                Some(BASELINE_LOW_THRESHOLD),
                Some(BASELINE_CRITICAL_THRESHOLD),
                None,
            )
            .with_tags(["baseline"])
            .with_description(
                "Physical pace, reflex latency, and work-cadence speed across tower corridors and fabrication rigs.",
            )
            .with_influences([
                "Canned Synth-Coffee spikes +4 Tempo at the cost of -3 Stability",
                "Base cap 30; synaptic overclock modifiers can break past 30+",
            ]),
        );
        out.push_contract_command(
            &RegisterStatCmd::for_key(
                STABILITY,
                "Stability",
                BASELINE_MIN,
                BASELINE_MAX,
                BASELINE_DEFAULT,
                BASELINE_DECAY_PER_TICK,
                SLICE_ID,
            )
            .with_thresholds(
                Some(BASELINE_LOW_THRESHOLD),
                Some(BASELINE_CRITICAL_THRESHOLD),
                None,
            )
            .with_tags(["baseline"])
            .with_description(
                "Mental and somatic resilience against acid-rain stress, stimulant crashes, and cyberpsychosis.",
            )
            .with_influences([
                "Dermal Nanomesh reinforces +5 Stability (-3 Bandwidth tradeoff)",
                "Canned Synth-Coffee jitters drain -3 Stability while boosting Tempo",
            ]),
        );
    }
}

impl ContentEntry for BaselineStatsEntry {
    fn spec(&self) -> EntrySpec {
        EntrySpec::new(
            ELEMENT_PAWN_BASELINE,
            "Pawn 3-Stat Baseline Profile",
            FallbackChain::builder().floor(CorePrimitive::PropStatic),
        )
        .with_tags(["stat_baseline", "pawn_profile"])
        .with_stat(BANDWIDTH.canonical_name())
        .with_stat(TEMPO.canonical_name())
        .with_stat(STABILITY.canonical_name())
    }

    fn subscriptions(&self) -> &[EventTopic] {
        &[EventTopic::TickStarted, EventTopic::SliceLifecycle]
    }

    fn on_event(
        &mut self,
        _tick: u64,
        event: &CoreEvent,
        _query: &dyn WorldQuery,
        _store: &mut dyn RawTypedStore,
        _out: &mut TickOutput,
    ) {
        if let CoreEvent::SliceMounted(mounted_id) = event
            && (mounted_id == SLICE_ID || mounted_id == "slice-pawn-stats")
        {
            self.registered = false;
            self.pending_unregister = false;
        }
    }

    fn on_tick(
        &mut self,
        _tick: u64,
        events: &[CoreEvent],
        _query: &dyn WorldQuery,
        _store: &mut dyn RawTypedStore,
        out: &mut TickOutput,
    ) {
        let saw_tick_started = events
            .iter()
            .any(|e| matches!(e, CoreEvent::TickStarted(_)));
        if !saw_tick_started {
            return;
        }

        if self.pending_unregister {
            out.push_contract_command(&UnregisterStatCmd::new(BANDWIDTH, SLICE_ID));
            out.push_contract_command(&UnregisterStatCmd::new(TEMPO, SLICE_ID));
            out.push_contract_command(&UnregisterStatCmd::new(STABILITY, SLICE_ID));
            self.pending_unregister = false;
            self.registered = false;
            return;
        }

        if !self.registered {
            self.emit_registrations(out);
            self.registered = true;
        }
    }

    fn save(&self) -> Result<Snapshot, SliceError> {
        Ok(Snapshot::new(
            ENTRY_SNAPSHOT_VERSION,
            vec![u8::from(self.registered), u8::from(self.pending_unregister)],
        ))
    }

    fn load(&mut self, snapshot: Snapshot) -> Result<(), SliceError> {
        if snapshot.schema_version != ENTRY_SNAPSHOT_VERSION {
            return Err(SliceError::new(format!(
                "unsupported slice-stat-baseline snapshot version {}",
                snapshot.schema_version
            )));
        }
        if snapshot.payload.len() != 2 {
            return Err(SliceError::new(
                "corrupt slice-stat-baseline snapshot length",
            ));
        }
        self.pending_unregister = snapshot.payload[1] != 0;
        self.registered = false;
        Ok(())
    }
}

/// Builds the ready-to-mount `slice-stat-baseline` [`BuiltSlice`] using [`SliceBuilder`].
pub fn build_baseline_stats_slice() -> BuiltSlice {
    SliceBuilder::new(SLICE_ID)
        .entry(BaselineStatsEntry::new())
        .build()
}

#[cfg(test)]
mod tests {
    use super::*;
    use chromaturm_slice_sdk::Slice;

    #[test]
    fn baseline_stats_slice_exposes_spec_and_canonical_stat_keys() {
        let slice = build_baseline_stats_slice();
        assert_eq!(slice.id(), SLICE_ID);
        let elems = slice.registered_elements();
        assert_eq!(elems.len(), 1);
        assert_eq!(elems[0].element_id, ELEMENT_PAWN_BASELINE);
        let specs = slice.entry_specs();
        assert_eq!(specs.len(), 1);
        assert_eq!(
            specs[0].declared_stats,
            vec![
                "slice_stat_baseline:bandwidth",
                "slice_stat_baseline:tempo",
                "slice_stat_baseline:stability",
            ]
        );
    }

    #[test]
    fn baseline_stats_entry_save_load_roundtrip_and_rejects_corrupt_snapshots() {
        let mut entry = BaselineStatsEntry::new();
        entry.request_unregister();
        let snap = entry.save().expect("save succeeds");

        let mut restored = BaselineStatsEntry::new();
        restored.load(snap).expect("load succeeds");
        assert!(restored.pending_unregister);
        assert!(!restored.registered);

        assert!(restored.load(Snapshot::new(99, vec![0, 0])).is_err());
        assert!(
            restored
                .load(Snapshot::new(ENTRY_SNAPSHOT_VERSION, vec![0]))
                .is_err()
        );
    }
}
