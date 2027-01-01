//! Uniform vertical slice: `slice-needs`.
//!
//! Sole authoritative owner of per-colonist [`NeedsProfile`] (Tier 2 internal state +
//! Tier 3 read-only snapshots under `"slice_needs"`). Identifies colonists strictly by
//! the typed [`TAG_ACTOR_PAWN`] tag via [`WorldQuery`], handles incoming Tier 4
//! [`ModifyNeedCmd`] contract commands, applies steady physiological decay, emits
//! [`CoreEvent::NeedChanged`], and drives baseline colonist face expressions via
//! prioritized [`CoreCommand::SetExpression`].

use std::collections::{BTreeMap, BTreeSet};

use chromaturm_slice_sdk::{
    ContractTopic, CoreCommand, CoreEvent, CorePrimitive, EXPRESSION_PRIORITY_BASELINE,
    ElementRegistration, EntityId, EventTopic, FallbackChain, ModifyNeedCmd, NeedChangedEvent,
    NeedKind, RawTypedStore, SchemaTyped, SetExpressionCmd, Slice, SliceError, Snapshot,
    TAG_ACTOR_PAWN, TickOutput, TypedStore, WorldQuery, decode_contract_commands,
};

mod state;

pub use state::{AVERAGE_MOOD_KEY, NeedsProfile, entity_needs_key};

use state::{PROFILE_ENCODED_LEN, SNAPSHOT_VERSION};

#[derive(Debug)]
pub struct NeedsSlice {
    profiles: BTreeMap<EntityId, NeedsProfile>,
    hunger_decay_per_tick: f32,
    sleep_decay_per_tick: f32,
    /// Set on `load()` / `SliceMounted` so restored baseline expressions are re-pushed
    /// to Core's expression stack after an unmount/remount or save reload.
    expression_resync_pending: bool,
}

impl Default for NeedsSlice {
    fn default() -> Self {
        Self::new(0.25, 0.15)
    }
}

impl NeedsSlice {
    pub fn new(hunger_decay_per_tick: f32, sleep_decay_per_tick: f32) -> Self {
        Self {
            profiles: BTreeMap::new(),
            hunger_decay_per_tick,
            sleep_decay_per_tick,
            expression_resync_pending: false,
        }
    }

    pub fn profile(&self, entity: EntityId) -> Option<&NeedsProfile> {
        self.profiles.get(&entity)
    }
}

impl Slice for NeedsSlice {
    fn visuals(&self) -> lib_render_desc::Visuals {
        let mut out = lib_render_desc::Visuals::default();
        crate::content::register(&mut out.prefabs);
        out
    }
    fn id(&self) -> &'static str {
        "slice-needs"
    }

    fn subscriptions(&self) -> &[EventTopic] {
        &[
            EventTopic::TickStarted,
            EventTopic::EntityLifecycle,
            EventTopic::SliceLifecycle,
        ]
    }

    fn handled_contract_commands(&self) -> &[ContractTopic] {
        const COMMANDS: &[ContractTopic] = &[ContractTopic::of_command::<ModifyNeedCmd>()];
        COMMANDS
    }

    fn registered_elements(&self) -> Vec<ElementRegistration> {
        vec![
            ElementRegistration::new(
                "slice_needs:neon_bed",
                FallbackChain::builder()
                    .prefer_tag("tag:sleep_furniture")
                    .floor(CorePrimitive::PropStatic),
            )
            .with_tag("sleep_furniture")
            .with_tag("furniture_1x2"),
        ]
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
                CoreEvent::EntitySpawned(spawned) => {
                    if query.entity_has_tag(spawned.entity, TAG_ACTOR_PAWN) {
                        self.profiles.entry(spawned.entity).or_default();
                    }
                }
                CoreEvent::EntityDespawned(id) if self.profiles.remove(id).is_some() => {
                    let _ = store.remove(entity_needs_key(*id));
                }
                CoreEvent::SliceMounted(mounted_id) if mounted_id == self.id() => {
                    self.expression_resync_pending = true;
                }
                _ => {}
            }
        }

        // On TickStarted, ensure any pre-existing pawns (e.g. after hot-mount) are tracked
        // and prune any entities that are no longer alive.
        if saw_tick_started {
            // The tag query already proves liveness. Only recheck entities
            // missing from it, since a live entity may have lost its tag.
            let live: BTreeSet<_> = query
                .entities_with_tag(TAG_ACTOR_PAWN)
                .into_iter()
                .collect();
            for &entity in &live {
                self.profiles.entry(entity).or_default();
            }
            let dead: Vec<EntityId> = self
                .profiles
                .keys()
                .copied()
                .filter(|&id| !live.contains(&id) && query.entity_transform(id).is_none())
                .collect();
            for id in dead {
                self.profiles.remove(&id);
                let _ = store.remove(entity_needs_key(id));
            }
        }

        // Apply incoming Tier 4 ModifyNeedCmd contract commands directly to our authoritative state.
        for cmd in decode_contract_commands::<ModifyNeedCmd>(events)
            .into_iter()
            .flatten()
        {
            if !self.profiles.contains_key(&cmd.entity)
                && query.entity_has_tag(cmd.entity, TAG_ACTOR_PAWN)
            {
                self.profiles.insert(cmd.entity, NeedsProfile::default());
            }
            if let Some(profile) = self.profiles.get_mut(&cmd.entity) {
                let new_value = profile.apply_delta(cmd.need, cmd.delta);
                out.push_event(CoreEvent::NeedChanged(NeedChangedEvent {
                    entity: cmd.entity,
                    need: cmd.need,
                    delta: cmd.delta,
                    new_value,
                }));
            }
        }

        // Apply steady per-tick physiological decay once per simulation tick.
        if saw_tick_started {
            for (&entity, profile) in &mut self.profiles {
                if self.hunger_decay_per_tick > 0.0 {
                    let delta = -self.hunger_decay_per_tick;
                    let new_value = profile.apply_delta(NeedKind::Hunger, delta);
                    out.push_event(CoreEvent::NeedChanged(NeedChangedEvent {
                        entity,
                        need: NeedKind::Hunger,
                        delta,
                        new_value,
                    }));
                }
                if self.sleep_decay_per_tick > 0.0 {
                    let delta = -self.sleep_decay_per_tick;
                    let new_value = profile.apply_delta(NeedKind::Sleep, delta);
                    out.push_event(CoreEvent::NeedChanged(NeedChangedEvent {
                        entity,
                        need: NeedKind::Sleep,
                        delta,
                        new_value,
                    }));
                }
            }
        }

        // Project baseline expression slots (persistent low priority) & publish read-only Tier 3 state.
        let slice_id = self.id();
        let mut writes = Vec::with_capacity(self.profiles.len());
        let force_resync = self.expression_resync_pending && saw_tick_started;
        for (&entity, profile) in &mut self.profiles {
            let next_expr = profile.derived_expression();
            if force_resync || next_expr != profile.last_expression {
                profile.last_expression = next_expr;
                out.push_command(CoreCommand::SetExpression(SetExpressionCmd::new(
                    entity,
                    next_expr,
                    EXPRESSION_PRIORITY_BASELINE,
                    0,
                    slice_id,
                )));
            }
            writes.push((entity_needs_key(entity).to_header(), profile.encode()));
        }
        store.publish_raw(writes);
        if force_resync {
            self.expression_resync_pending = false;
        }

        if !self.profiles.is_empty() {
            let avg_mood: f32 =
                self.profiles.values().map(|p| p.mood).sum::<f32>() / (self.profiles.len() as f32);
            let _ = store.set(AVERAGE_MOOD_KEY, &avg_mood);
        }

        out
    }

    fn save(&self) -> Result<Snapshot, SliceError> {
        let entry_len = 8 + PROFILE_ENCODED_LEN;
        let mut bytes = Vec::with_capacity(4 + self.profiles.len() * entry_len);
        let count = u32::try_from(self.profiles.len())
            .map_err(|_| SliceError::new("too many profiles for slice-needs snapshot"))?;
        bytes.extend_from_slice(&count.to_le_bytes());
        for (&id, profile) in &self.profiles {
            bytes.extend_from_slice(&id.to_u64().to_le_bytes());
            bytes.extend_from_slice(&profile.encode());
        }
        Ok(Snapshot::new(SNAPSHOT_VERSION, bytes))
    }

    fn load(&mut self, snapshot: Snapshot) -> Result<(), SliceError> {
        if snapshot.schema_version != SNAPSHOT_VERSION {
            return Err(SliceError::new(format!(
                "unsupported slice-needs snapshot version {}",
                snapshot.schema_version
            )));
        }
        if snapshot.payload.len() < 4 {
            return Err(SliceError::new("truncated slice-needs snapshot payload"));
        }
        let count =
            u32::from_le_bytes(snapshot.payload[0..4].try_into().expect("4 bytes")) as usize;
        let entry_len = 8 + PROFILE_ENCODED_LEN;
        let expected_len = count
            .checked_mul(entry_len)
            .and_then(|n| n.checked_add(4))
            .ok_or_else(|| SliceError::new("slice-needs snapshot count overflow"))?;
        if snapshot.payload.len() != expected_len {
            return Err(SliceError::new("corrupt slice-needs snapshot payload"));
        }
        self.profiles.clear();
        for i in 0..count {
            let o = 4 + i * entry_len;
            let id = EntityId::from_u64(u64::from_le_bytes(
                snapshot.payload[o..o + 8].try_into().expect("8 bytes"),
            ));
            let profile = NeedsProfile::decode(&snapshot.payload[o + 8..o + entry_len])
                .map_err(|err| SliceError::new(format!("corrupt NeedsProfile: {err}")))?;
            self.profiles.insert(id, profile);
        }
        // Core clears a slice's expression slots on unmount, so re-sync restored baselines next tick.
        self.expression_resync_pending = true;
        Ok(())
    }
}

#[cfg(test)]
#[path = "needs_tests.rs"]
mod tests;

mod content;
