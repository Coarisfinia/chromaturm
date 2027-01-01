use crate::bus::{
    AsyncPathResolvedEvent, CoreCommand, CoreEvent, DispenseItemCmd, EntityMovedEvent,
    EntitySpawnedEvent, EventTopic, ExpressionChangedEvent, ItemDispensedEvent, MoveEntityCmd,
    NeedChangedEvent, PathCostProfile, PathShaftHint, ReleaseReservationCmd, RequestAsyncPathCmd,
    ReservationDeniedEvent, ReservationGrantedEvent, ReservationReleasedEvent, SetExpressionCmd,
    SetVoxelCmd, SparkEffectEvent, SpawnEntityCmd, TickOutput, TryReserveCmd, VoxelChangedEvent,
};
use crate::contract::{ContractCommandEnvelope, ContractEventEnvelope};
use crate::fallback::{CorePrimitive, ElementRegistration, FallbackChain, FallbackEntry};
use crate::typed_key::CodecError;
use crate::types::{
    EntityId, ExpressionId, NeedKind, Quat, RenderMeshId, Snapshot, Transform, TypedKeyHeader,
    Vec3, VoxelPos,
};

use super::{MAX_WIRE_FRAME_BYTES, OwnedContractTopic, StoreWireError};

pub(super) struct Decoder<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl<'a> Decoder<'a> {
    pub(super) fn new(buf: &'a [u8]) -> Self {
        Self { buf, pos: 0 }
    }

    pub(super) fn finish(self) -> Result<(), CodecError> {
        if self.pos == self.buf.len() {
            Ok(())
        } else {
            Err(CodecError::TrailingBytes)
        }
    }

    pub(super) fn take(&mut self, n: usize) -> Result<&'a [u8], CodecError> {
        let end = self.pos.checked_add(n).ok_or(CodecError::UnexpectedEof)?;
        if end > self.buf.len() {
            return Err(CodecError::UnexpectedEof);
        }
        let slice = &self.buf[self.pos..end];
        self.pos = end;
        Ok(slice)
    }

    pub(super) fn u8(&mut self) -> Result<u8, CodecError> {
        Ok(self.take(1)?[0])
    }

    pub(super) fn bool(&mut self) -> Result<bool, CodecError> {
        match self.u8()? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(CodecError::InvalidValue("bool must be 0 or 1")),
        }
    }

    pub(super) fn u16(&mut self) -> Result<u16, CodecError> {
        let b: [u8; 2] = self.take(2)?.try_into().expect("2 bytes");
        Ok(u16::from_le_bytes(b))
    }

    pub(super) fn u32(&mut self) -> Result<u32, CodecError> {
        let b: [u8; 4] = self.take(4)?.try_into().expect("4 bytes");
        Ok(u32::from_le_bytes(b))
    }

    pub(super) fn i32(&mut self) -> Result<i32, CodecError> {
        let b: [u8; 4] = self.take(4)?.try_into().expect("4 bytes");
        Ok(i32::from_le_bytes(b))
    }

    pub(super) fn u64(&mut self) -> Result<u64, CodecError> {
        let b: [u8; 8] = self.take(8)?.try_into().expect("8 bytes");
        Ok(u64::from_le_bytes(b))
    }

    pub(super) fn f32(&mut self) -> Result<f32, CodecError> {
        let b: [u8; 4] = self.take(4)?.try_into().expect("4 bytes");
        Ok(f32::from_le_bytes(b))
    }

    pub(super) fn bytes(&mut self) -> Result<Vec<u8>, CodecError> {
        let len = self.u32()? as usize;
        if len > MAX_WIRE_FRAME_BYTES {
            return Err(CodecError::InvalidValue("byte slice exceeds wire limit"));
        }
        Ok(self.take(len)?.to_vec())
    }

    pub(super) fn strings(&mut self) -> Result<Vec<String>, CodecError> {
        let mut values = Vec::new();
        for _ in 0..self.u32()? {
            values.push(self.string()?);
        }
        Ok(values)
    }
    pub(super) fn string(&mut self) -> Result<String, CodecError> {
        let raw = self.bytes()?;
        String::from_utf8(raw).map_err(|_| CodecError::InvalidUtf8)
    }

    pub(super) fn entity(&mut self) -> Result<EntityId, CodecError> {
        let index = self.u32()?;
        let generation = self.u32()?;
        Ok(EntityId::new(index, generation))
    }

    pub(super) fn voxel_pos(&mut self) -> Result<VoxelPos, CodecError> {
        Ok(VoxelPos::new(self.i32()?, self.i32()?, self.i32()?))
    }

    pub(super) fn vec3(&mut self) -> Result<Vec3, CodecError> {
        Ok(Vec3::new(self.f32()?, self.f32()?, self.f32()?))
    }

    pub(super) fn quat(&mut self) -> Result<Quat, CodecError> {
        Ok(Quat {
            x: self.f32()?,
            y: self.f32()?,
            z: self.f32()?,
            w: self.f32()?,
        })
    }

    pub(super) fn transform(&mut self) -> Result<Transform, CodecError> {
        Ok(Transform {
            position: self.vec3()?,
            rotation: self.quat()?,
            scale: self.vec3()?,
        })
    }

    pub(super) fn snapshot(&mut self) -> Result<Snapshot, CodecError> {
        let schema_version = self.u32()?;
        let payload = self.bytes()?;
        Ok(Snapshot::new(schema_version, payload))
    }

    pub(super) fn key_header(&mut self) -> Result<TypedKeyHeader, CodecError> {
        let namespace = self.string()?;
        let id = self.u64()?;
        let schema_hash = self.u64()?;
        Ok(TypedKeyHeader::new(namespace, id, schema_hash))
    }

    pub(super) fn event_topic(&mut self) -> Result<EventTopic, CodecError> {
        match self.u8()? {
            0 => Ok(EventTopic::TickStarted),
            1 => Ok(EventTopic::EntityLifecycle),
            2 => Ok(EventTopic::VoxelChanged),
            3 => Ok(EventTopic::EntityMoved),
            4 => Ok(EventTopic::NeedChanged),
            5 => Ok(EventTopic::ItemDispensed),
            6 => Ok(EventTopic::SparkEffect),
            7 => Ok(EventTopic::ExpressionChanged),
            8 => Ok(EventTopic::Reservation),
            9 => Ok(EventTopic::SliceLifecycle),
            10 => Ok(EventTopic::Contract),
            11 => Ok(EventTopic::ContractCommand),
            12 => Ok(EventTopic::AsyncPath),
            _ => Err(CodecError::InvalidValue("invalid EventTopic tag")),
        }
    }

    pub(super) fn owned_contract_topic(&mut self) -> Result<OwnedContractTopic, CodecError> {
        Ok(OwnedContractTopic {
            interface_id: self.string()?,
            schema_hash: self.u64()?,
        })
    }

    pub(super) fn element_registration(&mut self) -> Result<ElementRegistration, CodecError> {
        let element_id = self.string()?;
        let tag_count = self.u32()? as usize;
        let mut tags = Vec::with_capacity(tag_count.min(1024));
        for _ in 0..tag_count {
            tags.push(self.string()?);
        }
        let fb_count = self.u32()? as usize;
        let mut raw_entries = Vec::with_capacity(fb_count.min(1024));
        for _ in 0..fb_count {
            raw_entries.push(self.string()?);
        }
        let fallbacks = FallbackChain::from_entries(&raw_entries).unwrap_or_else(|_| {
            // Fallback safely to CorePrimitive::PropStatic if entries were malformed.
            let mut b = FallbackChain::builder();
            for s in &raw_entries {
                if let Some(FallbackEntry::SliceElement(e)) = FallbackEntry::parse(s) {
                    b = b.prefer_element(e);
                } else if let Some(FallbackEntry::Tag(t)) = FallbackEntry::parse(s) {
                    b = b.prefer_tag(t);
                }
            }
            b.floor(CorePrimitive::PropStatic)
        });
        Ok(ElementRegistration {
            element_id,
            tags,
            fallbacks,
        })
    }

    pub(super) fn core_event(&mut self) -> Result<CoreEvent, CodecError> {
        match self.u8()? {
            0 => Ok(CoreEvent::TickStarted(self.u64()?)),
            1 => {
                let entity = self.entity()?;
                let element_id = self.string()?;
                let transform = self.transform()?;
                let mesh = if self.bool()? {
                    Some(RenderMeshId(self.u64()?))
                } else {
                    None
                };
                Ok(CoreEvent::EntitySpawned(EntitySpawnedEvent {
                    entity,
                    element_id,
                    transform,
                    mesh,
                }))
            }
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
                need: NeedKind::from_u8(self.u8()?)?,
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
                expression: ExpressionId::from_u8(self.u8()?)?,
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
                    let count = self.u32()? as usize;
                    if count > 65_536 {
                        return Err(CodecError::InvalidValue("async path exceeds max length"));
                    }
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
            _ => Err(CodecError::InvalidValue("invalid CoreEvent tag")),
        }
    }

    pub(super) fn core_command(&mut self) -> Result<CoreCommand, CodecError> {
        match self.u8()? {
            0 => {
                let element_id = self.string()?;
                let transform = self.transform()?;
                let mesh = if self.bool()? {
                    Some(RenderMeshId(self.u64()?))
                } else {
                    None
                };
                Ok(CoreCommand::SpawnEntity(SpawnEntityCmd {
                    element_id,
                    transform,
                    mesh,
                }))
            }
            1 => Ok(CoreCommand::DespawnEntity(self.entity()?)),
            2 => Ok(CoreCommand::SetVoxel(SetVoxelCmd {
                pos: self.voxel_pos()?,
                material: self.u16()?,
            })),
            3 => Ok(CoreCommand::MoveEntity(MoveEntityCmd {
                entity: self.entity()?,
                transform: self.transform()?,
            })),
            4 => Ok(CoreCommand::DispenseItem(DispenseItemCmd {
                dispenser: self.entity()?,
                recipient: self.entity()?,
                item_element_id: self.string()?,
            })),
            5 => Ok(CoreCommand::EmitSpark(SparkEffectEvent {
                position: self.vec3()?,
                intensity: self.f32()?,
            })),
            6 => Ok(CoreCommand::SetExpression(SetExpressionCmd {
                entity: self.entity()?,
                expression: ExpressionId::from_u8(self.u8()?)?,
                priority: self.u8()?,
                ttl_ticks: self.u32()?,
                source_slice: self.string()?,
            })),
            7 => Ok(CoreCommand::TryReserve(TryReserveCmd {
                target: self.entity()?,
                claimant: self.entity()?,
                ttl_ticks: self.u32()?,
            })),
            8 => Ok(CoreCommand::ReleaseReservation(ReleaseReservationCmd {
                target: self.entity()?,
                claimant: self.entity()?,
            })),
            9 => Ok(CoreCommand::DispatchContract(ContractCommandEnvelope {
                interface_id: self.string()?,
                schema_hash: self.u64()?,
                payload: self.bytes()?,
            })),
            10 => {
                let slice_id = if self.bool()? {
                    Some(self.string()?)
                } else {
                    None
                };
                Ok(CoreCommand::PurgeDormantTombstones { slice_id })
            }
            11 => {
                let request_id = self.u64()?;
                let requester_entity = self.entity()?;
                let start = self.voxel_pos()?;
                let goal = self.voxel_pos()?;
                let horizontal_cost_milli = self.u32()?;
                let climb_cost_milli = if self.bool()? {
                    Some(self.u32()?)
                } else {
                    None
                };
                let max_expansions = self.u32()?;
                let hint_count = self.u32()? as usize;
                if hint_count > 1024 {
                    return Err(CodecError::InvalidValue("shaft hints exceed max limit"));
                }
                let mut shaft_hints = Vec::with_capacity(hint_count.min(128));
                for _ in 0..hint_count {
                    shaft_hints.push(PathShaftHint {
                        x: self.i32()?,
                        z: self.i32()?,
                        min_y: self.i32()?,
                        max_y: self.i32()?,
                        vertical_cost_milli: self.u32()?,
                        allow_up: self.bool()?,
                        allow_down: self.bool()?,
                    });
                }
                Ok(CoreCommand::RequestAsyncPath(RequestAsyncPathCmd {
                    request_id,
                    requester_entity,
                    start,
                    goal,
                    cost_profile: PathCostProfile {
                        horizontal_cost_milli,
                        climb_cost_milli,
                        max_expansions,
                        shaft_hints,
                    },
                }))
            }
            _ => Err(CodecError::InvalidValue("invalid CoreCommand tag")),
        }
    }

    pub(super) fn tick_output(&mut self) -> Result<TickOutput, CodecError> {
        let cmd_count = self.u32()? as usize;
        let mut commands = Vec::with_capacity(cmd_count.min(4096));
        for _ in 0..cmd_count {
            commands.push(self.core_command()?);
        }
        let ev_count = self.u32()? as usize;
        let mut events = Vec::with_capacity(ev_count.min(4096));
        for _ in 0..ev_count {
            events.push(self.core_event()?);
        }
        Ok(TickOutput { commands, events })
    }

    pub(super) fn store_wire_error(&mut self) -> Result<StoreWireError, CodecError> {
        match self.u8()? {
            0 => Ok(StoreWireError::SchemaMismatch {
                expected: self.u64()?,
                found: self.u64()?,
            }),
            1 => Ok(StoreWireError::PermissionDenied),
            2 => Ok(StoreWireError::Codec(self.string()?)),
            _ => Err(CodecError::InvalidValue("invalid StoreWireError tag")),
        }
    }
}
