use crate::bus::{CoreCommand, CoreEvent, EventTopic, TickOutput};
use crate::fallback::ElementRegistration;
use crate::types::{EntityId, Quat, Snapshot, Transform, TypedKeyHeader, Vec3, VoxelPos};

use super::{OwnedContractTopic, StoreWireError};

// ============================================================================
// Binary encoder / decoder (100% safe, zero external dependencies)
// ============================================================================

pub(super) struct Encoder {
    buf: Vec<u8>,
}

impl Encoder {
    pub(super) fn new() -> Self {
        Self {
            buf: Vec::with_capacity(256),
        }
    }

    pub(super) fn into_vec(self) -> Vec<u8> {
        self.buf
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

    pub(super) fn f32(&mut self, v: f32) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }

    pub(super) fn bytes(&mut self, slice: &[u8]) {
        self.u32(slice.len() as u32);
        self.buf.extend_from_slice(slice);
    }

    pub(super) fn strings(&mut self, values: &[String]) {
        self.u32(values.len() as u32);
        for s in values {
            self.str(s);
        }
    }
    pub(super) fn str(&mut self, s: &str) {
        self.bytes(s.as_bytes());
    }

    pub(super) fn entity(&mut self, e: EntityId) {
        self.u32(e.index);
        self.u32(e.generation);
    }

    pub(super) fn voxel_pos(&mut self, p: VoxelPos) {
        self.i32(p.x);
        self.i32(p.y);
        self.i32(p.z);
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

    pub(super) fn snapshot(&mut self, s: &Snapshot) {
        self.u32(s.schema_version);
        self.bytes(&s.payload);
    }

    pub(super) fn key_header(&mut self, k: &TypedKeyHeader) {
        self.str(&k.namespace);
        self.u64(k.id);
        self.u64(k.schema_hash);
    }

    pub(super) fn event_topic(&mut self, t: EventTopic) {
        let tag = match t {
            EventTopic::TickStarted => 0,
            EventTopic::EntityLifecycle => 1,
            EventTopic::VoxelChanged => 2,
            EventTopic::EntityMoved => 3,
            EventTopic::NeedChanged => 4,
            EventTopic::ItemDispensed => 5,
            EventTopic::SparkEffect => 6,
            EventTopic::ExpressionChanged => 7,
            EventTopic::Reservation => 8,
            EventTopic::SliceLifecycle => 9,
            EventTopic::Contract => 10,
            EventTopic::ContractCommand => 11,
            EventTopic::AsyncPath => 12,
        };
        self.u8(tag);
    }

    pub(super) fn owned_contract_topic(&mut self, t: &OwnedContractTopic) {
        self.str(&t.interface_id);
        self.u64(t.schema_hash);
    }

    pub(super) fn element_registration(&mut self, elem: &ElementRegistration) {
        self.str(&elem.element_id);
        self.u32(elem.tags.len() as u32);
        for tag in &elem.tags {
            self.str(tag);
        }
        let entries: Vec<String> = elem
            .fallbacks
            .iter()
            .map(|e| e.canonical_string())
            .collect();
        self.u32(entries.len() as u32);
        for entry in &entries {
            self.str(entry);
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
                match e.mesh {
                    Some(m) => {
                        self.bool(true);
                        self.u64(m.0);
                    }
                    None => self.bool(false),
                }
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
                        self.u32(steps.len() as u32);
                        for &p in steps {
                            self.voxel_pos(p);
                        }
                    }
                    None => self.bool(false),
                }
            }
        }
    }

    pub(super) fn core_command(&mut self, cmd: &CoreCommand) {
        match cmd {
            CoreCommand::SpawnEntity(c) => {
                self.u8(0);
                self.str(&c.element_id);
                self.transform(c.transform);
                match c.mesh {
                    Some(m) => {
                        self.bool(true);
                        self.u64(m.0);
                    }
                    None => self.bool(false),
                }
            }
            CoreCommand::DespawnEntity(id) => {
                self.u8(1);
                self.entity(*id);
            }
            CoreCommand::SetVoxel(c) => {
                self.u8(2);
                self.voxel_pos(c.pos);
                self.u16(c.material);
            }
            CoreCommand::MoveEntity(c) => {
                self.u8(3);
                self.entity(c.entity);
                self.transform(c.transform);
            }
            CoreCommand::DispenseItem(c) => {
                self.u8(4);
                self.entity(c.dispenser);
                self.entity(c.recipient);
                self.str(&c.item_element_id);
            }
            CoreCommand::EmitSpark(c) => {
                self.u8(5);
                self.vec3(c.position);
                self.f32(c.intensity);
            }
            CoreCommand::SetExpression(c) => {
                self.u8(6);
                self.entity(c.entity);
                self.u8(c.expression as u8);
                self.u8(c.priority);
                self.u32(c.ttl_ticks);
                self.str(&c.source_slice);
            }
            CoreCommand::TryReserve(c) => {
                self.u8(7);
                self.entity(c.target);
                self.entity(c.claimant);
                self.u32(c.ttl_ticks);
            }
            CoreCommand::ReleaseReservation(c) => {
                self.u8(8);
                self.entity(c.target);
                self.entity(c.claimant);
            }
            CoreCommand::DispatchContract(env) => {
                self.u8(9);
                self.str(&env.interface_id);
                self.u64(env.schema_hash);
                self.bytes(&env.payload);
            }
            CoreCommand::PurgeDormantTombstones { slice_id } => {
                self.u8(10);
                match slice_id {
                    Some(id) => {
                        self.bool(true);
                        self.str(id);
                    }
                    None => self.bool(false),
                }
            }
            CoreCommand::RequestAsyncPath(req) => {
                self.u8(11);
                self.u64(req.request_id);
                self.entity(req.requester_entity);
                self.voxel_pos(req.start);
                self.voxel_pos(req.goal);
                self.u32(req.cost_profile.horizontal_cost_milli);
                match req.cost_profile.climb_cost_milli {
                    Some(c) => {
                        self.bool(true);
                        self.u32(c);
                    }
                    None => self.bool(false),
                }
                self.u32(req.cost_profile.max_expansions);
                self.u32(req.cost_profile.shaft_hints.len() as u32);
                for h in &req.cost_profile.shaft_hints {
                    self.i32(h.x);
                    self.i32(h.z);
                    self.i32(h.min_y);
                    self.i32(h.max_y);
                    self.u32(h.vertical_cost_milli);
                    self.bool(h.allow_up);
                    self.bool(h.allow_down);
                }
            }
        }
    }

    pub(super) fn tick_output(&mut self, out: &TickOutput) {
        self.u32(out.commands.len() as u32);
        for cmd in &out.commands {
            self.core_command(cmd);
        }
        self.u32(out.events.len() as u32);
        for ev in &out.events {
            self.core_event(ev);
        }
    }

    pub(super) fn store_wire_error(&mut self, err: &StoreWireError) {
        match err {
            StoreWireError::SchemaMismatch { expected, found } => {
                self.u8(0);
                self.u64(*expected);
                self.u64(*found);
            }
            StoreWireError::PermissionDenied => self.u8(1),
            StoreWireError::Codec(msg) => {
                self.u8(2);
                self.str(msg);
            }
        }
    }
}
