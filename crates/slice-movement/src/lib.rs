//! Uniform vertical slice: `slice-movement`.
//!
//! Owns per-entity movement waypoints (Tier 2 internal state), accepts typed
//! [`SetMoveTarget`] Tier 4 contract commands through the Central Event Bus, and
//! emits strictly typed [`CoreCommand::MoveEntity`] commands on each simulation tick.

use std::collections::BTreeMap;

use chromaturm_slice_sdk::{
    CodecError, ContractTopic, CoreCommand, CoreEvent, CorePrimitive, ElementRegistration,
    EntityId, EventTopic, FallbackChain, MoveEntityCmd, RawTypedStore, Slice, SliceContractCommand,
    SliceError, Snapshot, TAG_ACTOR_PAWN, TickOutput, Transform, Vec3, WorldQuery,
    decode_contract_commands, fnv1a_64_str,
};

const SNAPSHOT_VERSION: u32 = 2;

/// Tier 4 typed slice command directing `slice-movement` to steer `entity` toward `target`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SetMoveTarget {
    pub entity: EntityId,
    pub target: Vec3,
}

impl SliceContractCommand for SetMoveTarget {
    const INTERFACE_ID: &'static str = "chromaturm:movement/set_target@0.1.0";
    const SCHEMA_HASH: u64 =
        fnv1a_64_str("chromaturm:movement/set_target@0.1.0|SetMoveTarget(entity:u64,target:vec3)");

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(20);
        out.extend_from_slice(&self.entity.to_u64().to_le_bytes());
        out.extend_from_slice(&self.target.x.to_le_bytes());
        out.extend_from_slice(&self.target.y.to_le_bytes());
        out.extend_from_slice(&self.target.z.to_le_bytes());
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        if bytes.len() < 20 {
            return Err(CodecError::UnexpectedEof);
        }
        if bytes.len() > 20 {
            return Err(CodecError::TrailingBytes);
        }
        let entity = EntityId::from_u64(u64::from_le_bytes(bytes[0..8].try_into().expect("8")));
        let x = f32::from_le_bytes(bytes[8..12].try_into().expect("4"));
        let y = f32::from_le_bytes(bytes[12..16].try_into().expect("4"));
        let z = f32::from_le_bytes(bytes[16..20].try_into().expect("4"));
        if !x.is_finite() || !y.is_finite() || !z.is_finite() {
            return Err(CodecError::InvalidValue(
                "SetMoveTarget coordinates must be finite",
            ));
        }
        Ok(Self {
            entity,
            target: Vec3::new(x, y, z),
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct MoverState {
    position: Vec3,
    target: Option<Vec3>,
    speed_per_tick: f32,
}

#[derive(Debug, Default)]
pub struct MovementSlice {
    movers: BTreeMap<EntityId, MoverState>,
    default_speed_per_tick: f32,
}

impl MovementSlice {
    pub fn new(default_speed_per_tick: f32) -> Self {
        Self {
            movers: BTreeMap::new(),
            default_speed_per_tick: default_speed_per_tick.max(0.01),
        }
    }

    pub fn set_target(&mut self, entity: EntityId, target: Vec3) {
        self.movers
            .entry(entity)
            .and_modify(|state| state.target = Some(target))
            .or_insert(MoverState {
                position: Vec3::ZERO,
                target: Some(target),
                speed_per_tick: self.default_speed_per_tick,
            });
    }

    pub fn target_of(&self, entity: EntityId) -> Option<Vec3> {
        self.movers.get(&entity).and_then(|s| s.target)
    }

    pub fn tracked_count(&self) -> usize {
        self.movers.len()
    }
}

impl Slice for MovementSlice {
    fn id(&self) -> &'static str {
        "slice-movement"
    }

    fn subscriptions(&self) -> &[EventTopic] {
        &[
            EventTopic::TickStarted,
            EventTopic::EntityLifecycle,
            EventTopic::EntityMoved,
        ]
    }

    fn handled_contract_commands(&self) -> &[ContractTopic] {
        const COMMANDS: &[ContractTopic] = &[ContractTopic::of_command::<SetMoveTarget>()];
        COMMANDS
    }

    fn registered_elements(&self) -> Vec<ElementRegistration> {
        vec![
            ElementRegistration::new(
                "slice_movement:runner_pawn",
                FallbackChain::builder()
                    .prefer_tag("tag:colonist_pawn")
                    .floor(CorePrimitive::ActorPawn),
            )
            .with_tag(TAG_ACTOR_PAWN)
            .with_tag("colonist_pawn")
            .with_tag("humanoid"),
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
                CoreEvent::EntitySpawned(spawned) => {
                    self.movers
                        .entry(spawned.entity)
                        .and_modify(|s| s.position = spawned.transform.position)
                        .or_insert(MoverState {
                            position: spawned.transform.position,
                            target: None,
                            speed_per_tick: self.default_speed_per_tick,
                        });
                }
                CoreEvent::EntityDespawned(id) => {
                    self.movers.remove(id);
                }
                CoreEvent::EntityMoved(moved) => {
                    if let Some(state) = self.movers.get_mut(&moved.entity) {
                        state.position = moved.to.position;
                    }
                }
                _ => {}
            }
        }

        // Apply typed Tier 4 SetMoveTarget contract commands immediately.
        for cmd in decode_contract_commands::<SetMoveTarget>(events)
            .into_iter()
            .flatten()
        {
            let current_pos = query
                .entity_transform(cmd.entity)
                .map(|tf| tf.position)
                .or_else(|| self.movers.get(&cmd.entity).map(|m| m.position));
            if let Some(pos) = current_pos {
                self.movers
                    .entry(cmd.entity)
                    .and_modify(|state| {
                        state.position = pos;
                        state.target = Some(cmd.target);
                    })
                    .or_insert(MoverState {
                        position: pos,
                        target: Some(cmd.target),
                        speed_per_tick: self.default_speed_per_tick,
                    });
            }
        }

        if !saw_tick_started {
            return out;
        }

        for (&entity, state) in &mut self.movers {
            let Some(target) = state.target else {
                continue;
            };
            if let Some(live_tf) = query.entity_transform(entity) {
                state.position = live_tf.position;
            }
            let dist = state.position.distance(target);
            if dist <= f32::EPSILON {
                state.target = None;
                continue;
            }
            let next_pos = if dist <= state.speed_per_tick {
                state.target = None;
                target
            } else {
                let ratio = state.speed_per_tick / dist;
                state.position.lerp(target, ratio)
            };
            state.position = next_pos;
            out.push_command(CoreCommand::MoveEntity(MoveEntityCmd {
                entity,
                transform: Transform {
                    position: next_pos,
                    ..Transform::IDENTITY
                },
            }));
        }

        out
    }

    fn save(&self) -> Result<Snapshot, SliceError> {
        let mut bytes = Vec::with_capacity(4 + self.movers.len() * 37);
        let count = u32::try_from(self.movers.len())
            .map_err(|_| SliceError::new("too many movers for slice-movement snapshot"))?;
        bytes.extend_from_slice(&count.to_le_bytes());
        for (&id, state) in &self.movers {
            bytes.extend_from_slice(&id.to_u64().to_le_bytes());
            bytes.extend_from_slice(&state.position.x.to_le_bytes());
            bytes.extend_from_slice(&state.position.y.to_le_bytes());
            bytes.extend_from_slice(&state.position.z.to_le_bytes());
            bytes.extend_from_slice(&state.speed_per_tick.to_le_bytes());
            match state.target {
                None => bytes.push(0),
                Some(target) => {
                    bytes.push(1);
                    bytes.extend_from_slice(&target.x.to_le_bytes());
                    bytes.extend_from_slice(&target.y.to_le_bytes());
                    bytes.extend_from_slice(&target.z.to_le_bytes());
                }
            }
        }
        Ok(Snapshot::new(SNAPSHOT_VERSION, bytes))
    }

    fn load(&mut self, snapshot: Snapshot) -> Result<(), SliceError> {
        if snapshot.schema_version != SNAPSHOT_VERSION {
            return Err(SliceError::new(format!(
                "unsupported slice-movement snapshot version {}",
                snapshot.schema_version
            )));
        }
        let buf = snapshot.payload.as_slice();
        let mut cursor = 0usize;
        let read_slice = |cursor: &mut usize, len: usize| -> Result<&[u8], SliceError> {
            let end = cursor
                .checked_add(len)
                .ok_or_else(|| SliceError::new("slice-movement snapshot cursor overflow"))?;
            if end > buf.len() {
                return Err(SliceError::new("truncated slice-movement snapshot payload"));
            }
            let slice = &buf[*cursor..end];
            *cursor = end;
            Ok(slice)
        };

        let count =
            u32::from_le_bytes(read_slice(&mut cursor, 4)?.try_into().expect("4 bytes")) as usize;
        let mut movers = BTreeMap::new();
        for _ in 0..count {
            let raw_id =
                u64::from_le_bytes(read_slice(&mut cursor, 8)?.try_into().expect("8 bytes"));
            let x = f32::from_le_bytes(read_slice(&mut cursor, 4)?.try_into().expect("4 bytes"));
            let y = f32::from_le_bytes(read_slice(&mut cursor, 4)?.try_into().expect("4 bytes"));
            let z = f32::from_le_bytes(read_slice(&mut cursor, 4)?.try_into().expect("4 bytes"));
            let speed =
                f32::from_le_bytes(read_slice(&mut cursor, 4)?.try_into().expect("4 bytes"));
            let has_target = read_slice(&mut cursor, 1)?[0];
            let target = match has_target {
                0 => None,
                1 => {
                    let tx = f32::from_le_bytes(
                        read_slice(&mut cursor, 4)?.try_into().expect("4 bytes"),
                    );
                    let ty = f32::from_le_bytes(
                        read_slice(&mut cursor, 4)?.try_into().expect("4 bytes"),
                    );
                    let tz = f32::from_le_bytes(
                        read_slice(&mut cursor, 4)?.try_into().expect("4 bytes"),
                    );
                    Some(Vec3::new(tx, ty, tz))
                }
                _ => {
                    return Err(SliceError::new(
                        "invalid target discriminant in slice-movement snapshot",
                    ));
                }
            };
            movers.insert(
                EntityId::from_u64(raw_id),
                MoverState {
                    position: Vec3::new(x, y, z),
                    target,
                    speed_per_tick: speed,
                },
            );
        }

        if cursor != buf.len() {
            return Err(SliceError::new(
                "unexpected trailing bytes in slice-movement snapshot payload",
            ));
        }

        self.movers = movers;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chromaturm_slice_sdk::{
        EmptyWorldQuery, EntitySpawnedEvent, StoreError, TypedKeyHeader, VoxelMaterialId, VoxelPos,
    };

    struct NoopStore;
    impl RawTypedStore for NoopStore {
        fn get_raw(&self, _key: &TypedKeyHeader) -> Result<Option<Vec<u8>>, StoreError> {
            Ok(None)
        }
        fn set_raw(&mut self, _key: &TypedKeyHeader, _value: Vec<u8>) -> Result<(), StoreError> {
            Ok(())
        }
        fn remove_raw(&mut self, _key: &TypedKeyHeader) -> Result<bool, StoreError> {
            Ok(false)
        }
        fn get_raw_any_schema(
            &self,
            _namespace: &str,
            _id: u64,
        ) -> Result<Option<(u64, Vec<u8>)>, StoreError> {
            Ok(None)
        }
        fn remove_any_schema(&mut self, _namespace: &str, _id: u64) -> Result<bool, StoreError> {
            Ok(false)
        }
    }

    struct SingleEntityWorld(EntityId, Transform);
    impl WorldQuery for SingleEntityWorld {
        fn get_voxel(&self, _pos: VoxelPos) -> VoxelMaterialId {
            0
        }
        fn column_top_y(&self, _x: i32, _z: i32) -> Option<i32> {
            None
        }
        fn entity_transform(&self, entity: EntityId) -> Option<Transform> {
            (entity == self.0).then_some(self.1)
        }
        fn entity_has_tag(&self, _entity: EntityId, _tag: &str) -> bool {
            false
        }
        fn entities_with_tag(&self, _tag: &str) -> Vec<EntityId> {
            Vec::new()
        }
        fn entities_in_radius(&self, _center: Vec3, _radius: f32) -> Vec<EntityId> {
            Vec::new()
        }
        fn is_reserved(&self, _target: EntityId) -> Option<EntityId> {
            None
        }
    }

    #[test]
    fn handles_set_move_target_contract_and_preserves_target_losslessly_across_snapshots() {
        let mut original = MovementSlice::new(0.5);
        let mut store = NoopStore;
        let mover_a = EntityId::new(1, 1);
        let mover_b = EntityId::new(2, 1);
        let target_a = Vec3::new(3.0, 1.0, 4.0);

        let world = SingleEntityWorld(mover_a, Transform::from_xyz(0.0, 1.0, 0.0));

        // Spawn both movers and send SetMoveTarget contract for mover_a.
        original.on_tick(
            0,
            &[
                CoreEvent::EntitySpawned(EntitySpawnedEvent {
                    entity: mover_a,
                    element_id: "slice_movement:runner_pawn".into(),
                    transform: Transform::from_xyz(0.0, 1.0, 0.0),
                    mesh: None,
                }),
                CoreEvent::EntitySpawned(EntitySpawnedEvent {
                    entity: mover_b,
                    element_id: "slice_movement:runner_pawn".into(),
                    transform: Transform::from_xyz(5.0, 1.0, 5.0),
                    mesh: None,
                }),
                CoreEvent::contract_command(&SetMoveTarget {
                    entity: mover_a,
                    target: target_a,
                }),
            ],
            &world,
            &mut store,
        );
        assert_eq!(original.target_of(mover_a), Some(target_a));
        assert_eq!(original.target_of(mover_b), None);

        // Save and restore into a fresh MovementSlice: active target must survive!
        let snap = original.save().expect("save succeeds");
        let mut restored = MovementSlice::new(0.5);
        restored.load(snap).expect("load succeeds");
        assert_eq!(restored.target_of(mover_a), Some(target_a));
        assert_eq!(restored.target_of(mover_b), None);

        // Stepping both slices forward produces identical MoveEntity commands.
        let out_orig = original.on_tick(
            1,
            &[CoreEvent::TickStarted(1)],
            &EmptyWorldQuery,
            &mut store,
        );
        let out_rest = restored.on_tick(
            1,
            &[CoreEvent::TickStarted(1)],
            &EmptyWorldQuery,
            &mut store,
        );
        assert_eq!(out_orig, out_rest);
        assert_eq!(out_orig.commands.len(), 1);
    }
}
