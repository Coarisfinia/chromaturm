//! Uniform vertical slice: `slice-needs`.
//!
//! Tracks per-pawn `NeedsProfile` in Tier 2 slice-owned state, applies gradual
//! per-tick need decay, and projects mood/fatigue directly onto the pawn's
//! 2D face-atlas expression slot via [`CoreCommand::SetExpression`].

use std::collections::BTreeMap;

use chromaturm_slice_sdk::{
    CoreCommand, CoreEvent, CorePrimitive, ElementRegistration, EntityId, EventTopic,
    ExpressionChangedEvent, ExpressionId, FallbackChain, ModifyNeedCmd, NeedKind, RawTypedStore,
    Slice, SliceError, Snapshot, TickOutput, TypedKey, TypedStore,
};

/// Tier 3 shared telemetry key storing the average mood across active colonists.
pub const AVERAGE_MOOD_KEY: TypedKey<f32> = TypedKey::new("slice_needs", 1);

/// Tier 2 slice-owned needs state for one colonist.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NeedsProfile {
    pub hunger: f32,
    pub sleep: f32,
    pub entertainment: f32,
    pub mood: f32,
    pub last_expression: ExpressionId,
}

impl Default for NeedsProfile {
    fn default() -> Self {
        Self {
            hunger: 100.0,
            sleep: 100.0,
            entertainment: 100.0,
            mood: 100.0,
            last_expression: ExpressionId::Neutral,
        }
    }
}

impl NeedsProfile {
    pub fn derived_expression(&self) -> Option<ExpressionId> {
        if self.mood < 50.0 {
            Some(ExpressionId::Annoyed)
        } else if self.sleep < 30.0 {
            Some(ExpressionId::Exhausted)
        } else if self.mood >= 85.0 {
            Some(ExpressionId::Happy)
        } else {
            None
        }
    }
}

#[derive(Debug)]
pub struct NeedsSlice {
    profiles: BTreeMap<EntityId, NeedsProfile>,
    hunger_decay_per_tick: f32,
    sleep_decay_per_tick: f32,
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
        }
    }

    pub fn profile(&self, entity: EntityId) -> Option<&NeedsProfile> {
        self.profiles.get(&entity)
    }
}

impl Slice for NeedsSlice {
    fn id(&self) -> &'static str {
        "slice-needs"
    }

    fn subscriptions(&self) -> &[EventTopic] {
        &[
            EventTopic::TickStarted,
            EventTopic::EntityLifecycle,
            EventTopic::NeedChanged,
            EventTopic::ExpressionChanged,
        ]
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
        store: &mut dyn RawTypedStore,
    ) -> TickOutput {
        let mut out = TickOutput::new();

        for event in events {
            match event {
                CoreEvent::EntitySpawned(spawned) => {
                    if spawned.element_id.contains("pawn") || spawned.element_id.contains("runner")
                    {
                        self.profiles.entry(spawned.entity).or_default();
                    }
                }
                CoreEvent::EntityDespawned(id) => {
                    self.profiles.remove(id);
                }
                CoreEvent::ExpressionChanged(expr) => {
                    if let Some(profile) = self.profiles.get_mut(&expr.entity) {
                        profile.last_expression = expr.expression;
                    }
                }
                CoreEvent::NeedChanged(changed) => {
                    if let Some(profile) = self.profiles.get_mut(&changed.entity) {
                        match changed.need {
                            NeedKind::Hunger => profile.hunger = changed.new_value,
                            NeedKind::Sleep => profile.sleep = changed.new_value,
                            NeedKind::Entertainment => profile.entertainment = changed.new_value,
                            NeedKind::Mood => profile.mood = changed.new_value,
                            _ => {}
                        }
                        if let Some(next_expr) = profile.derived_expression()
                            && next_expr != profile.last_expression
                        {
                            profile.last_expression = next_expr;
                            out.push_command(CoreCommand::SetExpression(ExpressionChangedEvent {
                                entity: changed.entity,
                                expression: next_expr,
                            }));
                        }
                    }
                }
                _ => {}
            }
        }

        // Apply steady per-tick physiological decay to tracked colonists.
        for &entity in self.profiles.keys() {
            if self.hunger_decay_per_tick > 0.0 {
                out.push_command(CoreCommand::ModifyNeed(ModifyNeedCmd {
                    entity,
                    need: NeedKind::Hunger,
                    delta: -self.hunger_decay_per_tick,
                }));
            }
            if self.sleep_decay_per_tick > 0.0 {
                out.push_command(CoreCommand::ModifyNeed(ModifyNeedCmd {
                    entity,
                    need: NeedKind::Sleep,
                    delta: -self.sleep_decay_per_tick,
                }));
            }
        }

        if !self.profiles.is_empty() {
            let avg_mood: f32 = self.profiles.values().map(|p| p.mood).sum::<f32>()
                / (self.profiles.len() as f32);
            let _ = store.set(AVERAGE_MOOD_KEY, &avg_mood);
        }

        out
    }

    fn save(&self) -> Result<Snapshot, SliceError> {
        let mut bytes = Vec::with_capacity(4 + self.profiles.len() * 24);
        bytes.extend_from_slice(&(self.profiles.len() as u32).to_le_bytes());
        for (&id, profile) in &self.profiles {
            bytes.extend_from_slice(&id.to_u64().to_le_bytes());
            bytes.extend_from_slice(&profile.hunger.to_le_bytes());
            bytes.extend_from_slice(&profile.sleep.to_le_bytes());
            bytes.extend_from_slice(&profile.entertainment.to_le_bytes());
            bytes.extend_from_slice(&profile.mood.to_le_bytes());
        }
        Ok(Snapshot::new(1, bytes))
    }

    fn load(&mut self, snapshot: Snapshot) -> Result<(), SliceError> {
        if snapshot.schema_version != 1 {
            return Err(SliceError::new(format!(
                "unsupported slice-needs snapshot version {}",
                snapshot.schema_version
            )));
        }
        if snapshot.payload.len() < 4 {
            return Ok(());
        }
        let count = u32::from_le_bytes(snapshot.payload[0..4].try_into().unwrap()) as usize;
        if snapshot.payload.len() != 4 + count * 24 {
            return Err(SliceError::new("corrupt slice-needs snapshot payload"));
        }
        self.profiles.clear();
        for i in 0..count {
            let o = 4 + i * 24;
            let id = EntityId::from_u64(u64::from_le_bytes(
                snapshot.payload[o..o + 8].try_into().unwrap(),
            ));
            let hunger = f32::from_le_bytes(snapshot.payload[o + 8..o + 12].try_into().unwrap());
            let sleep = f32::from_le_bytes(snapshot.payload[o + 12..o + 16].try_into().unwrap());
            let entertainment =
                f32::from_le_bytes(snapshot.payload[o + 16..o + 20].try_into().unwrap());
            let mood = f32::from_le_bytes(snapshot.payload[o + 20..o + 24].try_into().unwrap());
            self.profiles.insert(
                id,
                NeedsProfile {
                    hunger,
                    sleep,
                    entertainment,
                    mood,
                    last_expression: ExpressionId::Neutral,
                },
            );
        }
        Ok(())
    }
}
