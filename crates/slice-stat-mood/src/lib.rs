//! Uniform vertical slice: `slice-stat-mood`.
//!
//! Registers the strictly typed [`MOOD`] stat (`0.0..=100.0`, default `75.0`, low `35.0`,
//! critical `15.0`, high `80.0`, decay `0.0`) with `slice-pawn-stats` via [`RegisterStatCmd`],
//! subscribes to [`StatChangedEvent`] and [`StatThresholdCrossedEvent`], and drives baseline
//! pawn [`ExpressionId`] slots (`Happy` >= 80, `Neutral` 35..80, `Annoyed` < 35) with clean
//! unmount/remount resync.

use std::collections::BTreeMap;

use chromaturm_slice_sdk::{
    ContractTopic, CoreCommand, CoreEvent, EXPRESSION_PRIORITY_BASELINE, EntityId, EventTopic,
    ExpressionId, RawTypedStore, SetExpressionCmd, Slice, SliceError, Snapshot, TAG_ACTOR_PAWN,
    TickOutput, TypedStore, WorldQuery, decode_contract_events,
};
use lib_stat_contract::tags::MOOD;
use lib_stat_contract::{
    RegisterStatCmd, StatChangedEvent, StatDefinition, StatThresholdCrossedEvent,
    UnregisterStatCmd, entity_stat_snapshot_key,
};

pub const SLICE_ID: &str = "slice-stat-mood";
pub const MOOD_MIN: f32 = 0.0;
pub const MOOD_MAX: f32 = 100.0;
pub const MOOD_DEFAULT: f32 = 75.0;
pub const MOOD_LOW_THRESHOLD: f32 = 35.0;
pub const MOOD_CRITICAL_THRESHOLD: f32 = 15.0;
pub const MOOD_HIGH_THRESHOLD: f32 = 80.0;
pub const MOOD_DECAY_PER_TICK: f32 = 0.0;

const SNAPSHOT_VERSION: u32 = 1;

/// Canonical [`StatDefinition`] registered by `slice-stat-mood`.
pub fn mood_stat_definition() -> StatDefinition {
    StatDefinition::for_key(
        MOOD,
        "Mood",
        MOOD_MIN,
        MOOD_MAX,
        MOOD_DEFAULT,
        MOOD_DECAY_PER_TICK,
        SLICE_ID,
    )
    .with_thresholds(
        Some(MOOD_LOW_THRESHOLD),
        Some(MOOD_CRITICAL_THRESHOLD),
        Some(MOOD_HIGH_THRESHOLD),
    )
    .with_tags(["need"])
    .with_description(
        "Emotional morale driving baseline visor expression (Happy >= 80, Neutral 35-79, Annoyed < 35).",
    )
    .with_influences([
        "Low/Critical Thirst penalizes Mood (-10 / -20)",
        "Canned Synth-Coffee lifts Mood by +12 during buzz window",
        "Faulty vending shocks and acid-rain exposure drag Mood down",
    ])
}

/// Derives baseline pawn expression from the current [`MOOD`] value.
pub fn expression_for_mood(value: f32) -> ExpressionId {
    if value >= MOOD_HIGH_THRESHOLD {
        ExpressionId::Happy
    } else if value < MOOD_LOW_THRESHOLD {
        ExpressionId::Annoyed
    } else {
        ExpressionId::Neutral
    }
}

/// Returns an explicit [`UnregisterStatCmd`] for [`MOOD`].
pub fn unregister_mood_command() -> UnregisterStatCmd {
    UnregisterStatCmd::new(MOOD, SLICE_ID)
}

#[derive(Debug, Default)]
pub struct StatMoodSlice {
    registered: bool,
    last_expressions: BTreeMap<EntityId, ExpressionId>,
    expression_resync_pending: bool,
}

impl StatMoodSlice {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn last_expression(&self, entity: EntityId) -> Option<ExpressionId> {
        self.last_expressions.get(&entity).copied()
    }

    fn apply_expression_for_value(
        &mut self,
        entity: EntityId,
        mood_value: f32,
        force_emit: bool,
        out: &mut TickOutput,
    ) {
        let next_expr = expression_for_mood(mood_value);
        let changed = self.last_expressions.get(&entity).copied() != Some(next_expr);
        if force_emit || changed {
            self.last_expressions.insert(entity, next_expr);
            out.push_command(CoreCommand::SetExpression(SetExpressionCmd::new(
                entity,
                next_expr,
                EXPRESSION_PRIORITY_BASELINE,
                0,
                SLICE_ID,
            )));
        }
    }
}

impl Slice for StatMoodSlice {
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

    fn contract_subscriptions(&self) -> &[ContractTopic] {
        const SUBS: &[ContractTopic] = &[
            ContractTopic::of::<StatChangedEvent>(),
            ContractTopic::of::<StatThresholdCrossedEvent>(),
        ];
        SUBS
    }

    fn on_tick(
        &mut self,
        _tick: u64,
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
                CoreEvent::EntityDespawned(id) => {
                    self.last_expressions.remove(id);
                }
                CoreEvent::SliceMounted(mounted_id)
                    if mounted_id == SLICE_ID || mounted_id == "slice-pawn-stats" =>
                {
                    self.registered = false;
                    self.expression_resync_pending = true;
                }
                _ => {}
            }
        }

        // Register `MOOD` with `slice-pawn-stats` on initial mount or ledger remount.
        if !self.registered && saw_tick_started {
            out.push_contract_command(&RegisterStatCmd(mood_stat_definition()));
            self.registered = true;
        }

        // Prune dead entities & resync baseline expressions after mount/load.
        if saw_tick_started {
            let pawns = query.entities_with_tag(TAG_ACTOR_PAWN);
            self.last_expressions.retain(|&id, _| {
                pawns.binary_search(&id).is_ok() || query.entity_transform(id).is_some()
            });

            if self.expression_resync_pending {
                let mut all_synced_from_live = true;
                for entity in pawns {
                    let mood_val = store
                        .get(entity_stat_snapshot_key(entity))
                        .ok()
                        .flatten()
                        .and_then(|snap| snap.effective(MOOD));
                    if let Some(val) = mood_val {
                        self.apply_expression_for_value(entity, val, true, &mut out);
                    } else {
                        // Ledger has not yet committed the freshly registered `MOOD` value;
                        // reconcile against `MOOD_DEFAULT` now (never stale pre-unmount state)
                        // and keep resync pending until the live snapshot is observed.
                        self.apply_expression_for_value(entity, MOOD_DEFAULT, true, &mut out);
                        all_synced_from_live = false;
                    }
                }
                if all_synced_from_live {
                    self.expression_resync_pending = false;
                }
            }
        }

        // Drive expressions from live `MOOD` change events (resolves same-tick!).
        for changed in decode_contract_events::<StatChangedEvent>(events)
            .into_iter()
            .flatten()
        {
            if changed.is(MOOD) {
                self.apply_expression_for_value(changed.entity, changed.new_value, false, &mut out);
            }
        }

        // Also handle threshold-crossed events in case a consumer only receives threshold updates.
        for crossed in decode_contract_events::<StatThresholdCrossedEvent>(events)
            .into_iter()
            .flatten()
        {
            if crossed.is(MOOD) {
                self.apply_expression_for_value(crossed.entity, crossed.value, false, &mut out);
            }
        }

        out
    }

    fn save(&self) -> Result<Snapshot, SliceError> {
        let count = u32::try_from(self.last_expressions.len())
            .map_err(|_| SliceError::new("too many entities for slice-stat-mood snapshot"))?;
        let mut out = Vec::with_capacity(5 + self.last_expressions.len() * 9);
        out.push(u8::from(self.registered));
        out.extend_from_slice(&count.to_le_bytes());
        for (&entity, &expr) in &self.last_expressions {
            out.extend_from_slice(&entity.to_u64().to_le_bytes());
            out.push(expr as u8);
        }
        Ok(Snapshot::new(SNAPSHOT_VERSION, out))
    }

    fn load(&mut self, snapshot: Snapshot) -> Result<(), SliceError> {
        if snapshot.schema_version != SNAPSHOT_VERSION {
            return Err(SliceError::new(format!(
                "unsupported slice-stat-mood snapshot version {}",
                snapshot.schema_version
            )));
        }
        if snapshot.payload.len() < 5 {
            return Err(SliceError::new("truncated slice-stat-mood snapshot"));
        }
        let count =
            u32::from_le_bytes(snapshot.payload[1..5].try_into().expect("4 bytes")) as usize;
        let expected_len = count
            .checked_mul(9)
            .and_then(|n| n.checked_add(5))
            .ok_or_else(|| SliceError::new("slice-stat-mood snapshot length overflow"))?;
        if snapshot.payload.len() != expected_len {
            return Err(SliceError::new("corrupt slice-stat-mood snapshot length"));
        }
        self.last_expressions.clear();
        for i in 0..count {
            let o = 5 + i * 9;
            let entity = EntityId::from_u64(u64::from_le_bytes(
                snapshot.payload[o..o + 8].try_into().expect("8 bytes"),
            ));
            let expr = ExpressionId::from_u8(snapshot.payload[o + 8])
                .map_err(|e| SliceError::new(format!("corrupt ExpressionId: {e}")))?;
            self.last_expressions.insert(entity, expr);
        }
        // Re-register with ledger and re-push baseline expressions on next tick after mount/load.
        self.registered = false;
        self.expression_resync_pending = true;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mood_expression_bands_match_thresholds() {
        assert_eq!(expression_for_mood(100.0), ExpressionId::Happy);
        assert_eq!(expression_for_mood(80.0), ExpressionId::Happy);
        assert_eq!(expression_for_mood(79.9), ExpressionId::Neutral);
        assert_eq!(expression_for_mood(35.0), ExpressionId::Neutral);
        assert_eq!(expression_for_mood(34.9), ExpressionId::Annoyed);
        assert_eq!(expression_for_mood(0.0), ExpressionId::Annoyed);
    }
}
