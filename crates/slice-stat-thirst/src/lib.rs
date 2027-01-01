//! Uniform vertical slice: `slice-stat-thirst`.
//!
//! Registers the strictly typed [`THIRST`] stat (`0.0..=100.0`, default `85.0`, decay `0.6/tick`,
//! low `30.0`, critical `10.0`) with `slice-pawn-stats` via [`RegisterStatCmd`].
//! - When [`THIRST`] crosses `Low` or `Critical`, emits [`ModifyStatCmd`] on [`MOOD`]
//!   (`-10.0` / `-20.0`), demonstrating cross-slice stat composition in 1 tick.
//! - When [`CoreEvent::ItemDispensed`] delivers a drink/beverage (e.g.
//!   `slice_stat_thirst:synth_water`), refills [`THIRST`] via [`ModifyStatCmd`].
//! - Cleanly unregisters [`THIRST`] when disabled or unmounted.

use chromaturm_slice_sdk::{
    ContractTopic, CoreEvent, CorePrimitive, ElementRegistration, EventTopic, FallbackChain,
    RawTypedStore, Slice, SliceError, Snapshot, TickOutput, WorldQuery, decode_contract_events,
};
use lib_stat_contract::tags::{MOOD, THIRST};
use lib_stat_contract::{
    ModifyStatCmd, RegisterStatCmd, StatDefinition, StatThresholdCrossedEvent, StatThresholdKind,
    UnregisterStatCmd,
};

pub const SLICE_ID: &str = "slice-stat-thirst";
pub const ELEMENT_SYNTH_WATER: &str = "slice_stat_thirst:synth_water";

pub const THIRST_MIN: f32 = 0.0;
pub const THIRST_MAX: f32 = 100.0;
pub const THIRST_DEFAULT: f32 = 85.0;
pub const THIRST_DECAY_PER_TICK: f32 = 0.6;
pub const THIRST_LOW_THRESHOLD: f32 = 30.0;
pub const THIRST_CRITICAL_THRESHOLD: f32 = 10.0;
pub const THIRST_LOW_MOOD_PENALTY: f32 = -10.0;
pub const THIRST_CRITICAL_MOOD_PENALTY: f32 = -20.0;
pub const SYNTH_WATER_REFILL_DELTA: f32 = 45.0;

const SNAPSHOT_VERSION: u32 = 1;

/// Canonical [`StatDefinition`] registered by `slice-stat-thirst`.
pub fn thirst_stat_definition() -> StatDefinition {
    StatDefinition::for_key(
        THIRST,
        "Thirst",
        THIRST_MIN,
        THIRST_MAX,
        THIRST_DEFAULT,
        THIRST_DECAY_PER_TICK,
        SLICE_ID,
    )
    .with_thresholds(
        Some(THIRST_LOW_THRESHOLD),
        Some(THIRST_CRITICAL_THRESHOLD),
        None,
    )
    .with_tags(["need"])
    .with_description(
        "Hydration reserve draining steadily each tick (-0.6/tick) in the dry megablock air.",
    )
    .with_influences([
        "Crossing Low (<= 30) or Critical (<= 10) inflicts -10 / -20 Mood",
        "Synth-Water and other dispensed drinks refill +45 Thirst",
    ])
}

/// Returns an explicit [`UnregisterStatCmd`] for [`THIRST`].
pub fn unregister_thirst_command() -> UnregisterStatCmd {
    UnregisterStatCmd::new(THIRST, SLICE_ID)
}

/// Returns `true` if `item_element_id` represents a hydrating drink or beverage.
pub fn is_drink_item(query: &dyn WorldQuery, item_element_id: &str) -> bool {
    query
        .element_metadata(item_element_id)
        .tags
        .iter()
        .any(|tag| matches!(tag.as_str(), "hydrating" | "beverage" | "drink"))
}

#[derive(Debug)]
pub struct StatThirstSlice {
    registered: bool,
    pending_unregister: bool,
    refill_delta: f32,
}

impl Default for StatThirstSlice {
    fn default() -> Self {
        Self::new(SYNTH_WATER_REFILL_DELTA)
    }
}

impl StatThirstSlice {
    pub fn new(refill_delta: f32) -> Self {
        Self {
            registered: false,
            pending_unregister: false,
            refill_delta,
        }
    }

    /// Requests an explicit [`UnregisterStatCmd`] on the next tick.
    pub fn request_unregister(&mut self) {
        self.pending_unregister = true;
    }
}

impl Slice for StatThirstSlice {
    fn id(&self) -> &'static str {
        SLICE_ID
    }

    fn subscriptions(&self) -> &[EventTopic] {
        &[
            EventTopic::TickStarted,
            EventTopic::ItemDispensed,
            EventTopic::SliceLifecycle,
        ]
    }

    fn contract_subscriptions(&self) -> &[ContractTopic] {
        const SUBS: &[ContractTopic] = &[ContractTopic::of::<StatThresholdCrossedEvent>()];
        SUBS
    }

    fn registered_elements(&self) -> Vec<ElementRegistration> {
        vec![
            ElementRegistration::new(
                ELEMENT_SYNTH_WATER,
                FallbackChain::builder()
                    .prefer_tag("tag:drink")
                    .floor(CorePrimitive::ItemGeneric),
            )
            .with_tag("drink")
            .with_tag("beverage"),
        ]
    }

    fn on_tick(
        &mut self,
        _tick: u64,
        events: &[CoreEvent],
        query: &dyn WorldQuery,
        _store: &mut dyn RawTypedStore,
    ) -> TickOutput {
        let mut out = TickOutput::new();
        let mut saw_tick_started = false;

        for event in events {
            match event {
                CoreEvent::TickStarted(_) => {
                    saw_tick_started = true;
                }
                CoreEvent::SliceMounted(mounted_id)
                    if mounted_id == SLICE_ID || mounted_id == "slice-pawn-stats" =>
                {
                    self.registered = false;
                    self.pending_unregister = false;
                }
                CoreEvent::ItemDispensed(dispensed)
                    if is_drink_item(query, &dispensed.item_element_id) =>
                {
                    out.push_contract_command(&ModifyStatCmd::new(
                        dispensed.recipient,
                        THIRST,
                        self.refill_delta,
                    ));
                }
                _ => {}
            }
        }

        if saw_tick_started {
            if self.pending_unregister {
                out.push_contract_command(&unregister_thirst_command());
                self.pending_unregister = false;
                self.registered = false;
                return out;
            }
            if !self.registered {
                out.push_contract_command(&RegisterStatCmd(thirst_stat_definition()));
                self.registered = true;
            }
        }

        // Cross-slice composition: dehydration penalizes `MOOD` through `slice-pawn-stats` in 1 tick!
        for crossed in decode_contract_events::<StatThresholdCrossedEvent>(events)
            .into_iter()
            .flatten()
        {
            if !crossed.is(THIRST) {
                continue;
            }
            let mood_delta = match crossed.threshold {
                StatThresholdKind::Low => Some(THIRST_LOW_MOOD_PENALTY),
                StatThresholdKind::Critical => Some(THIRST_CRITICAL_MOOD_PENALTY),
                StatThresholdKind::High | StatThresholdKind::Recovered => None,
            };
            if let Some(delta) = mood_delta {
                out.push_contract_command(&ModifyStatCmd::new(crossed.entity, MOOD, delta));
            }
        }

        out
    }

    fn save(&self) -> Result<Snapshot, SliceError> {
        let mut out = Vec::with_capacity(6);
        out.push(u8::from(self.registered));
        out.push(u8::from(self.pending_unregister));
        out.extend_from_slice(&self.refill_delta.to_le_bytes());
        Ok(Snapshot::new(SNAPSHOT_VERSION, out))
    }

    fn load(&mut self, snapshot: Snapshot) -> Result<(), SliceError> {
        if snapshot.schema_version != SNAPSHOT_VERSION {
            return Err(SliceError::new(format!(
                "unsupported slice-stat-thirst snapshot version {}",
                snapshot.schema_version
            )));
        }
        if snapshot.payload.len() != 6 {
            return Err(SliceError::new("corrupt slice-stat-thirst snapshot length"));
        }
        self.pending_unregister = snapshot.payload[1] != 0;
        let refill = f32::from_le_bytes(snapshot.payload[2..6].try_into().expect("4 bytes"));
        if !refill.is_finite() {
            return Err(SliceError::new("non-finite refill_delta in snapshot"));
        }
        self.refill_delta = refill;
        // Re-register with ledger on next tick after mount/load.
        self.registered = false;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_registered_hydrating_tags_refill_thirst() {
        use chromaturm_core::{Simulation, SimulationConfig, SliceManifest, StagedSliceOp};
        let mut sim = Simulation::new(SimulationConfig::default());
        for source in [
            include_str!("../manifest.toml"),
            include_str!("../../slice-coffee/manifest.toml"),
            r#"
 id="slice-test"
 version="1"
 [[elements]]
 id="test:tonic"
 tags=["hydrating"]
 fallbacks=["core:item_generic"]
 [[elements]]
 id="test:water_drink_beverage"
 tags=["decoration"]
 fallbacks=["core:item_generic"]
 "#,
        ] {
            let m = SliceManifest::parse_toml(source).unwrap();
            sim.stage_queue()
                .stage_swap(vec![StagedSliceOp::MountDataOnly {
                    naming: m.naming_catalog(),
                    slice_id: m.id,
                    sha256: String::new(),
                    elements: m
                        .elements
                        .iter()
                        .map(|e| e.to_element_registration())
                        .collect(),
                }]);
        }
        sim.sim_tick();
        assert!(is_drink_item(&sim, ELEMENT_SYNTH_WATER));
        assert!(is_drink_item(&sim, "slice_coffee:canned_coffee"));
        assert!(is_drink_item(&sim, "test:tonic"));
        assert!(!is_drink_item(&sim, "test:water_drink_beverage"));
        assert!(!is_drink_item(&sim, "unknown:water"));
    }
}
