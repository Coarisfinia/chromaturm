use std::collections::{BTreeMap, BTreeSet};

use chromaturm_slice_sdk::{ChunkCoord, EntityId, SliceError, Snapshot, Vec3, VoxelPos};
use lib_transport_contract::{CargoClass, MovementStatusSnapshot, VerticalTravelMode};

pub(crate) const SNAPSHOT_VERSION: u32 = 3;

/// Edge length of a `core-sim` voxel chunk (`32x32x32`) used for dirty-chunk invalidation.
const CHUNK_EDGE: i32 = 32;

/// Maps a world-space [`VoxelPos`] to its owning `32x32x32` [`ChunkCoord`].
pub const fn voxel_to_chunk_coord(pos: VoxelPos) -> ChunkCoord {
    ChunkCoord::new(
        pos.x.div_euclid(CHUNK_EDGE),
        pos.y.div_euclid(CHUNK_EDGE),
        pos.z.div_euclid(CHUNK_EDGE),
    )
}

/// Cached resolved async path for a single pawn, tracking every [`ChunkCoord`] it touches
/// so [`CoreEvent::VoxelChanged`] invalidates only affected pawns.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CachedPawnPath {
    pub waypoints: Vec<VoxelPos>,
    pub next_index: usize,
    pub touched_chunks: BTreeSet<ChunkCoord>,
}

impl CachedPawnPath {
    pub fn from_waypoints(waypoints: Vec<VoxelPos>) -> Self {
        let mut touched_chunks = BTreeSet::new();
        for &wp in &waypoints {
            touched_chunks.insert(voxel_to_chunk_coord(wp));
        }
        let next_index = usize::from(waypoints.len() > 1);
        Self {
            waypoints,
            next_index,
            touched_chunks,
        }
    }

    pub fn current_waypoint(&self) -> Option<VoxelPos> {
        self.waypoints.get(self.next_index).copied()
    }

    pub fn is_final_waypoint(&self) -> bool {
        self.next_index + 1 >= self.waypoints.len()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct MoverState {
    pub(crate) position: Vec3,
    pub(crate) target: Option<Vec3>,
    pub(crate) speed_per_tick: f32,
    pub(crate) cargo: CargoClass,
    pub(crate) mode: VerticalTravelMode,
    pub(crate) active_shaft_id: Option<u32>,
    pub(crate) last_vertical_speed: f32,
    pub(crate) climb_capable: bool,
    pub(crate) rejection_reported: bool,
    pub(crate) last_published_status: Option<MovementStatusSnapshot>,
    pub(crate) cached_path: Option<CachedPawnPath>,
    pub(crate) pending_path_request_id: Option<u64>,
    pub(crate) needs_repath: bool,
}

impl MoverState {
    pub(crate) fn new(position: Vec3, target: Option<Vec3>, speed_per_tick: f32) -> Self {
        Self {
            position,
            target,
            speed_per_tick,
            cargo: CargoClass::None,
            mode: VerticalTravelMode::Walking,
            active_shaft_id: None,
            last_vertical_speed: 0.0,
            climb_capable: true,
            rejection_reported: false,
            last_published_status: None,
            cached_path: None,
            pending_path_request_id: None,
            needs_repath: target.is_some(),
        }
    }

    pub(crate) fn status_snapshot(&self) -> MovementStatusSnapshot {
        MovementStatusSnapshot {
            mode: self.mode,
            active_shaft_id: self.active_shaft_id,
            last_vertical_speed: self.last_vertical_speed,
            climb_capable: self.climb_capable,
            cargo: self.cargo,
        }
    }

    pub(crate) fn invalidate_path(&mut self) {
        self.cached_path = None;
        self.pending_path_request_id = None;
        self.needs_repath = self.target.is_some();
    }
}

#[derive(Debug, Default)]
pub struct MovementSlice {
    pub(crate) movers: BTreeMap<EntityId, MoverState>,
    pub(crate) default_speed_per_tick: f32,
    pub(crate) next_path_request_id: u64,
    pub(crate) dirty_invalidations_count: u64,
}

impl MovementSlice {
    pub fn new(default_speed_per_tick: f32) -> Self {
        Self {
            movers: BTreeMap::new(),
            default_speed_per_tick: default_speed_per_tick.max(0.01),
            next_path_request_id: 1,
            dirty_invalidations_count: 0,
        }
    }

    pub fn set_target(&mut self, entity: EntityId, target: Vec3) {
        self.movers
            .entry(entity)
            .and_modify(|state| {
                state.target = Some(target);
                state.rejection_reported = false;
                state.invalidate_path();
            })
            .or_insert_with(|| {
                MoverState::new(Vec3::ZERO, Some(target), self.default_speed_per_tick)
            });
    }

    pub fn target_of(&self, entity: EntityId) -> Option<Vec3> {
        self.movers.get(&entity).and_then(|s| s.target)
    }

    pub fn cargo_of(&self, entity: EntityId) -> CargoClass {
        self.movers
            .get(&entity)
            .map_or(CargoClass::None, |s| s.cargo)
    }

    pub fn status_of(&self, entity: EntityId) -> Option<MovementStatusSnapshot> {
        self.movers.get(&entity).map(MoverState::status_snapshot)
    }

    pub fn cached_path_of(&self, entity: EntityId) -> Option<&CachedPawnPath> {
        self.movers
            .get(&entity)
            .and_then(|s| s.cached_path.as_ref())
    }

    pub const fn dirty_invalidations_count(&self) -> u64 {
        self.dirty_invalidations_count
    }

    pub fn tracked_count(&self) -> usize {
        self.movers.len()
    }

    pub(crate) fn allocate_path_request_id(&mut self) -> u64 {
        let id = self.next_path_request_id.max(1);
        self.next_path_request_id = id.saturating_add(1);
        id
    }

    pub(crate) fn save_state(&self) -> Result<Snapshot, SliceError> {
        let mut bytes = Vec::with_capacity(4 + self.movers.len() * 52);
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
            bytes.push(state.cargo.as_u8());
            bytes.push(state.mode.as_u8());
            match state.active_shaft_id {
                None => {
                    bytes.push(0);
                    bytes.extend_from_slice(&0u32.to_le_bytes());
                }
                Some(shaft_id) => {
                    bytes.push(1);
                    bytes.extend_from_slice(&shaft_id.to_le_bytes());
                }
            }
            bytes.extend_from_slice(&state.last_vertical_speed.to_le_bytes());
            bytes.push(u8::from(state.climb_capable));
        }
        Ok(Snapshot::new(SNAPSHOT_VERSION, bytes))
    }

    pub(crate) fn load_state(&mut self, snapshot: Snapshot) -> Result<(), SliceError> {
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
            let cargo = CargoClass::from_u8(read_slice(&mut cursor, 1)?[0])
                .map_err(|e| SliceError::new(format!("invalid cargo in snapshot: {e}")))?;
            let mode = VerticalTravelMode::from_u8(read_slice(&mut cursor, 1)?[0])
                .map_err(|e| SliceError::new(format!("invalid mode in snapshot: {e}")))?;
            let has_shaft = read_slice(&mut cursor, 1)?[0];
            let raw_shaft =
                u32::from_le_bytes(read_slice(&mut cursor, 4)?.try_into().expect("4 bytes"));
            let active_shaft_id = match has_shaft {
                0 => None,
                1 => Some(raw_shaft),
                _ => return Err(SliceError::new("invalid shaft flag in snapshot")),
            };
            let last_vertical_speed =
                f32::from_le_bytes(read_slice(&mut cursor, 4)?.try_into().expect("4 bytes"));
            let climb_capable = match read_slice(&mut cursor, 1)?[0] {
                0 => false,
                1 => true,
                _ => return Err(SliceError::new("invalid climb_capable flag in snapshot")),
            };
            movers.insert(
                EntityId::from_u64(raw_id),
                MoverState {
                    position: Vec3::new(x, y, z),
                    target,
                    speed_per_tick: speed,
                    cargo,
                    mode,
                    active_shaft_id,
                    last_vertical_speed,
                    climb_capable,
                    rejection_reported: false,
                    last_published_status: None,
                    cached_path: None,
                    pending_path_request_id: None,
                    needs_repath: target.is_some(),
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
