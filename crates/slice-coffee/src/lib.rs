//! Uniform vertical slice: `slice-coffee`.
//!
//! Built with co-located pure-Rust [`ContentEntry`] + [`SliceBuilder`] + strictly typed
//! [`StatKey<S>`] + CC0 1.0 Public Domain `.glb` beverage can (`assets/canned_coffee.glb`):
//! - Defines `define_stat_tag!(pub struct Caffeinated = "slice_coffee:caffeinated");`
//!   (`0.0..=100.0`, default `0.0`, `decay_per_tick: 1.0`, `low: 15.0`, `high: 50.0`).
//! - Declares `slice_coffee:canned_coffee` (`ContentEntry`, fallback to `CorePrimitive::ItemGeneric`,
//!   asset `"assets/canned_coffee.glb"`).
//! - On `CoreEvent::ItemDispensed` for `slice_coffee:canned_coffee`:
//!   - Adds `+60.0` to `CAFFEINATED`
//!   - Applies temporary TTL tradeoff modifiers: `+4.0` `TEMPO`, `-3.0` `STABILITY`, and `+12.0` `MOOD`
//!   - Sets `ExpressionId::Caffeinated`
//! - Cleanly unregisters `CAFFEINATED` and strips modifiers when `slice-coffee` is disabled/unmounted.

use chromaturm_slice_sdk::{
    BuiltSlice, ContentEntry, CoreCommand, CoreEvent, CorePrimitive, EXPRESSION_PRIORITY_ACUTE,
    EntrySpec, EventTopic, ExpressionId, FallbackChain, RawTypedStore, SetExpressionCmd,
    SliceBuilder, SliceError, Snapshot, TickOutput, WorldQuery,
};
use lib_stat_contract::tags::{MOOD, STABILITY, TEMPO};
use lib_stat_contract::{
    ApplyStatModifierCmd, ModifyStatCmd, RegisterStatCmd, StatKey, StatTag, UnregisterStatCmd,
    define_stat_tag,
};

pub const SLICE_ID: &str = "slice-coffee";
pub const ELEMENT_CANNED_COFFEE: &str = "slice_coffee:canned_coffee";
pub const ASSET_CANNED_COFFEE: &str = "assets/canned_coffee.glb";

pub const MODIFIER_CAFFEINE_TEMPO: &str = "caffeine_tempo_jolt";
pub const MODIFIER_CAFFEINE_STABILITY: &str = "caffeine_jitter";
pub const MODIFIER_CAFFEINE_MOOD: &str = "caffeine_buzz";

pub const CAFFEINATED_MIN: f32 = 0.0;
pub const CAFFEINATED_MAX: f32 = 100.0;
pub const CAFFEINATED_DEFAULT: f32 = 0.0;
pub const CAFFEINATED_DECAY_PER_TICK: f32 = 1.0;
pub const CAFFEINATED_LOW_THRESHOLD: f32 = 15.0;
pub const CAFFEINATED_HIGH_THRESHOLD: f32 = 50.0;

pub const COFFEE_CAFFEINE_SPIKE: f32 = 60.0;
pub const COFFEE_TEMPO_BONUS: f32 = 4.0;
pub const COFFEE_STABILITY_PENALTY: f32 = -3.0;
pub const COFFEE_MOOD_BONUS: f32 = 12.0;
pub const COFFEE_MODIFIER_TTL_TICKS: u32 = 20;
pub const COFFEE_EXPRESSION_TTL_TICKS: u32 = 20;

const ENTRY_SNAPSHOT_VERSION: u32 = 1;

define_stat_tag!(
    /// Colonist caffeine buzz level (`0.0..=100.0`, decays `1.0/tick`).
    pub struct Caffeinated = "slice_coffee:caffeinated"
);

/// Zero-sized compile-time typed key for [`Caffeinated`].
pub const CAFFEINATED: StatKey<Caffeinated> = StatKey::new();

/// Co-located pure-Rust [`ContentEntry`] for `slice_coffee:canned_coffee`.
#[derive(Debug, Default)]
pub struct CannedCoffeeEntry {
    registered: bool,
    pending_unregister: bool,
}

impl CannedCoffeeEntry {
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
                CAFFEINATED,
                "Caffeinated",
                CAFFEINATED_MIN,
                CAFFEINATED_MAX,
                CAFFEINATED_DEFAULT,
                CAFFEINATED_DECAY_PER_TICK,
                SLICE_ID,
            )
            .with_thresholds(
                Some(CAFFEINATED_LOW_THRESHOLD),
                None,
                Some(CAFFEINATED_HIGH_THRESHOLD),
            )
            .with_tags(["stimulant"])
            .with_description(
                "Active synth-caffeine rush from street vending cans; decays steadily (-1.0/tick).",
            )
            .with_influences([
                "Drinking Canned Synth-Coffee applies +4 Tempo, -3 Stability, +12 Mood (20 ticks)",
                "Sets acute Caffeinated visor expression while active",
            ]),
        );
    }
}

impl ContentEntry for CannedCoffeeEntry {
    fn spec(&self) -> EntrySpec {
        EntrySpec::new(
            ELEMENT_CANNED_COFFEE,
            "Canned Synth-Coffee",
            FallbackChain::builder()
                .prefer_tag("tag:drink")
                .floor(CorePrimitive::ItemGeneric),
        )
        .with_tags(["drink", "beverage", "coffee", "stimulant"])
        .with_asset(ASSET_CANNED_COFFEE)
        .with_stat(Caffeinated::CANONICAL_NAME)
    }

    fn subscriptions(&self) -> &[EventTopic] {
        &[
            EventTopic::TickStarted,
            EventTopic::ItemDispensed,
            EventTopic::SliceLifecycle,
        ]
    }

    fn on_event(
        &mut self,
        _tick: u64,
        event: &CoreEvent,
        _query: &dyn WorldQuery,
        _store: &mut dyn RawTypedStore,
        out: &mut TickOutput,
    ) {
        match event {
            CoreEvent::SliceMounted(mounted_id)
                if mounted_id == SLICE_ID || mounted_id == "slice-pawn-stats" =>
            {
                self.registered = false;
                self.pending_unregister = false;
            }
            CoreEvent::ItemDispensed(dispensed)
                if dispensed.item_element_id == ELEMENT_CANNED_COFFEE =>
            {
                let pawn = dispensed.recipient;
                out.push_contract_command(&ModifyStatCmd::new(
                    pawn,
                    CAFFEINATED,
                    COFFEE_CAFFEINE_SPIKE,
                ));
                out.push_contract_command(&ApplyStatModifierCmd::new(
                    pawn,
                    TEMPO,
                    MODIFIER_CAFFEINE_TEMPO,
                    COFFEE_TEMPO_BONUS,
                    Some(COFFEE_MODIFIER_TTL_TICKS),
                    SLICE_ID,
                ));
                out.push_contract_command(&ApplyStatModifierCmd::new(
                    pawn,
                    STABILITY,
                    MODIFIER_CAFFEINE_STABILITY,
                    COFFEE_STABILITY_PENALTY,
                    Some(COFFEE_MODIFIER_TTL_TICKS),
                    SLICE_ID,
                ));
                out.push_contract_command(&ApplyStatModifierCmd::new(
                    pawn,
                    MOOD,
                    MODIFIER_CAFFEINE_MOOD,
                    COFFEE_MOOD_BONUS,
                    Some(COFFEE_MODIFIER_TTL_TICKS),
                    SLICE_ID,
                ));
                out.push_command(CoreCommand::SetExpression(SetExpressionCmd::new(
                    pawn,
                    ExpressionId::Caffeinated,
                    EXPRESSION_PRIORITY_ACUTE,
                    COFFEE_EXPRESSION_TTL_TICKS,
                    SLICE_ID,
                )));
            }
            _ => {}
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
            out.push_contract_command(&UnregisterStatCmd::new(CAFFEINATED, SLICE_ID));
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
                "unsupported slice-coffee snapshot version {}",
                snapshot.schema_version
            )));
        }
        if snapshot.payload.len() != 2 {
            return Err(SliceError::new("corrupt slice-coffee snapshot length"));
        }
        self.pending_unregister = snapshot.payload[1] != 0;
        self.registered = false;
        Ok(())
    }
}

/// Builds the ready-to-mount `slice-coffee` [`BuiltSlice`] using [`SliceBuilder`].
pub fn build_coffee_slice() -> BuiltSlice {
    SliceBuilder::new(SLICE_ID)
        .entry(CannedCoffeeEntry::new())
        .build()
}

#[cfg(test)]
mod tests {
    use super::*;
    use chromaturm_slice_sdk::Slice;

    #[test]
    fn coffee_slice_exposes_colocated_spec_asset_and_stat_key() {
        let slice = build_coffee_slice();
        assert_eq!(slice.id(), SLICE_ID);
        let elems = slice.registered_elements();
        assert_eq!(elems.len(), 1);
        assert_eq!(elems[0].element_id, ELEMENT_CANNED_COFFEE);
        let specs = slice.entry_specs();
        assert_eq!(specs[0].asset_path.as_deref(), Some(ASSET_CANNED_COFFEE));
        assert_eq!(CAFFEINATED.canonical_name(), "slice_coffee:caffeinated");
    }
}
