//! Three independent sensors share the same frozen wave. No timing threshold
//! depends on CPU speed. The candidate-count assertion checks locality.
use chromaturm_core::*;
use std::sync::{Arc, Mutex};

const ORIGIN: Vec3 = Vec3::new(0.5, 0.5, 0.5);
const EAST: ChunkCoord = ChunkCoord::new(0, 0, 0);
const WEST: ChunkCoord = ChunkCoord::new(-1, 0, 0);

#[derive(Debug, Default)]
struct Reading {
    versions: Option<Vec<u64>>,
    ids: Vec<EntityId>,
    hits: usize,
}

#[derive(Debug)]
struct Sensor(&'static str, Arc<Mutex<Reading>>);
impl Slice for Sensor {
    fn id(&self) -> &'static str {
        self.0
    }
    fn independent_guest(&self) -> bool {
        true
    }
    fn subscriptions(&self) -> &[EventTopic] {
        &[EventTopic::TickStarted]
    }
    fn on_tick(
        &mut self,
        _: u64,
        _: &[CoreEvent],
        q: &dyn WorldQuery,
        _: &mut dyn RawTypedStore,
    ) -> TickOutput {
        let mut reading = self.1.lock().unwrap();
        let mut versions = Vec::new();
        for x in -1..=0 {
            for y in -1..=0 {
                for z in -1..=0 {
                    versions.push(q.chunk_version(ChunkCoord::new(x, y, z)));
                }
            }
        }
        if reading.versions.as_ref() == Some(&versions) {
            reading.hits += 1;
        } else {
            reading.versions = Some(versions);
            reading.ids = match self.0 {
                "gas" => q.entities_in_radius_with_tag(ORIGIN, 5., TAG_ACTOR_PAWN),
                "netrunner" => q
                    .entities_in_radius(ORIGIN, 15.)
                    .into_iter()
                    .filter(|&id| {
                        q.has_line_of_sight(ORIGIN, q.entity_transform(id).unwrap().position)
                    })
                    .collect(),
                _ => q.entities_in_fov(ORIGIN, Vec3::new(2., 0., 0.), 15., 0.9),
            };
        }
        TickOutput::new()
    }
}

fn spawn(sim: &mut Simulation, x: f32, z: f32) {
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "core:actor_pawn".into(),
        transform: Transform::from_xyz(x, 0.5, z),
        mesh: None,
    }));
}
fn wall(sim: &mut Simulation, pos: VoxelPos, material: u16) {
    sim.enqueue_command(CoreCommand::SetVoxel(SetVoxelCmd { pos, material }));
    sim.sim_tick();
}
#[test]
fn sensors_debounce_and_match_reference_across_boundaries() {
    let mut sim = Simulation::default();
    for x in [15.5, -1.5, 3.5, 15.51] {
        spawn(&mut sim, x, 0.5);
    }
    spawn(&mut sim, 0.5, 4.5);
    for i in 1..=4096 {
        spawn(&mut sim, 64. * i as f32, 0.5);
    }
    sim.sim_tick();
    let ids = sim.entity_ids();
    assert_eq!(sim.entities_in_chunks(&[WEST, EAST, WEST]), ids[..5]);
    for radius in [0., 2., 5., 15., 32., 1024., f32::MAX] {
        let reference: Vec<_> = sim
            .entities()
            .iter()
            .filter(|e| e.transform.position.distance(ORIGIN) <= radius)
            .map(|e| e.id)
            .collect();
        assert_eq!(sim.entities_in_radius(ORIGIN, radius), reference);
    }
    let readings = ["gas", "netrunner", "camera", "camera-copy"].map(|name| {
        let reading = Arc::<Mutex<Reading>>::default();
        sim.mount_slice(Box::new(Sensor(name, reading.clone())))
            .unwrap();
        reading
    });
    let read = |i: usize| readings[i].lock().unwrap().ids.clone();
    sim.sim_tick();
    assert_eq!(read(0), [ids[1], ids[2], ids[4]]);
    assert_eq!(read(1), [ids[0], ids[1], ids[2], ids[4]]);
    assert_eq!(read(2), [ids[0], ids[2]]);
    assert_eq!(read(2), read(3));
    wall(&mut sim, VoxelPos::new(6, 0, 0), 1);
    sim.sim_tick();
    assert_eq!(read(1), [ids[1], ids[2], ids[4]]);
    assert_eq!(read(2), [ids[2]]);
    let version = sim.chunk_version(EAST);
    wall(&mut sim, VoxelPos::new(6, 0, 0), 1);
    assert_eq!(version, sim.chunk_version(EAST));
    for r in readings {
        assert_eq!(r.lock().unwrap().hits, 2);
    }
}

#[test]
fn crossing_despawn_reuse_and_restore_invalidate_both_chunks() {
    let mut sim = Simulation::default();
    spawn(&mut sim, -0.01, 0.5);
    sim.sim_tick();
    let old = sim.entity_ids()[0];
    let saved = sim.capture_save_snapshot();
    let v = sim.chunk_version(WEST);
    sim.enqueue_command(CoreCommand::MoveEntity(MoveEntityCmd {
        entity: old,
        transform: Transform::from_xyz(0., 0.5, 0.5),
    }));
    sim.sim_tick();
    assert!(sim.chunk_version(WEST) > v);
    assert!(sim.entities_in_chunks(&[WEST]).is_empty());
    assert_eq!(sim.entities_in_chunks(&[EAST]), [old]);
    sim.enqueue_command(CoreCommand::DespawnEntity(old));
    spawn(&mut sim, 2., 0.5);
    sim.sim_tick();
    let new = sim.entity_ids()[0];
    assert_ne!(old, new);
    assert_eq!(sim.entities_in_chunks(&[EAST]), [new]);
    let v = sim.chunk_version(EAST);
    sim.restore_save_snapshot(&saved).unwrap();
    assert_ne!(v, sim.chunk_version(EAST));
    assert!(sim.entities_in_chunks(&[EAST]).is_empty());
    assert_eq!(sim.entities_in_chunks(&[WEST]), [old]);
}

#[test]
fn dda_corner_vertical_and_invalid_rays() {
    let mut sim = Simulation::default();
    let end = Vec3::new(-3.5, -3.5, -3.5);
    wall(&mut sim, VoxelPos::new(-1, 0, 0), 1);
    assert!(sim.has_line_of_sight(ORIGIN, end));
    wall(&mut sim, VoxelPos::new(-1, -1, -1), 1);
    assert!(!sim.has_line_of_sight(ORIGIN, end));
    assert!(!sim.has_line_of_sight(end, ORIGIN));
    wall(&mut sim, VoxelPos::new(0, 2, 0), 1);
    assert!(!sim.has_line_of_sight(ORIGIN, Vec3::new(0.5, 2., 0.5)));
    assert!(sim.has_line_of_sight(ORIGIN, ORIGIN));
    assert!(!sim.has_line_of_sight(ORIGIN, Vec3::new(f32::NAN, 0., 0.)));
    assert!(sim.entities_in_radius(ORIGIN, -1.).is_empty());
}

#[test]
fn report_local_query_cost_against_full_scan() {
    use std::{hint::black_box, time::Instant};
    let mut sim = Simulation::default();
    for i in 0..4096 {
        spawn(&mut sim, 64. * i as f32, 0.5);
    }
    sim.sim_tick();
    let expected = sim.entity_ids()[0];
    let run = |indexed: bool| {
        let start = Instant::now();
        for _ in 0..512 {
            let center = black_box(ORIGIN);
            let result: Vec<_> = if indexed {
                sim.entities_in_radius(center, 15.)
            } else {
                sim.entities()
                    .iter()
                    .filter(|e| e.transform.position.distance(center) <= 15.)
                    .map(|e| e.id)
                    .collect()
            };
            assert_eq!(black_box(result), [expected]);
        }
        start.elapsed()
    };
    println!(
        "512 radius queries across 4096 chunks, scan {:?}, indexed {:?}",
        run(false),
        run(true)
    );
}

#[derive(Debug)]
struct Writer(&'static str, u16);
impl Slice for Writer {
    fn id(&self) -> &'static str {
        self.0
    }
    fn independent_guest(&self) -> bool {
        true
    }
    fn subscriptions(&self) -> &[EventTopic] {
        &[EventTopic::TickStarted]
    }
    fn on_tick(
        &mut self,
        tick: u64,
        _: &[CoreEvent],
        _: &dyn WorldQuery,
        store: &mut dyn RawTypedStore,
    ) -> TickOutput {
        let key = TypedKey::<u64>::new(self.0, 1);
        let other = TypedKey::<u64>::new("alpha", 1);
        store.set(key, &(tick + 1)).unwrap();
        if self.0 != "alpha" {
            assert!(store.set(other, &999).is_err());
        }
        assert_eq!(store.get(other).unwrap(), (tick > 0).then_some(tick));
        let mut out = TickOutput::new();
        out.push_command(CoreCommand::SetVoxel(SetVoxelCmd {
            pos: VoxelPos::default(),
            material: self.1,
        }));
        out
    }
}
#[test]
fn independent_commands_merge_by_id_and_reads_are_frozen() {
    for reverse in [false, true] {
        let mut sim = Simulation::default();
        let mut writers = [
            Writer("beta", 2),
            Writer("delta", 4),
            Writer("alpha", 1),
            Writer("charlie", 3),
        ];
        if reverse {
            writers.reverse();
        }
        for writer in writers {
            sim.mount_slice(Box::new(writer)).unwrap();
        }
        for _ in 0..3 {
            sim.sim_tick();
            assert_eq!(sim.get_voxel(VoxelPos::default()), 4);
        }
    }
}

#[test]
fn dda_ties_are_symmetric_after_several_unequal_steps() {
    let mut sim = Simulation::default();
    let end = Vec3::new(7.5, 1.5, 0.5);
    wall(&mut sim, VoxelPos::new(4, 0, 0), 1);
    assert!(sim.has_line_of_sight(ORIGIN, end));
    assert!(sim.has_line_of_sight(end, ORIGIN));
    wall(&mut sim, VoxelPos::new(4, 1, 0), 1);
    assert!(!sim.has_line_of_sight(ORIGIN, end));
    assert!(!sim.has_line_of_sight(end, ORIGIN));
}

#[test]
fn fov_includes_collinear_target_at_exact_cutoff() {
    let mut sim = Simulation::default();
    let direction = Vec3::new(1., 2., 3.);
    for sign in [1., -1.] {
        sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
            element_id: "core:actor_pawn".into(),
            transform: Transform::from_xyz(sign, 2. * sign, 3. * sign),
            mesh: None,
        }));
    }
    sim.sim_tick();
    let ids = sim.entity_ids();
    assert_eq!(sim.entities_in_fov(Vec3::ZERO, direction, 4., 1.), ids[..1]);
    assert_eq!(
        sim.entities_in_fov(Vec3::ZERO, direction, 4., -0.8),
        ids[..1]
    );
    assert_eq!(sim.entities_in_fov(Vec3::ZERO, direction, 4., -1.), ids);
}
