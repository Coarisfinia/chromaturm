use super::*;
use chromaturm_core::InMemoryTypedStore;
use lib_combat_contract::*;
use lib_door_contract::*;
use lib_provenance_contract::RecordProvenanceCmd;
const FRONT: EntityId = EntityId::new(1, 1);
const GUN: EntityId = EntityId::new(2, 1);
const ENEMY: EntityId = EntityId::new(3, 1);
const DOOR: EntityId = EntityId::new(4, 1);
struct Room(bool);
impl WorldQuery for Room {
    fn get_voxel(&self, _: VoxelPos) -> u16 {
        0
    }
    fn column_top_y(&self, _: i32, _: i32) -> Option<i32> {
        None
    }
    fn entity_transform(&self, e: EntityId) -> Option<Transform> {
        Some(Transform::from_xyz(
            match e {
                FRONT => 1.5,
                GUN => 0.5,
                ENEMY => 5.5,
                DOOR => 2.5,
                _ => return None,
            },
            0.,
            0.5,
        ))
    }
    fn entity_has_tag(&self, e: EntityId, t: &str) -> bool {
        match t {
            TAG_ACTOR_PAWN => e != DOOR,
            "faction_npc" | "sleeping" => e == ENEMY,
            "ranged" | "skilled" => e == GUN,
            _ => false,
        }
    }
    fn entities_with_tag(&self, t: &str) -> Vec<EntityId> {
        [FRONT, GUN, ENEMY]
            .into_iter()
            .filter(|&e| self.entity_has_tag(e, t))
            .collect()
    }
    fn entities_in_radius(&self, _: Vec3, _: f32) -> Vec<EntityId> {
        vec![FRONT, GUN, ENEMY]
    }
    fn is_reserved(&self, _: EntityId) -> Option<EntityId> {
        None
    }
    fn has_line_of_sight(&self, _: Vec3, _: Vec3) -> bool {
        self.0
    }
}
#[test]
fn selection_toggle_and_atomic_restore() {
    let mut c = CombatSlice::default();
    let mut store = InMemoryTypedStore::new();
    for (ids, toggle) in [(vec![FRONT, ENEMY, GUN], false), (vec![FRONT], true)] {
        c.on_tick(
            1,
            &[CoreEvent::contract_command(&ViewportCmd::Select {
                ids,
                toggle,
            })],
            &Room(false),
            &mut store,
        );
    }
    assert_eq!(c.selected(), &[GUN].into());
    let snap = c.save().unwrap();
    let mut restored = CombatSlice::default();
    restored.load(snap.clone()).unwrap();
    let mut bad = snap.clone();
    bad.payload.push(1);
    assert!(restored.load(bad).is_err());
    assert_eq!(snap, restored.save().unwrap());
}
#[test]
fn opening_event_releases_staged_volley_after_restore() {
    let mut store = InMemoryTypedStore::new();
    let door = DoorRecordSnapshot {
        door_id: DOOR,
        label: "Hatch".into(),
        pos: VoxelPos::new(2, 0, 0),
        height_voxels: 2,
        state: DoorState::Closed,
        occludes_fog: false,
        linked_reveal_zone: None,
        exterior_revealed: false,
        pending_order_pawn: None,
        pending_desired_state: None,
    };
    store.begin_tick();
    store
        .set(
            DOORS_SUMMARY_KEY,
            &DoorsSummarySnapshot {
                doors: vec![door],
                total_doors: 1,
                closed_doors: 1,
                ..Default::default()
            },
        )
        .unwrap();
    store.commit_tick();
    let mut c = CombatSlice::default();
    let order = |order| {
        CoreEvent::contract_command(&CombatCmd::Order {
            pawns: vec![GUN, FRONT],
            target: Target::Entity(DOOR),
            order,
        })
    };
    c.on_tick(1, &[order(Order::TakePosition)], &Room(false), &mut store);
    let out = c.on_tick(2, &[order(Order::Subdue)], &Room(false), &mut store);
    assert!(
        out.commands
            .contains(&CoreCommand::dispatch_contract(&OrderDoorToggleCmd::open(
                FRONT, DOOR
            )))
    );
    assert!(!c.disabled_pawn(ENEMY));
    let mut restored = CombatSlice::default();
    restored.load(c.save().unwrap()).unwrap();
    let event = DoorStateChangedEvent {
        door_id: DOOR,
        pawn_id: Some(FRONT),
        pos: VoxelPos::new(2, 0, 0),
        previous_state: DoorState::Closed,
        new_state: DoorState::Open,
        revealed_fog_zone: false,
    };
    let out = restored.on_tick(3, &[CoreEvent::contract(&event)], &Room(true), &mut store);
    assert!(restored.disabled_pawn(ENEMY));
    assert!(out.commands.iter().any(|cmd|matches!(cmd,CoreCommand::DispatchContract(e) if e.decode::<RecordProvenanceCmd>().is_ok_and(|r|r.actor_id==Some(GUN)))));
}
