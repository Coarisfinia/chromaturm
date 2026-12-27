//! Uniform vertical slice: `slice-stat-thirst`.
//!
//! Registers the `"thirst"` stat (`0.0..=100.0`, default `85.0`, decay `0.6/tick`, low `30.0`,
//! critical `10.0`) with `slice-pawn-stats` via [`RegisterStatCmd`].
//! - When `"thirst"` crosses `Low` or `Critical`, emits [`ModifyStatCmd`] on `"mood"`
//!   (`-10.0` / `-20.0`), demonstrating cross-slice stat composition in 1 tick.
//! - When [`CoreEvent::ItemDispensed`] delivers a drink/beverage (e.g.
//!   `slice_stat_thirst:synth_water`), refills `"thirst"` via [`ModifyStatCmd`].
//! - Cleanly unregisters `"thirst"` when disabled or unmounted.

use chromaturm_slice_sdk::{
    ContractTopic, CoreEvent, CorePrimitive, ElementRegistration, EventTopic, FallbackChain,
    RawTypedStore, Slice, SliceError, Snapshot, TickOutput, WorldQuery, decode_contract_events,
};
use lib_stat_contract::{
    ModifyStatCmd, RegisterStatCmd, StatDefinition, StatThresholdCrossedEvent, StatThresholdKind,
    UnregisterStatCmd,
};

pub const SLICE_ID: &str = "slice-stat-thirst";
pub const STAT_ID_THIRST: &str = "thirst";
pub const TARGET_STAT_MOOD: &str = "mood";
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
    StatDefinition {
        stat_id: STAT_ID_THIRST.to_string(),
        display_name: "Thirst".to_string(),
        min_value: THIRST_MIN,
        max_value: THIRST_MAX,
        default_value: THIRST_DEFAULT,
        decay_per_tick: THIRST_DECAY_PER_TICK,
        low_threshold: Some(THIRST_LOW_THRESHOLD),
        critical_threshold: Some(THIRST_CRITICAL_THRESHOLD),
        high_threshold: None,
        owner_slice: SLICE_ID.to_string(),
        tags: vec!["need".to_string()],
    }
}

/// Returns an explicit [`UnregisterStatCmd`] for `"thirst"`.
pub fn unregister_thirst_command() -> UnregisterStatCmd {
    UnregisterStatCmd {
        stat_id: STAT_ID_THIRST.to_string(),
        owner_slice: SLICE_ID.to_string(),
    }
}

/// Returns `true` if `item_element_id` represents a hydrating drink or beverage.
pub fn is_drink_item(item_element_id: &str) -> bool {
    if item_element_id == ELEMENT_SYNTH_WATER {
        return true;
    }
    let lower = item_element_id.to_ascii_lowercase();
    lower.contains("water") || lower.contains("drink") || lower.contains("beverage")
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
        _query: &dyn WorldQuery,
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
                    if is_drink_item(&dispensed.item_element_id) =>
                {
                    out.push_contract_command(&ModifyStatCmd {
                        entity: dispensed.recipient,
                        stat_id: STAT_ID_THIRST.to_string(),
                        delta: self.refill_delta,
                    });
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

        // Cross-slice composition: dehydration penalizes `"mood"` through `slice-pawn-stats` in 1 tick!
        for crossed in decode_contract_events::<StatThresholdCrossedEvent>(events)
            .into_iter()
            .flatten()
        {
            if crossed.stat_id != STAT_ID_THIRST {
                continue;
            }
            let mood_delta = match crossed.threshold {
                StatThresholdKind::Low => Some(THIRST_LOW_MOOD_PENALTY),
                StatThresholdKind::Critical => Some(THIRST_CRITICAL_MOOD_PENALTY),
                StatThresholdKind::High | StatThresholdKind::Recovered => None,
            };
            if let Some(delta) = mood_delta {
                out.push_contract_command(&ModifyStatCmd {
                    entity: crossed.entity,
                    stat_id: TARGET_STAT_MOOD.to_string(),
                    delta,
                });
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
    fn drink_item_matcher_recognizes_synth_water_and_beverages() {
        assert!(is_drink_item(ELEMENT_SYNTH_WATER));
        assert!(is_drink_item("slice_bar:neon_drink"));
        assert!(is_drink_item("slice_cafe:hot_beverage"));
        assert!(!is_drink_item("slice_faulty_vending:synth_noodles"));
    }
}
