//! Deterministic binary codec for queued [`CoreEvent`] entries in save snapshots.

use chromaturm_slice_sdk::{
    AsyncPathResolvedEvent, ContractCommandEnvelope, ContractEventEnvelope, CoreEvent, EntityId,
    EntityMovedEvent, EntitySpawnedEvent, ExpressionChangedEvent, ExpressionId, ItemDispensedEvent,
    NeedChangedEvent, NeedKind, Quat, RenderMeshId, ReservationDeniedEvent,
    ReservationGrantedEvent, ReservationReleasedEvent, SparkEffectEvent, Transform, Vec3,
    VoxelChangedEvent, VoxelPos,
};

use super::SaveError;

/// Maximum byte length accepted for a single string/blob field during decoding (64 MiB).
pub(super) const MAX_BLOB_BYTES: usize = 64 * 1024 * 1024;
/// Maximum collection item count accepted during decoding (1,048,576 items).
pub(super) const MAX_COLLECTION_ITEMS: usize = 1_048_576;

pub(super) struct SaveWriter {
    pub(super) buf: Vec<u8>,
}

impl SaveWriter {
    pub(super) fn new() -> Self {
        Self {
            buf: Vec::with_capacity(4096),
        }
    }

    pub(super) fn u8(&mut self, v: u8) {
        self.buf.push(v);
    }

    pub(super) fn bool(&mut self, v: bool) {
        self.buf.push(u8::from(v));
    }

    pub(super) fn u16(&mut self, v: u16) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }

    pub(super) fn u32(&mut self, v: u32) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }

    pub(super) fn i32(&mut self, v: i32) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }

    pub(super) fn u64(&mut self, v: u64) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }

    /// Canonicalizes `-0.0` to `+0.0` so floating-point bit patterns are strictly deterministic.
    pub(super) fn f32(&mut self, v: f32) {
        let canonical = if v == 0.0 { 0.0_f32 } else { v };
        self.buf
            .extend_from_slice(&canonical.to_bits().to_le_bytes());
    }

    pub(super) fn bytes(&mut self, data: &[u8]) {
        self.u32(u32::try_from(data.len()).expect("save blob exceeds u32::MAX"));
        self.buf.extend_from_slice(data);
    }

    pub(super) fn str(&mut self, s: &str) {
        self.bytes(s.as_bytes());
    }

    pub(super) fn entity(&mut self, id: EntityId) {
        self.u64(id.to_u64());
    }

    pub(super) fn voxel_pos(&mut self, pos: VoxelPos) {
        self.i32(pos.x);
        self.i32(pos.y);
        self.i32(pos.z);
    }

    pub(super) fn vec3(&mut self, v: Vec3) {
        self.f32(v.x);
        self.f32(v.y);
        self.f32(v.z);
    }

    pub(super) fn quat(&mut self, q: Quat) {
        self.f32(q.x);
        self.f32(q.y);
        self.f32(q.z);
        self.f32(q.w);
    }

    pub(super) fn transform(&mut self, t: Transform) {
        self.vec3(t.position);
        self.quat(t.rotation);
        self.vec3(t.scale);
    }

    pub(super) fn opt_mesh(&mut self, mesh: Option<RenderMeshId>) {
        match mesh {
            Some(m) => {
                self.bool(true);
                self.u64(m.0);
            }
            None => self.bool(false),
        }
    }

    pub(super) fn core_event(&mut self, ev: &CoreEvent) {
        match ev {
            CoreEvent::TickStarted(t) => {
                self.u8(0);
                self.u64(*t);
            }
            CoreEvent::EntitySpawned(e) => {
                self.u8(1);
                self.entity(e.entity);
                self.str(&e.element_id);
                self.transform(e.transform);
                self.opt_mesh(e.mesh);
            }
            CoreEvent::EntityDespawned(id) => {
                self.u8(2);
                self.entity(*id);
            }
            CoreEvent::VoxelChanged(e) => {
                self.u8(3);
                self.voxel_pos(e.pos);
                self.u16(e.old_material);
                self.u16(e.new_material);
            }
            CoreEvent::EntityMoved(e) => {
                self.u8(4);
                self.entity(e.entity);
                self.transform(e.from);
                self.transform(e.to);
            }
            CoreEvent::NeedChanged(e) => {
                self.u8(5);
                self.entity(e.entity);
                self.u8(e.need as u8);
                self.f32(e.delta);
                self.f32(e.new_value);
            }
            CoreEvent::ItemDispensed(e) => {
                self.u8(6);
                self.entity(e.dispenser);
                self.entity(e.recipient);
                self.str(&e.item_element_id);
                self.vec3(e.position);
            }
            CoreEvent::SparkEffect(e) => {
                self.u8(7);
                self.vec3(e.position);
                self.f32(e.intensity);
            }
            CoreEvent::ExpressionChanged(e) => {
                self.u8(8);
                self.entity(e.entity);
                self.u8(e.expression as u8);
            }
            CoreEvent::ReservationGranted(e) => {
                self.u8(9);
                self.entity(e.target);
                self.entity(e.claimant);
                self.u64(e.expires_at_tick);
            }
            CoreEvent::ReservationDenied(e) => {
                self.u8(10);
                self.entity(e.target);
                self.entity(e.claimant);
                self.entity(e.current_holder);
            }
            CoreEvent::ReservationReleased(e) => {
                self.u8(11);
                self.entity(e.target);
                self.entity(e.claimant);
            }
            CoreEvent::SliceMounted(id) => {
                self.u8(12);
                self.str(id);
            }
            CoreEvent::SliceUnmounted(id) => {
                self.u8(13);
                self.str(id);
            }
            CoreEvent::Contract(env) => {
                self.u8(14);
                self.str(&env.interface_id);
                self.u64(env.schema_hash);
                self.bytes(&env.payload);
            }
            CoreEvent::ContractCommand(env) => {
                self.u8(15);
                self.str(&env.interface_id);
                self.u64(env.schema_hash);
                self.bytes(&env.payload);
            }
            CoreEvent::AsyncPathResolved(ev) => {
                self.u8(16);
                self.u64(ev.request_id);
                self.entity(ev.requester_entity);
                self.u64(ev.origin_tick);
                match &ev.path {
                    Some(steps) => {
                        self.bool(true);
                        self.u32(u32::try_from(steps.len()).expect("path exceeds u32::MAX"));
                        for &p in steps {
                            self.voxel_pos(p);
                        }
                    }
                    None => self.bool(false),
                }
            }
        }
    }
}

pub(super) struct SaveReader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> SaveReader<'a> {
    pub(super) fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    pub(super) fn ensure_eof(&self) -> Result<(), SaveError> {
        if self.pos == self.data.len() {
            Ok(())
        } else {
            Err(SaveError::TrailingBytes)
        }
    }

    pub(super) fn take(&mut self, n: usize) -> Result<&'a [u8], SaveError> {
        let end = self.pos.checked_add(n).ok_or(SaveError::Truncated)?;
        if end > self.data.len() {
            return Err(SaveError::Truncated);
        }
        let slice = &self.data[self.pos..end];
        self.pos = end;
        Ok(slice)
    }

    pub(super) fn u8(&mut self) -> Result<u8, SaveError> {
        Ok(self.take(1)?[0])
    }

    pub(super) fn bool(&mut self) -> Result<bool, SaveError> {
        match self.u8()? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(SaveError::InvalidData("invalid bool byte")),
        }
    }

    pub(super) fn u16(&mut self) -> Result<u16, SaveError> {
        let bytes = self.take(2)?;
        Ok(u16::from_le_bytes([bytes[0], bytes[1]]))
    }

    pub(super) fn u32(&mut self) -> Result<u32, SaveError> {
        let bytes = self.take(4)?;
        Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    }

    pub(super) fn i32(&mut self) -> Result<i32, SaveError> {
        let bytes = self.take(4)?;
        Ok(i32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    }

    pub(super) fn u64(&mut self) -> Result<u64, SaveError> {
        let bytes = self.take(8)?;
        Ok(u64::from_le_bytes([
            bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7],
        ]))
    }

    pub(super) fn f32(&mut self) -> Result<f32, SaveError> {
        let v = f32::from_bits(self.u32()?);
        if !v.is_finite() {
            return Err(SaveError::InvalidData("non-finite float in save payload"));
        }
        Ok(v)
    }

    pub(super) fn count(&mut self) -> Result<usize, SaveError> {
        let n = self.u32()? as usize;
        if n > MAX_COLLECTION_ITEMS {
            return Err(SaveError::InvalidData(
                "collection count exceeds safety cap",
            ));
        }
        Ok(n)
    }

    pub(super) fn bytes(&mut self) -> Result<Vec<u8>, SaveError> {
        let len = self.u32()? as usize;
        if len > MAX_BLOB_BYTES {
            return Err(SaveError::InvalidData("blob length exceeds safety cap"));
        }
        Ok(self.take(len)?.to_vec())
    }

    pub(super) fn string(&mut self) -> Result<String, SaveError> {
        let raw = self.bytes()?;
        String::from_utf8(raw).map_err(|_| SaveError::InvalidUtf8)
    }

    pub(super) fn entity(&mut self) -> Result<EntityId, SaveError> {
        Ok(EntityId::from_u64(self.u64()?))
    }

    pub(super) fn voxel_pos(&mut self) -> Result<VoxelPos, SaveError> {
        Ok(VoxelPos::new(self.i32()?, self.i32()?, self.i32()?))
    }

    pub(super) fn vec3(&mut self) -> Result<Vec3, SaveError> {
        Ok(Vec3::new(self.f32()?, self.f32()?, self.f32()?))
    }

    pub(super) fn quat(&mut self) -> Result<Quat, SaveError> {
        Ok(Quat {
            x: self.f32()?,
            y: self.f32()?,
            z: self.f32()?,
            w: self.f32()?,
        })
    }

    pub(super) fn transform(&mut self) -> Result<Transform, SaveError> {
        Ok(Transform {
            position: self.vec3()?,
            rotation: self.quat()?,
            scale: self.vec3()?,
        })
    }

    pub(super) fn opt_mesh(&mut self) -> Result<Option<RenderMeshId>, SaveError> {
        if self.bool()? {
            Ok(Some(RenderMeshId(self.u64()?)))
        } else {
            Ok(None)
        }
    }

    pub(super) fn core_event(&mut self) -> Result<CoreEvent, SaveError> {
        match self.u8()? {
            0 => Ok(CoreEvent::TickStarted(self.u64()?)),
            1 => Ok(CoreEvent::EntitySpawned(EntitySpawnedEvent {
                entity: self.entity()?,
                element_id: self.string()?,
                transform: self.transform()?,
                mesh: self.opt_mesh()?,
            })),
            2 => Ok(CoreEvent::EntityDespawned(self.entity()?)),
            3 => Ok(CoreEvent::VoxelChanged(VoxelChangedEvent {
                pos: self.voxel_pos()?,
                old_material: self.u16()?,
                new_material: self.u16()?,
            })),
            4 => Ok(CoreEvent::EntityMoved(EntityMovedEvent {
                entity: self.entity()?,
                from: self.transform()?,
                to: self.transform()?,
            })),
            5 => Ok(CoreEvent::NeedChanged(NeedChangedEvent {
                entity: self.entity()?,
                need: NeedKind::from_u8(self.u8()?)
                    .map_err(|_| SaveError::InvalidData("invalid NeedKind"))?,
                delta: self.f32()?,
                new_value: self.f32()?,
            })),
            6 => Ok(CoreEvent::ItemDispensed(ItemDispensedEvent {
                dispenser: self.entity()?,
                recipient: self.entity()?,
                item_element_id: self.string()?,
                position: self.vec3()?,
            })),
            7 => Ok(CoreEvent::SparkEffect(SparkEffectEvent {
                position: self.vec3()?,
                intensity: self.f32()?,
            })),
            8 => Ok(CoreEvent::ExpressionChanged(ExpressionChangedEvent {
                entity: self.entity()?,
                expression: ExpressionId::from_u8(self.u8()?)
                    .map_err(|_| SaveError::InvalidData("invalid ExpressionId"))?,
            })),
            9 => Ok(CoreEvent::ReservationGranted(ReservationGrantedEvent {
                target: self.entity()?,
                claimant: self.entity()?,
                expires_at_tick: self.u64()?,
            })),
            10 => Ok(CoreEvent::ReservationDenied(ReservationDeniedEvent {
                target: self.entity()?,
                claimant: self.entity()?,
                current_holder: self.entity()?,
            })),
            11 => Ok(CoreEvent::ReservationReleased(ReservationReleasedEvent {
                target: self.entity()?,
                claimant: self.entity()?,
            })),
            12 => Ok(CoreEvent::SliceMounted(self.string()?)),
            13 => Ok(CoreEvent::SliceUnmounted(self.string()?)),
            14 => Ok(CoreEvent::Contract(ContractEventEnvelope {
                interface_id: self.string()?,
                schema_hash: self.u64()?,
                payload: self.bytes()?,
            })),
            15 => Ok(CoreEvent::ContractCommand(ContractCommandEnvelope {
                interface_id: self.string()?,
                schema_hash: self.u64()?,
                payload: self.bytes()?,
            })),
            16 => {
                let request_id = self.u64()?;
                let requester_entity = self.entity()?;
                let origin_tick = self.u64()?;
                let path = if self.bool()? {
                    let count = self.count()?;
                    let mut steps = Vec::with_capacity(count.min(4096));
                    for _ in 0..count {
                        steps.push(self.voxel_pos()?);
                    }
                    Some(steps)
                } else {
                    None
                };
                Ok(CoreEvent::AsyncPathResolved(AsyncPathResolvedEvent {
                    request_id,
                    requester_entity,
                    origin_tick,
                    path,
                }))
            }
            _ => Err(SaveError::InvalidData("invalid CoreEvent tag")),
        }
    }
}
