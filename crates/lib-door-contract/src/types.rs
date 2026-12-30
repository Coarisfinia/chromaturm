use chromaturm_slice_sdk::{CodecError, EntityId, SchemaTyped, TypedKey, VoxelPos};

/// Canonical Tier 3 `TypedStore` namespace owned by `slice-doors`.
pub const DOORS_NAMESPACE: &str = "slice_doors";

/// Tier 3 `TypedKey` storing the live [`DoorsSummarySnapshot`] published by `slice-doors`.
pub const DOORS_SUMMARY_KEY: TypedKey<DoorsSummarySnapshot> = TypedKey::new(DOORS_NAMESPACE, 1);

/// Custom `JobKind::Custom(code)` discriminator used by `slice-doors` when queuing door-toggle jobs.
pub const DOOR_TOGGLE_JOB_CODE: u32 = 0x444F_4F52; // "DOOR"

/// Maximum door records serialized in a single [`DoorsSummarySnapshot`].
pub const MAX_DOORS_IN_SNAPSHOT: usize = 256;

/// Maximum UTF-8 byte length for a door label string.
pub(crate) const MAX_LABEL_LEN: usize = 128;

/// Authoritative open/closed state of an interactive door fixture.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
#[repr(u8)]
pub enum DoorState {
    #[default]
    Closed = 0,
    Open = 1,
}

impl DoorState {
    pub const fn as_u8(self) -> u8 {
        self as u8
    }

    pub const fn from_u8(raw: u8) -> Result<Self, CodecError> {
        match raw {
            0 => Ok(Self::Closed),
            1 => Ok(Self::Open),
            _ => Err(CodecError::InvalidValue("unknown DoorState discriminant")),
        }
    }

    pub const fn is_open(self) -> bool {
        matches!(self, Self::Open)
    }

    pub const fn is_closed(self) -> bool {
        matches!(self, Self::Closed)
    }

    pub const fn toggled(self) -> Self {
        match self {
            Self::Closed => Self::Open,
            Self::Open => Self::Closed,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Closed => "CLOSED",
            Self::Open => "OPEN",
        }
    }
}

/// Inclusive world-space voxel bounds `[min_pos, max_pos]` revealed when a linked door opens.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RevealZoneBounds {
    pub min_pos: VoxelPos,
    pub max_pos: VoxelPos,
}

impl RevealZoneBounds {
    pub const fn new(min_pos: VoxelPos, max_pos: VoxelPos) -> Self {
        Self { min_pos, max_pos }
    }

    pub const fn is_valid(self) -> bool {
        self.min_pos.x <= self.max_pos.x
            && self.min_pos.y <= self.max_pos.y
            && self.min_pos.z <= self.max_pos.z
    }

    pub fn encode_into(self, out: &mut Vec<u8>) {
        write_voxel(out, self.min_pos);
        write_voxel(out, self.max_pos);
    }

    pub fn decode_from(bytes: &[u8], cursor: &mut usize) -> Result<Self, CodecError> {
        let min_pos = read_voxel(bytes, cursor)?;
        let max_pos = read_voxel(bytes, cursor)?;
        let bounds = Self { min_pos, max_pos };
        if !bounds.is_valid() {
            return Err(CodecError::InvalidValue(
                "RevealZoneBounds min_pos must be <= max_pos on all axes",
            ));
        }
        Ok(bounds)
    }
}

/// Compact read-only snapshot of one interactive door published in [`DoorsSummarySnapshot`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DoorRecordSnapshot {
    pub door_id: EntityId,
    pub label: String,
    pub pos: VoxelPos,
    pub height_voxels: u8,
    pub state: DoorState,
    pub occludes_fog: bool,
    pub linked_reveal_zone: Option<RevealZoneBounds>,
    pub exterior_revealed: bool,
    pub pending_order_pawn: Option<EntityId>,
    pub pending_desired_state: Option<DoorState>,
}

/// Tier 3 `TypedStore` summary snapshot of all interactive doors managed by `slice-doors`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DoorsSummarySnapshot {
    pub total_doors: u32,
    pub open_doors: u32,
    pub closed_doors: u32,
    pub pending_orders: u32,
    pub zones_revealed: u32,
    pub doors: Vec<DoorRecordSnapshot>,
}

impl DoorsSummarySnapshot {
    pub fn get(&self, door_id: EntityId) -> Option<&DoorRecordSnapshot> {
        self.doors.iter().find(|d| d.door_id == door_id)
    }

    pub fn is_door_open(&self, door_id: EntityId) -> bool {
        self.get(door_id).is_some_and(|d| d.state.is_open())
    }

    pub fn is_door_closed(&self, door_id: EntityId) -> bool {
        self.get(door_id).is_some_and(|d| d.state.is_closed())
    }
}

impl SchemaTyped for DoorsSummarySnapshot {
    const SCHEMA_NAME: &'static str = "chromaturm:lib_door_contract/doors_summary:v1";

    fn encode(&self) -> Vec<u8> {
        let count = self.doors.len().min(MAX_DOORS_IN_SNAPSHOT);
        let mut out = Vec::with_capacity(24 + count * 64);
        out.extend_from_slice(&self.total_doors.to_le_bytes());
        out.extend_from_slice(&self.open_doors.to_le_bytes());
        out.extend_from_slice(&self.closed_doors.to_le_bytes());
        out.extend_from_slice(&self.pending_orders.to_le_bytes());
        out.extend_from_slice(&self.zones_revealed.to_le_bytes());
        out.extend_from_slice(&u32::try_from(count).unwrap_or(0).to_le_bytes());
        for door in self.doors.iter().take(count) {
            out.extend_from_slice(&door.door_id.to_u64().to_le_bytes());
            write_str(&mut out, &door.label);
            write_voxel(&mut out, door.pos);
            out.push(door.height_voxels);
            out.push(door.state.as_u8());
            out.push(u8::from(door.occludes_fog));
            write_opt_zone(&mut out, door.linked_reveal_zone);
            out.push(u8::from(door.exterior_revealed));
            write_opt_entity(&mut out, door.pending_order_pawn);
            write_opt_door_state(&mut out, door.pending_desired_state);
        }
        out
    }

    fn decode(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut cursor = 0usize;
        let total_doors = read_u32(bytes, &mut cursor)?;
        let open_doors = read_u32(bytes, &mut cursor)?;
        let closed_doors = read_u32(bytes, &mut cursor)?;
        let pending_orders = read_u32(bytes, &mut cursor)?;
        let zones_revealed = read_u32(bytes, &mut cursor)?;
        let count = read_u32(bytes, &mut cursor)? as usize;
        if count > MAX_DOORS_IN_SNAPSHOT {
            return Err(CodecError::InvalidValue(
                "DoorsSummarySnapshot door count exceeds limit",
            ));
        }
        let mut doors = Vec::with_capacity(count);
        for _ in 0..count {
            let door_id = EntityId::from_u64(read_u64(bytes, &mut cursor)?);
            let label = read_str(bytes, &mut cursor)?;
            let pos = read_voxel(bytes, &mut cursor)?;
            let height_voxels = read_u8(bytes, &mut cursor)?;
            let state = DoorState::from_u8(read_u8(bytes, &mut cursor)?)?;
            let occludes_fog = read_bool(bytes, &mut cursor)?;
            let linked_reveal_zone = read_opt_zone(bytes, &mut cursor)?;
            let exterior_revealed = read_bool(bytes, &mut cursor)?;
            let pending_order_pawn = read_opt_entity(bytes, &mut cursor)?;
            let pending_desired_state = read_opt_door_state(bytes, &mut cursor)?;
            doors.push(DoorRecordSnapshot {
                door_id,
                label,
                pos,
                height_voxels,
                state,
                occludes_fog,
                linked_reveal_zone,
                exterior_revealed,
                pending_order_pawn,
                pending_desired_state,
            });
        }
        ensure_eof(bytes, cursor)?;
        Ok(Self {
            total_doors,
            open_doors,
            closed_doors,
            pending_orders,
            zones_revealed,
            doors,
        })
    }
}

pub(crate) fn write_voxel(out: &mut Vec<u8>, pos: VoxelPos) {
    out.extend_from_slice(&pos.x.to_le_bytes());
    out.extend_from_slice(&pos.y.to_le_bytes());
    out.extend_from_slice(&pos.z.to_le_bytes());
}

pub(crate) fn write_str(out: &mut Vec<u8>, s: &str) {
    let mut end = s.len().min(MAX_LABEL_LEN);
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    let bytes = &s.as_bytes()[..end];
    let len = u32::try_from(bytes.len()).unwrap_or(0);
    out.extend_from_slice(&len.to_le_bytes());
    out.extend_from_slice(bytes);
}

pub(crate) fn write_opt_entity(out: &mut Vec<u8>, entity: Option<EntityId>) {
    match entity {
        Some(id) => {
            out.push(1);
            out.extend_from_slice(&id.to_u64().to_le_bytes());
        }
        None => out.push(0),
    }
}

pub(crate) fn write_opt_door_state(out: &mut Vec<u8>, state: Option<DoorState>) {
    match state {
        Some(s) => {
            out.push(1);
            out.push(s.as_u8());
        }
        None => out.push(0),
    }
}

pub(crate) fn write_opt_zone(out: &mut Vec<u8>, zone: Option<RevealZoneBounds>) {
    match zone {
        Some(z) => {
            out.push(1);
            z.encode_into(out);
        }
        None => out.push(0),
    }
}

pub(crate) fn read_slice<'a>(
    bytes: &'a [u8],
    cursor: &mut usize,
    len: usize,
) -> Result<&'a [u8], CodecError> {
    let end = cursor.checked_add(len).ok_or(CodecError::UnexpectedEof)?;
    if end > bytes.len() {
        return Err(CodecError::UnexpectedEof);
    }
    let slice = &bytes[*cursor..end];
    *cursor = end;
    Ok(slice)
}

pub(crate) fn read_u8(bytes: &[u8], cursor: &mut usize) -> Result<u8, CodecError> {
    Ok(read_slice(bytes, cursor, 1)?[0])
}

pub(crate) fn read_u16(bytes: &[u8], cursor: &mut usize) -> Result<u16, CodecError> {
    Ok(u16::from_le_bytes(
        read_slice(bytes, cursor, 2)?.try_into().expect("2"),
    ))
}

pub(crate) fn read_bool(bytes: &[u8], cursor: &mut usize) -> Result<bool, CodecError> {
    match read_u8(bytes, cursor)? {
        0 => Ok(false),
        1 => Ok(true),
        _ => Err(CodecError::InvalidValue("bool must be 0 or 1")),
    }
}

pub(crate) fn read_u32(bytes: &[u8], cursor: &mut usize) -> Result<u32, CodecError> {
    Ok(u32::from_le_bytes(
        read_slice(bytes, cursor, 4)?.try_into().expect("4"),
    ))
}

pub(crate) fn read_i32(bytes: &[u8], cursor: &mut usize) -> Result<i32, CodecError> {
    Ok(i32::from_le_bytes(
        read_slice(bytes, cursor, 4)?.try_into().expect("4"),
    ))
}

pub(crate) fn read_u64(bytes: &[u8], cursor: &mut usize) -> Result<u64, CodecError> {
    Ok(u64::from_le_bytes(
        read_slice(bytes, cursor, 8)?.try_into().expect("8"),
    ))
}

pub(crate) fn read_voxel(bytes: &[u8], cursor: &mut usize) -> Result<VoxelPos, CodecError> {
    Ok(VoxelPos::new(
        read_i32(bytes, cursor)?,
        read_i32(bytes, cursor)?,
        read_i32(bytes, cursor)?,
    ))
}

pub(crate) fn read_str(bytes: &[u8], cursor: &mut usize) -> Result<String, CodecError> {
    let len = read_u32(bytes, cursor)? as usize;
    if len > MAX_LABEL_LEN {
        return Err(CodecError::InvalidValue("string length exceeds limit"));
    }
    let raw = read_slice(bytes, cursor, len)?;
    String::from_utf8(raw.to_vec()).map_err(|_| CodecError::InvalidUtf8)
}

pub(crate) fn read_opt_entity(
    bytes: &[u8],
    cursor: &mut usize,
) -> Result<Option<EntityId>, CodecError> {
    if read_bool(bytes, cursor)? {
        Ok(Some(EntityId::from_u64(read_u64(bytes, cursor)?)))
    } else {
        Ok(None)
    }
}

pub(crate) fn read_opt_door_state(
    bytes: &[u8],
    cursor: &mut usize,
) -> Result<Option<DoorState>, CodecError> {
    if read_bool(bytes, cursor)? {
        Ok(Some(DoorState::from_u8(read_u8(bytes, cursor)?)?))
    } else {
        Ok(None)
    }
}

pub(crate) fn read_opt_zone(
    bytes: &[u8],
    cursor: &mut usize,
) -> Result<Option<RevealZoneBounds>, CodecError> {
    if read_bool(bytes, cursor)? {
        Ok(Some(RevealZoneBounds::decode_from(bytes, cursor)?))
    } else {
        Ok(None)
    }
}

pub(crate) fn ensure_eof(bytes: &[u8], cursor: usize) -> Result<(), CodecError> {
    if cursor == bytes.len() {
        Ok(())
    } else {
        Err(CodecError::TrailingBytes)
    }
}
