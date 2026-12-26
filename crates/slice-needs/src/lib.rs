//! Uniform vertical slice: `slice-needs`.
//!
//! Sole authoritative owner of per-colonist [`NeedsProfile`] (Tier 2 internal state +
//! Tier 3 read-only snapshots under `"slice_needs"`). Identifies colonists strictly by
//! the typed [`TAG_ACTOR_PAWN`] tag via [`WorldQuery`], handles incoming Tier 4
//! [`ModifyNeedCmd`] contract commands, applies steady physiological decay, emits
//! [`CoreEvent::NeedChanged`], and drives baseline colonist face expressions via
//! prioritized [`CoreCommand::SetExpression`].

use std::collections::BTreeMap;

use chromaturm_slice_sdk::{
    CodecError, ContractTopic, CoreCommand, CoreEvent, CorePrimitive, EXPRESSION_PRIORITY_BASELINE,
    ElementRegistration, EntityId, EventTopic, ExpressionId, FallbackChain, ModifyNeedCmd,
    NeedChangedEvent, NeedKind, RawTypedStore, SchemaTyped, SetExpressionCmd, Slice, SliceError,
    Snapshot, TAG_ACTOR_PAWN, TickOutput, TypedKey, TypedStore, WorldQuery,
    decode_contract_commands,
};

/// Tier 3 shared telemetry key storing the average mood across active colonists.
pub const AVERAGE_MOOD_KEY: TypedKey<f32> = TypedKey::new("slice_needs", 1);

/// Returns the Tier 3 read-only [`TypedKey`] publishing `entity`'s authoritative [`NeedsProfile`].
///
/// Live generational [`EntityId`]s have `generation >= 1` in the upper 32 bits, so
/// `entity.to_u64()` never collides with low reserved summary keys like `AVERAGE_MOOD_KEY` (`id = 1`).
pub const fn entity_needs_key(entity: EntityId) -> TypedKey<NeedsProfile> {
    TypedKey::new("slice_needs", entity.to_u64())
}

const SNAPSHOT_VERSION: u32 = 2;
const PROFILE_ENCODED_LEN: usize = 17; // 4 * f32 (16) + ExpressionId u8 (1)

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
    /// Derives the baseline colonist expression from current mood and fatigue.
    pub fn derived_expression(&self) -> ExpressionId {
        if self.mood < 50.0 {
            ExpressionId::Annoyed
        } else if self.sleep < 30.0 {
            ExpressionId::Exhausted
        } else if self.mood >= 85.0 {
            ExpressionId::Happy
        } else {
            ExpressionId::Neutral
        }
    }

    /// Applies `delta` to `need`, clamping to `[0.0, 100.0]` and returning the new value.
    pub fn apply_delta(&mut self, need: NeedKind, delta: f32) -> f32 {
        let slot = match need {
            NeedKind::Hunger => &mut self.hunger,
            NeedKind::Sleep => &mut self.sleep,
            NeedKind::Entertainment => &mut self.entertainment,
            NeedKind::Mood => &mut self.mood,
            _ => return 100.0,
        };
        *slot = (*slot + delta).clamp(0.0, 100.0);
        *slot
    }
}

impl SchemaTyped for NeedsProfile {
    const SCHEMA_NAME: &'static str = "chromaturm:slice_needs/needs_profile:v1";

    fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(PROFILE_ENCODED_LEN);
        out.extend_from_slice(&self.hunger.to_le_bytes());
        out.extend_from_slice(&self.sleep.to_le_bytes());
        out.extend_from_slice(&self.entertainment.to_le_bytes());
        out.extend_from_slice(&self.mood.to_le_bytes());
        out.push(self.last_expression as u8);
        out
    }

    fn decode(bytes: &[u8]) -> Result<Self, CodecError> {
        if bytes.len() < PROFILE_ENCODED_LEN {
            return Err(CodecError::UnexpectedEof);
        }
        if bytes.len() > PROFILE_ENCODED_LEN {
            return Err(CodecError::TrailingBytes);
        }
        let hunger = f32::from_le_bytes(bytes[0..4].try_into().expect("4 bytes"));
        let sleep = f32::from_le_bytes(bytes[4..8].try_into().expect("4 bytes"));
        let entertainment = f32::from_le_bytes(bytes[8..12].try_into().expect("4 bytes"));
        let mood = f32::from_le_bytes(bytes[12..16].try_into().expect("4 bytes"));
        let last_expression = ExpressionId::from_u8(bytes[16])?;
        Ok(Self {
            hunger,
            sleep,
            entertainment,
            mood,
            last_expression,
        })
    }
}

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
            for entity in query.entities_with_tag(TAG_ACTOR_PAWN) {
                self.profiles.entry(entity).or_default();
            }
            let dead: Vec<EntityId> = self
                .profiles
                .keys()
                .copied()
                .filter(|&id| query.entity_transform(id).is_none())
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
            let _ = store.set(entity_needs_key(entity), profile);
        }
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
mod tests {
    use super::*;
    use chromaturm_core::{Simulation, SimulationConfig, SpawnEntityCmd};
    use chromaturm_slice_sdk::{
        StoreError, Transform, TypedKeyHeader, Vec3, VoxelMaterialId, VoxelPos,
    };

    #[derive(Default)]
    struct LocalStore {
        entries: BTreeMap<(String, u64), (u64, Vec<u8>)>,
    }

    impl RawTypedStore for LocalStore {
        fn get_raw(&self, key: &TypedKeyHeader) -> Result<Option<Vec<u8>>, StoreError> {
            match self.entries.get(&(key.namespace.clone(), key.id)) {
                Some((hash, bytes)) if *hash == key.schema_hash => Ok(Some(bytes.clone())),
                Some((found, _)) => Err(StoreError::SchemaMismatch {
                    expected: key.schema_hash,
                    found: *found,
                }),
                None => Ok(None),
            }
        }

        fn set_raw(&mut self, key: &TypedKeyHeader, value: Vec<u8>) -> Result<(), StoreError> {
            self.entries
                .insert((key.namespace.clone(), key.id), (key.schema_hash, value));
            Ok(())
        }

        fn remove_raw(&mut self, key: &TypedKeyHeader) -> Result<bool, StoreError> {
            Ok(self
                .entries
                .remove(&(key.namespace.clone(), key.id))
                .is_some())
        }

        fn get_raw_any_schema(
            &self,
            namespace: &str,
            id: u64,
        ) -> Result<Option<(u64, Vec<u8>)>, StoreError> {
            Ok(self.entries.get(&(namespace.to_string(), id)).cloned())
        }

        fn remove_any_schema(&mut self, namespace: &str, id: u64) -> Result<bool, StoreError> {
            Ok(self.entries.remove(&(namespace.to_string(), id)).is_some())
        }
    }

    struct PawnWorld(EntityId);
    impl WorldQuery for PawnWorld {
        fn get_voxel(&self, _pos: VoxelPos) -> VoxelMaterialId {
            0
        }
        fn column_top_y(&self, _x: i32, _z: i32) -> Option<i32> {
            None
        }
        fn entity_transform(&self, entity: EntityId) -> Option<Transform> {
            (entity == self.0).then_some(Transform::IDENTITY)
        }
        fn entity_has_tag(&self, entity: EntityId, tag: &str) -> bool {
            entity == self.0 && tag == TAG_ACTOR_PAWN
        }
        fn entities_with_tag(&self, tag: &str) -> Vec<EntityId> {
            if tag == TAG_ACTOR_PAWN {
                vec![self.0]
            } else {
                Vec::new()
            }
        }
        fn entities_in_radius(&self, _center: Vec3, _radius: f32) -> Vec<EntityId> {
            vec![self.0]
        }
        fn is_reserved(&self, _target: EntityId) -> Option<EntityId> {
            None
        }
    }

    #[test]
    fn lossless_snapshot_roundtrip_preserves_last_expression_and_all_needs() {
        let pawn = EntityId::new(4, 2);
        let world = PawnWorld(pawn);
        let mut store = LocalStore::default();
        let mut slice = NeedsSlice::new(1.5, 2.0);

        // First tick registers pawn, decays needs, and derives Happy expression.
        slice.on_tick(0, &[CoreEvent::TickStarted(0)], &world, &mut store);
        assert_eq!(
            slice.profile(pawn).unwrap().last_expression,
            ExpressionId::Happy
        );

        // Drop mood below 50 via ModifyNeedCmd contract -> last_expression becomes Annoyed.
        slice.on_tick(
            0,
            &[CoreEvent::contract_command(&ModifyNeedCmd {
                entity: pawn,
                need: NeedKind::Mood,
                delta: -60.0,
            })],
            &world,
            &mut store,
        );
        let expected = *slice.profile(pawn).unwrap();
        assert_eq!(expected.mood, 40.0);
        assert_eq!(expected.last_expression, ExpressionId::Annoyed);

        // Save and reload into a fresh NeedsSlice: zero state lost!
        let snap = slice.save().expect("save succeeds");
        let mut restored = NeedsSlice::new(1.5, 2.0);
        restored.load(snap).expect("load succeeds");
        assert_eq!(restored.profile(pawn), Some(&expected));

        // Tick 1 after load() with live `&world`: pawn survives pruning and re-syncs its
        // restored baseline expression (`Annoyed`) to Core's expression stack exactly once.
        let out1 = restored.on_tick(1, &[CoreEvent::TickStarted(1)], &world, &mut store);
        assert!(
            restored.profile(pawn).is_some(),
            "live pawn must not be pruned after snapshot load"
        );
        assert!(out1.commands.iter().any(|c| matches!(
            c,
            CoreCommand::SetExpression(SetExpressionCmd {
                entity,
                expression: ExpressionId::Annoyed,
                ..
            }) if *entity == pawn
        )));

        // Tick 2 steady state: with `last_expression` synced and no threshold crossing,
        // restored slice does NOT spuriously re-emit SetExpression.
        let out2 = restored.on_tick(2, &[CoreEvent::TickStarted(2)], &world, &mut store);
        assert!(restored.profile(pawn).is_some());
        assert!(
            out2.commands
                .iter()
                .all(|c| !matches!(c, CoreCommand::SetExpression(_)))
        );
    }

    #[test]
    fn unmount_and_remount_resyncs_colonist_baseline_expression_in_simulation() {
        let mut sim = Simulation::new(SimulationConfig::default());
        sim.mount_slice(Box::new(NeedsSlice::new(0.25, 0.15)))
            .unwrap();

        sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
            element_id: "core:actor_pawn".into(),
            transform: Transform::from_xyz(1.0, 0.0, 1.0),
            mesh: None,
        }));

        // Tick 0: spawn pawn -> NeedsSlice tracks pawn and sets persistent Happy baseline.
        sim.sim_tick();
        let pawn = sim.entity_ids()[0];
        assert_eq!(
            sim.entities().get(pawn).unwrap().expression,
            ExpressionId::Happy
        );

        // Unmount slice-needs -> Core removes its expression slots and reverts pawn to Neutral.
        sim.queue_unmount_slice("slice-needs");
        let unmount_delta = sim.sim_tick();
        assert_eq!(
            sim.entities().get(pawn).unwrap().expression,
            ExpressionId::Neutral
        );
        assert!(
            unmount_delta
                .expression_updates
                .iter()
                .any(|u| { u.entity == pawn && u.expression == ExpressionId::Neutral })
        );

        // Remount fresh slice-needs -> dormant snapshot restores profile AND re-syncs Happy baseline!
        sim.queue_mount_slice(Box::new(NeedsSlice::new(0.25, 0.15)));
        let remount_delta = sim.sim_tick();
        assert_eq!(
            sim.entities().get(pawn).unwrap().expression,
            ExpressionId::Happy
        );
        assert!(
            remount_delta
                .expression_updates
                .iter()
                .any(|u| { u.entity == pawn && u.expression == ExpressionId::Happy })
        );
    }
}
