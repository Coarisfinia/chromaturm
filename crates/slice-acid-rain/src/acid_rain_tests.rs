use std::collections::BTreeMap;

use super::*;
use crate::state::WEATHER_STATE_ENCODED_LEN;
use chromaturm_slice_sdk::{CodecError, Vec3};
use chromaturm_slice_sdk::{
    EmptyWorldQuery, EntityId, SliceContractCommand, StoreError, Transform, TypedKeyHeader,
    VoxelMaterialId, VoxelPos,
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
        if let Some((found, _)) = self.entries.get(&(key.namespace.clone(), key.id))
            && *found != key.schema_hash
        {
            return Err(StoreError::SchemaMismatch {
                expected: key.schema_hash,
                found: *found,
            });
        }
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

#[derive(Default)]
struct MockWorld {
    voxels: BTreeMap<VoxelPos, VoxelMaterialId>,
    entities: BTreeMap<EntityId, (Transform, Vec<String>)>,
}

impl WorldQuery for MockWorld {
    fn get_voxel(&self, pos: VoxelPos) -> VoxelMaterialId {
        self.voxels.get(&pos).copied().unwrap_or(0)
    }

    fn column_top_y(&self, x: i32, z: i32) -> Option<i32> {
        self.voxels
            .iter()
            .filter(|&(pos, &mat)| mat != 0 && pos.x == x && pos.z == z)
            .map(|(pos, _)| pos.y)
            .max()
    }

    fn entity_transform(&self, entity: EntityId) -> Option<Transform> {
        self.entities.get(&entity).map(|(tf, _)| *tf)
    }

    fn entity_has_tag(&self, entity: EntityId, tag: &str) -> bool {
        self.entities
            .get(&entity)
            .is_some_and(|(_, tags)| tags.iter().any(|t| t == tag))
    }

    fn entities_with_tag(&self, tag: &str) -> Vec<EntityId> {
        self.entities
            .iter()
            .filter(|(_, (_, tags))| tags.iter().any(|t| t == tag))
            .map(|(&id, _)| id)
            .collect()
    }

    fn entities_in_radius(&self, center: Vec3, radius: f32) -> Vec<EntityId> {
        self.entities
            .iter()
            .filter(|(_, (tf, _))| tf.position.distance(center) <= radius)
            .map(|(&id, _)| id)
            .collect()
    }

    fn is_reserved(&self, _target: EntityId) -> Option<EntityId> {
        None
    }
}

#[test]
fn weather_state_schema_typed_roundtrip_and_validation() {
    let state = WeatherState {
        phase: WeatherPhase::AcidDownpour,
        ticks_in_phase: 7,
        phase_duration: 20,
        cycle_count: 3,
        intensity: 0.92,
    };
    let encoded = state.encode();
    assert_eq!(encoded.len(), WEATHER_STATE_ENCODED_LEN);
    assert_eq!(WeatherState::decode(&encoded).unwrap(), state);

    assert_eq!(
        WeatherState::decode(&encoded[..10]),
        Err(CodecError::UnexpectedEof)
    );
    let mut with_extra = encoded.clone();
    with_extra.push(0);
    assert_eq!(
        WeatherState::decode(&with_extra),
        Err(CodecError::TrailingBytes)
    );

    let mut bad_phase = encoded.clone();
    bad_phase[0] = 9;
    assert!(matches!(
        WeatherState::decode(&bad_phase),
        Err(CodecError::InvalidValue(_))
    ));

    let mut bad_intensity = encoded;
    bad_intensity[17..21].copy_from_slice(&1.5_f32.to_le_bytes());
    assert!(matches!(
        WeatherState::decode(&bad_intensity),
        Err(CodecError::InvalidValue(_))
    ));
}

#[test]
fn weather_cycle_transitions_deterministically_through_all_phases() {
    let cfg = AcidRainConfig {
        seed: 0xDEAD_BEEF_0001,
        clear_ticks: 2,
        drizzle_ticks: 2,
        downpour_ticks: 3,
        phase_jitter_ticks: 0,
        exposed_mood_penalty: 4.0,
        spark_interval_ticks: 2,
    };
    let mut slice_a = AcidRainSlice::new(cfg);
    let mut slice_b = AcidRainSlice::new(cfg);
    let mut store_a = LocalStore::default();
    let mut store_b = LocalStore::default();
    let world = EmptyWorldQuery;

    let expected_phases = [
        WeatherPhase::Clear,
        WeatherPhase::Clear,
        WeatherPhase::NeonDrizzle,
        WeatherPhase::NeonDrizzle,
        WeatherPhase::AcidDownpour,
        WeatherPhase::AcidDownpour,
        WeatherPhase::AcidDownpour,
        WeatherPhase::Clear,
    ];

    for (tick, &expected) in expected_phases.iter().enumerate() {
        slice_a.on_tick(
            tick as u64,
            &[CoreEvent::TickStarted(tick as u64)],
            &world,
            &mut store_a,
        );
        slice_b.on_tick(
            tick as u64,
            &[CoreEvent::TickStarted(tick as u64)],
            &world,
            &mut store_b,
        );

        let state_a = store_a.get(WEATHER_STATE_KEY).unwrap().unwrap();
        let state_b = store_b.get(WEATHER_STATE_KEY).unwrap().unwrap();
        assert_eq!(state_a, state_b, "identical seeds must be bit-identical");
        assert_eq!(state_a.phase, expected, "tick {tick}");
    }

    assert_eq!(slice_a.weather().cycle_count, 1);
}

#[test]
fn acid_downpour_queries_world_directly_for_tags_and_roofs() {
    let cfg = AcidRainConfig {
        seed: 42,
        clear_ticks: 1,
        drizzle_ticks: 1,
        downpour_ticks: 4,
        phase_jitter_ticks: 0,
        exposed_mood_penalty: 5.0,
        spark_interval_ticks: 2,
    };
    let mut slice = AcidRainSlice::new(cfg);
    let mut store = LocalStore::default();
    let mut world = MockWorld::default();

    let exposed_pawn = EntityId::new(1, 1);
    let sheltered_pawn = EntityId::new(2, 1);
    let exposed_vender = EntityId::new(3, 1);
    let sheltered_terminal = EntityId::new(4, 1);

    world.entities.insert(
        exposed_pawn,
        (
            Transform::from_xyz(1.0, 0.0, 1.0),
            vec![TAG_ACTOR_PAWN.into()],
        ),
    );
    world.entities.insert(
        sheltered_pawn,
        (
            Transform::from_xyz(5.0, 0.0, 5.0),
            vec![TAG_ACTOR_PAWN.into()],
        ),
    );
    world.entities.insert(
        exposed_vender,
        (
            Transform::from_xyz(2.0, 0.0, 1.0),
            vec![TAG_POWERED_ELECTRONIC.into()],
        ),
    );
    world.entities.insert(
        sheltered_terminal,
        (
            Transform::from_xyz(6.0, 0.0, 5.0),
            vec![TAG_POWERED_ELECTRONIC.into()],
        ),
    );
    world.voxels.insert(VoxelPos::new(5, 3, 5), 1);
    world.voxels.insert(VoxelPos::new(6, 3, 5), 1);

    assert!(!is_sheltered(&world, Vec3::new(1.0, 0.0, 1.0)));
    assert!(is_sheltered(&world, Vec3::new(5.0, 0.0, 5.0)));

    // Tick 0 (Clear) & Tick 1 (NeonDrizzle): no acid penalties.
    assert!(
        slice
            .on_tick(0, &[CoreEvent::TickStarted(0)], &world, &mut store)
            .commands
            .is_empty()
    );
    assert!(
        slice
            .on_tick(1, &[CoreEvent::TickStarted(1)], &world, &mut store)
            .commands
            .is_empty()
    );

    // Tick 2 (AcidDownpour tick 0): exposed pawn gets ModifyNeed contract + Annoyed; exposed vender sparks.
    let out2 = slice.on_tick(2, &[CoreEvent::TickStarted(2)], &world, &mut store);
    assert_eq!(slice.weather().phase, WeatherPhase::AcidDownpour);
    assert_eq!(out2.commands.len(), 3);
    match &out2.commands[0] {
        CoreCommand::DispatchContract(env) => {
            let cmd = ModifyNeedCmd::from_envelope(env).unwrap();
            assert_eq!(cmd.entity, exposed_pawn);
            assert_eq!(cmd.need, NeedKind::Mood);
            assert!((cmd.delta - (-5.0)).abs() < f32::EPSILON);
        }
        other => panic!("expected DispatchContract(ModifyNeedCmd), got {other:?}"),
    }
    assert!(matches!(
        &out2.commands[1],
        CoreCommand::SetExpression(SetExpressionCmd {
            entity,
            expression: ExpressionId::Annoyed,
            priority,
            ttl_ticks,
            ..
        }) if *entity == exposed_pawn && *priority == EXPRESSION_PRIORITY_WEATHER && *ttl_ticks == ACID_EXPRESSION_TTL_TICKS
    ));
    assert!(matches!(
        out2.commands[2],
        CoreCommand::EmitSpark(SparkEffectEvent { position, intensity })
            if position == Vec3::new(2.0, 0.0, 1.0) && (0.65..=1.0).contains(&intensity)
    ));

    // Tick 3 (AcidDownpour tick 1): spark cadence = 2 -> no spark.
    let out3 = slice.on_tick(3, &[CoreEvent::TickStarted(3)], &world, &mut store);
    assert_eq!(out3.commands.len(), 2);
    assert!(
        out3.commands
            .iter()
            .all(|cmd| !matches!(cmd, CoreCommand::EmitSpark(_)))
    );

    // Tick 4 (AcidDownpour tick 2): spark cadence triggers again.
    let out4 = slice.on_tick(4, &[CoreEvent::TickStarted(4)], &world, &mut store);
    assert_eq!(out4.commands.len(), 3);
    assert!(matches!(out4.commands[2], CoreCommand::EmitSpark(_)));
}

#[test]
fn save_and_load_roundtrip_preserves_state_and_rejects_bad_versions() {
    let cfg = AcidRainConfig {
        seed: 9001,
        clear_ticks: 2,
        drizzle_ticks: 2,
        downpour_ticks: 4,
        phase_jitter_ticks: 2,
        exposed_mood_penalty: 3.0,
        spark_interval_ticks: 2,
    };
    let mut original = AcidRainSlice::new(cfg);
    let mut store = LocalStore::default();
    let world = EmptyWorldQuery;

    for tick in 0..5 {
        original.on_tick(tick, &[CoreEvent::TickStarted(tick)], &world, &mut store);
    }

    let snap = original.save().expect("save succeeds");
    assert_eq!(snap.schema_version, SNAPSHOT_VERSION);

    let mut restored = AcidRainSlice::new(cfg);
    restored.load(snap.clone()).expect("load succeeds");
    assert_eq!(restored.weather(), original.weather());

    let mut store_orig = LocalStore::default();
    let mut store_rest = LocalStore::default();
    for tick in 5..12 {
        let ev = [CoreEvent::TickStarted(tick)];
        let a = original.on_tick(tick, &ev, &world, &mut store_orig);
        let b = restored.on_tick(tick, &ev, &world, &mut store_rest);
        assert_eq!(a, b);
        assert_eq!(original.weather(), restored.weather());
    }

    assert!(restored.load(Snapshot::new(99, vec![])).is_err());
    assert!(
        restored
            .load(Snapshot::new(SNAPSHOT_VERSION, snap.payload[..12].to_vec()))
            .is_err()
    );
}
