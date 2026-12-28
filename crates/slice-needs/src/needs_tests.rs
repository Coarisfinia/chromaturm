use super::*;
use chromaturm_core::{Simulation, SimulationConfig, SpawnEntityCmd};
use chromaturm_slice_sdk::ExpressionId;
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
