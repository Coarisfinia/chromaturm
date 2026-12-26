//! Uniform vertical slice: `slice-movement`.
//!
//! Owns per-entity movement waypoints (Tier 2 internal state) and emits
//! strictly typed [`CoreCommand::MoveEntity`] commands on each simulation tick.

use std::collections::BTreeMap;

use chromaturm_slice_sdk::{
    CoreCommand, CoreEvent, CorePrimitive, ElementRegistration, EntityId, EventTopic,
    FallbackChain, MoveEntityCmd, RawTypedStore, Slice, SliceError, Snapshot, TickOutput,
    Transform, Vec3,
};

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

    fn registered_elements(&self) -> Vec<ElementRegistration> {
        vec![
            ElementRegistration::new(
                "slice_movement:runner_pawn",
                FallbackChain::builder()
                    .prefer_tag("tag:colonist_pawn")
                    .floor(CorePrimitive::ActorPawn),
            )
            .with_tag("colonist_pawn")
            .with_tag("humanoid"),
        ]
    }

    fn on_tick(
        &mut self,
        _tick: u64,
        events: &[CoreEvent],
        _store: &mut dyn RawTypedStore,
    ) -> TickOutput {
        let mut out = TickOutput::new();

        for event in events {
            match event {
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

        for (&entity, state) in &mut self.movers {
            let Some(target) = state.target else {
                continue;
            };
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
        // Simple deterministic versioned binary payload: count (u32) + entries.
        let mut bytes = Vec::with_capacity(4 + self.movers.len() * 24);
        bytes.extend_from_slice(&(self.movers.len() as u32).to_le_bytes());
        for (&id, state) in &self.movers {
            bytes.extend_from_slice(&id.to_u64().to_le_bytes());
            bytes.extend_from_slice(&state.position.x.to_le_bytes());
            bytes.extend_from_slice(&state.position.y.to_le_bytes());
            bytes.extend_from_slice(&state.position.z.to_le_bytes());
            bytes.extend_from_slice(&state.speed_per_tick.to_le_bytes());
        }
        Ok(Snapshot::new(1, bytes))
    }

    fn load(&mut self, snapshot: Snapshot) -> Result<(), SliceError> {
        if snapshot.schema_version != 1 {
            return Err(SliceError::new(format!(
                "unsupported slice-movement snapshot version {}",
                snapshot.schema_version
            )));
        }
        if snapshot.payload.len() < 4 {
            return Ok(());
        }
        let mut count_bytes = [0u8; 4];
        count_bytes.copy_from_slice(&snapshot.payload[0..4]);
        let count = u32::from_le_bytes(count_bytes) as usize;
        let expected_len = 4 + count * 24;
        if snapshot.payload.len() != expected_len {
            return Err(SliceError::new("corrupt slice-movement snapshot payload"));
        }

        self.movers.clear();
        for i in 0..count {
            let offset = 4 + i * 24;
            let raw_id =
                u64::from_le_bytes(snapshot.payload[offset..offset + 8].try_into().unwrap());
            let x = f32::from_le_bytes(
                snapshot.payload[offset + 8..offset + 12]
                    .try_into()
                    .unwrap(),
            );
            let y = f32::from_le_bytes(
                snapshot.payload[offset + 12..offset + 16]
                    .try_into()
                    .unwrap(),
            );
            let z = f32::from_le_bytes(
                snapshot.payload[offset + 16..offset + 20]
                    .try_into()
                    .unwrap(),
            );
            let speed = f32::from_le_bytes(
                snapshot.payload[offset + 20..offset + 24]
                    .try_into()
                    .unwrap(),
            );
            self.movers.insert(
                EntityId::from_u64(raw_id),
                MoverState {
                    position: Vec3::new(x, y, z),
                    target: None,
                    speed_per_tick: speed,
                },
            );
        }
        Ok(())
    }
}
