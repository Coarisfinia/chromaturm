//! Authoritative state and lossless versioned binary snapshot codec for `slice-doors`.

use std::collections::BTreeMap;

use chromaturm_slice_sdk::{CodecError, EntityId, SliceError, Snapshot, VoxelMaterialId, VoxelPos};
use lib_door_contract::{DoorRecordSnapshot, DoorState, DoorsSummarySnapshot, RevealZoneBounds};
use lib_jobs_contract::JobId;

pub const SNAPSHOT_VERSION: u32 = 1;
const MAX_SNAPSHOT_DOORS: usize = 512;
const MAX_SNAPSHOT_ORDERS: usize = 512;
const MAX_LABEL_LEN: usize = 128;

/// Base JobId offset reserved for `slice-doors` generated toggle jobs so they never collide
/// with user/showcase job IDs.
pub const DOOR_JOB_ID_BASE: u64 = 0xD000_0000_0000_0001;

/// Authoritative record of a single interactive door fixture.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DoorRecord {
    pub door_id: EntityId,
    pub label: String,
    pub pos: VoxelPos,
    pub height_voxels: u8,
    pub state: DoorState,
    pub occludes_fog: bool,
    pub linked_reveal_zone: Option<RevealZoneBounds>,
    pub exterior_revealed: bool,
    pub closed_material: VoxelMaterialId,
}

/// Active pawn door-toggle order tracked until its `slice-jobs` job completes or cancels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PendingDoorOrder {
    pub job_id: JobId,
    pub door_id: EntityId,
    pub pawn_id: EntityId,
    pub desired_state: DoorState,
}

/// Uniform vertical slice owning interactive doors, toggle orders, and fog-reveal triggers.
#[derive(Debug, Clone)]
pub struct DoorsSlice {
    pub(crate) doors: BTreeMap<EntityId, DoorRecord>,
    pub(crate) orders_by_job: BTreeMap<JobId, PendingDoorOrder>,
    pub(crate) active_job_by_door: BTreeMap<EntityId, JobId>,
    pub(crate) next_job_seq: u64,
    pub(crate) zones_revealed: u32,
    pub(crate) last_published_summary: Option<DoorsSummarySnapshot>,
}

impl Default for DoorsSlice {
    fn default() -> Self {
        Self::new()
    }
}

impl DoorsSlice {
    pub fn new() -> Self {
        Self {
            doors: BTreeMap::new(),
            orders_by_job: BTreeMap::new(),
            active_job_by_door: BTreeMap::new(),
            next_job_seq: 0,
            zones_revealed: 0,
            last_published_summary: None,
        }
    }

    pub fn door_count(&self) -> usize {
        self.doors.len()
    }

    pub fn get_door(&self, door_id: EntityId) -> Option<&DoorRecord> {
        self.doors.get(&door_id)
    }

    pub(crate) fn allocate_job_id(&mut self) -> JobId {
        let id = JobId::new(DOOR_JOB_ID_BASE.wrapping_add(self.next_job_seq));
        self.next_job_seq = self.next_job_seq.saturating_add(1);
        id
    }

    pub fn summary_snapshot(&self) -> DoorsSummarySnapshot {
        let mut open_doors = 0u32;
        let mut closed_doors = 0u32;
        let mut doors = Vec::with_capacity(self.doors.len());

        for rec in self.doors.values() {
            if rec.state.is_open() {
                open_doors = open_doors.saturating_add(1);
            } else {
                closed_doors = closed_doors.saturating_add(1);
            }
            let pending = self
                .active_job_by_door
                .get(&rec.door_id)
                .and_then(|jid| self.orders_by_job.get(jid));
            doors.push(DoorRecordSnapshot {
                door_id: rec.door_id,
                label: rec.label.clone(),
                pos: rec.pos,
                height_voxels: rec.height_voxels,
                state: rec.state,
                occludes_fog: rec.occludes_fog,
                linked_reveal_zone: rec.linked_reveal_zone,
                exterior_revealed: rec.exterior_revealed,
                pending_order_pawn: pending.map(|o| o.pawn_id),
                pending_desired_state: pending.map(|o| o.desired_state),
            });
        }

        DoorsSummarySnapshot {
            total_doors: self.doors.len() as u32,
            open_doors,
            closed_doors,
            pending_orders: self.orders_by_job.len() as u32,
            zones_revealed: self.zones_revealed,
            doors,
        }
    }

    pub(crate) fn save_state(&self) -> Result<Snapshot, SliceError> {
        let mut out = Vec::new();
        out.extend_from_slice(&self.next_job_seq.to_le_bytes());
        out.extend_from_slice(&self.zones_revealed.to_le_bytes());

        let door_count = u32::try_from(self.doors.len())
            .map_err(|_| SliceError::new("too many doors for snapshot"))?;
        out.extend_from_slice(&door_count.to_le_bytes());
        for rec in self.doors.values() {
            out.extend_from_slice(&rec.door_id.to_u64().to_le_bytes());
            write_str(&mut out, &rec.label);
            write_voxel(&mut out, rec.pos);
            out.push(rec.height_voxels);
            out.push(rec.state.as_u8());
            out.push(u8::from(rec.occludes_fog));
            match rec.linked_reveal_zone {
                Some(z) => {
                    out.push(1);
                    z.encode_into(&mut out);
                }
                None => out.push(0),
            }
            out.push(u8::from(rec.exterior_revealed));
            out.extend_from_slice(&rec.closed_material.to_le_bytes());
        }

        let order_count = u32::try_from(self.orders_by_job.len())
            .map_err(|_| SliceError::new("too many pending door orders for snapshot"))?;
        out.extend_from_slice(&order_count.to_le_bytes());
        for order in self.orders_by_job.values() {
            out.extend_from_slice(&order.job_id.to_u64().to_le_bytes());
            out.extend_from_slice(&order.door_id.to_u64().to_le_bytes());
            out.extend_from_slice(&order.pawn_id.to_u64().to_le_bytes());
            out.push(order.desired_state.as_u8());
        }

        Ok(Snapshot::new(SNAPSHOT_VERSION, out))
    }

    pub(crate) fn load_state(&mut self, snapshot: Snapshot) -> Result<(), SliceError> {
        if snapshot.schema_version != SNAPSHOT_VERSION {
            return Err(SliceError::new(format!(
                "unsupported slice-doors snapshot version {}",
                snapshot.schema_version
            )));
        }
        let bytes = &snapshot.payload;
        let map_err = |e: CodecError| SliceError::new(format!("corrupt slice-doors snapshot: {e}"));
        let mut cursor = 0usize;

        let next_job_seq = read_u64(bytes, &mut cursor).map_err(map_err)?;
        let zones_revealed = read_u32(bytes, &mut cursor).map_err(map_err)?;

        let door_count = read_u32(bytes, &mut cursor).map_err(map_err)? as usize;
        if door_count > MAX_SNAPSHOT_DOORS {
            return Err(SliceError::new("snapshot door count exceeds limit"));
        }
        let mut doors = BTreeMap::new();
        for _ in 0..door_count {
            let door_id = EntityId::from_u64(read_u64(bytes, &mut cursor).map_err(map_err)?);
            let label = read_str(bytes, &mut cursor).map_err(map_err)?;
            let pos = read_voxel(bytes, &mut cursor).map_err(map_err)?;
            let height_voxels = read_u8(bytes, &mut cursor).map_err(map_err)?.clamp(1, 4);
            let state = DoorState::from_u8(read_u8(bytes, &mut cursor).map_err(map_err)?)
                .map_err(map_err)?;
            let occludes_fog = read_bool(bytes, &mut cursor).map_err(map_err)?;
            let linked_reveal_zone = if read_bool(bytes, &mut cursor).map_err(map_err)? {
                Some(RevealZoneBounds::decode_from(bytes, &mut cursor).map_err(map_err)?)
            } else {
                None
            };
            let exterior_revealed = read_bool(bytes, &mut cursor).map_err(map_err)?;
            let closed_material = read_u16(bytes, &mut cursor).map_err(map_err)?;
            doors.insert(
                door_id,
                DoorRecord {
                    door_id,
                    label,
                    pos,
                    height_voxels,
                    state,
                    occludes_fog,
                    linked_reveal_zone,
                    exterior_revealed,
                    closed_material,
                },
            );
        }

        let order_count = read_u32(bytes, &mut cursor).map_err(map_err)? as usize;
        if order_count > MAX_SNAPSHOT_ORDERS {
            return Err(SliceError::new("snapshot order count exceeds limit"));
        }
        let mut orders_by_job = BTreeMap::new();
        let mut active_job_by_door = BTreeMap::new();
        for _ in 0..order_count {
            let job_id = JobId::new(read_u64(bytes, &mut cursor).map_err(map_err)?);
            let door_id = EntityId::from_u64(read_u64(bytes, &mut cursor).map_err(map_err)?);
            let pawn_id = EntityId::from_u64(read_u64(bytes, &mut cursor).map_err(map_err)?);
            let desired_state = DoorState::from_u8(read_u8(bytes, &mut cursor).map_err(map_err)?)
                .map_err(map_err)?;
            if !doors.contains_key(&door_id) {
                return Err(SliceError::new(
                    "slice-doors snapshot order references unknown door_id",
                ));
            }
            if orders_by_job.contains_key(&job_id) || active_job_by_door.contains_key(&door_id) {
                return Err(SliceError::new(
                    "slice-doors snapshot contains duplicate pending job_id or door_id",
                ));
            }
            orders_by_job.insert(
                job_id,
                PendingDoorOrder {
                    job_id,
                    door_id,
                    pawn_id,
                    desired_state,
                },
            );
            active_job_by_door.insert(door_id, job_id);
        }

        if cursor != bytes.len() {
            return Err(SliceError::new("trailing bytes in slice-doors snapshot"));
        }

        self.doors = doors;
        self.orders_by_job = orders_by_job;
        self.active_job_by_door = active_job_by_door;
        self.next_job_seq = next_job_seq;
        self.zones_revealed = zones_revealed;
        self.last_published_summary = None;
        Ok(())
    }
}

fn write_voxel(out: &mut Vec<u8>, pos: VoxelPos) {
    out.extend_from_slice(&pos.x.to_le_bytes());
    out.extend_from_slice(&pos.y.to_le_bytes());
    out.extend_from_slice(&pos.z.to_le_bytes());
}

fn write_str(out: &mut Vec<u8>, s: &str) {
    let mut end = s.len().min(MAX_LABEL_LEN);
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    let bytes = &s.as_bytes()[..end];
    let len = u32::try_from(bytes.len()).unwrap_or(0);
    out.extend_from_slice(&len.to_le_bytes());
    out.extend_from_slice(bytes);
}

fn read_slice<'a>(bytes: &'a [u8], cursor: &mut usize, len: usize) -> Result<&'a [u8], CodecError> {
    let end = cursor.checked_add(len).ok_or(CodecError::UnexpectedEof)?;
    if end > bytes.len() {
        return Err(CodecError::UnexpectedEof);
    }
    let slice = &bytes[*cursor..end];
    *cursor = end;
    Ok(slice)
}

fn read_u8(bytes: &[u8], cursor: &mut usize) -> Result<u8, CodecError> {
    Ok(read_slice(bytes, cursor, 1)?[0])
}

fn read_u16(bytes: &[u8], cursor: &mut usize) -> Result<u16, CodecError> {
    Ok(u16::from_le_bytes(
        read_slice(bytes, cursor, 2)?.try_into().expect("2"),
    ))
}

fn read_bool(bytes: &[u8], cursor: &mut usize) -> Result<bool, CodecError> {
    match read_u8(bytes, cursor)? {
        0 => Ok(false),
        1 => Ok(true),
        _ => Err(CodecError::InvalidValue("bool must be 0 or 1")),
    }
}

fn read_u32(bytes: &[u8], cursor: &mut usize) -> Result<u32, CodecError> {
    Ok(u32::from_le_bytes(
        read_slice(bytes, cursor, 4)?.try_into().expect("4"),
    ))
}

fn read_i32(bytes: &[u8], cursor: &mut usize) -> Result<i32, CodecError> {
    Ok(i32::from_le_bytes(
        read_slice(bytes, cursor, 4)?.try_into().expect("4"),
    ))
}

fn read_u64(bytes: &[u8], cursor: &mut usize) -> Result<u64, CodecError> {
    Ok(u64::from_le_bytes(
        read_slice(bytes, cursor, 8)?.try_into().expect("8"),
    ))
}

fn read_voxel(bytes: &[u8], cursor: &mut usize) -> Result<VoxelPos, CodecError> {
    Ok(VoxelPos::new(
        read_i32(bytes, cursor)?,
        read_i32(bytes, cursor)?,
        read_i32(bytes, cursor)?,
    ))
}

fn read_str(bytes: &[u8], cursor: &mut usize) -> Result<String, CodecError> {
    let len = read_u32(bytes, cursor)? as usize;
    if len > MAX_LABEL_LEN {
        return Err(CodecError::InvalidValue("string length exceeds limit"));
    }
    let raw = read_slice(bytes, cursor, len)?;
    String::from_utf8(raw.to_vec()).map_err(|_| CodecError::InvalidUtf8)
}
