//! Strictly typed binary wire protocol and WASI 0.3 (`wasm32-wasip3`) guest runner
//! bridging `core-sim`'s Wasmtime host and uniform vertical slices without any `unsafe` code.
//!
//! Every message mirrors `wit/core-protocol.wit` 1:1 (Tier 1 Core types, Tier 2 `Snapshot`,
//! Tier 3 `RawTypedStore`, Tier 4 `ContractTopic` / envelopes, and read-only `WorldQuery`).
//! Length-prefixed frames (`u32` LE length + payload) travel over WASI 0.3 stdin/stdout
//! streams so slices compile cleanly to `wasm32-wasip3` under `#![forbid(unsafe_code)]`.

use std::io::{self, Read, Write};

use crate::bus::{
    CoreCommand, CoreEvent, DispenseItemCmd, EntityMovedEvent, EntitySpawnedEvent, EventTopic,
    ExpressionChangedEvent, ItemDispensedEvent, MoveEntityCmd, NeedChangedEvent,
    ReleaseReservationCmd, ReservationDeniedEvent, ReservationGrantedEvent,
    ReservationReleasedEvent, SetExpressionCmd, SetVoxelCmd, SparkEffectEvent, SpawnEntityCmd,
    TickOutput, TryReserveCmd, VoxelChangedEvent,
};
use crate::contract::{ContractCommandEnvelope, ContractEventEnvelope, ContractTopic};
use crate::fallback::{CorePrimitive, ElementRegistration, FallbackChain, FallbackEntry};
use crate::slice::Slice;
use crate::typed_key::{CodecError, RawTypedStore, StoreError};
use crate::types::{
    EntityId, ExpressionId, NeedKind, Quat, RenderMeshId, Snapshot, Transform, TypedKeyHeader,
    Vec3, VoxelMaterialId, VoxelPos,
};
use crate::world_query::WorldQuery;

/// Maximum wire frame size (16 MiB) preventing unbounded allocation on hostile frames.
pub const MAX_WIRE_FRAME_BYTES: usize = 16 * 1024 * 1024;

/// Wire protocol version checked on every handshake.
pub const WIRE_PROTOCOL_VERSION: u32 = 1;

/// Owned wire form of [`ContractTopic`] (since `ContractTopic` holds `&'static str`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OwnedContractTopic {
    pub interface_id: String,
    pub schema_hash: u64,
}

impl From<ContractTopic> for OwnedContractTopic {
    fn from(value: ContractTopic) -> Self {
        Self {
            interface_id: value.interface_id.to_string(),
            schema_hash: value.schema_hash,
        }
    }
}

/// Complete static + initial metadata returned by a WASI 0.3 slice during `Describe`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SliceWireMetadata {
    pub protocol_version: u32,
    pub id: String,
    pub subscriptions: Vec<EventTopic>,
    pub published_contracts: Vec<OwnedContractTopic>,
    pub contract_subscriptions: Vec<OwnedContractTopic>,
    pub handled_contract_commands: Vec<OwnedContractTopic>,
    pub registered_elements: Vec<ElementRegistration>,
    pub initial_snapshot: Snapshot,
}

/// Host -> Guest RPC request frame.
#[derive(Debug, Clone, PartialEq)]
pub enum HostToGuest {
    Describe,
    OnLoad {
        state_snapshot: Snapshot,
    },
    OnTick {
        state_snapshot: Snapshot,
        tick: u64,
        events: Vec<CoreEvent>,
    },
    Save {
        state_snapshot: Snapshot,
    },
    Load {
        state_snapshot: Snapshot,
        incoming: Snapshot,
    },
    OnUnload {
        state_snapshot: Snapshot,
    },
    QueryResponse(WorldQueryResponse),
    StoreResponse(StoreWireResponse),
}

/// Guest -> Host RPC response or mid-tick callback frame.
#[derive(Debug, Clone, PartialEq)]
pub enum GuestToHost {
    Metadata(SliceWireMetadata),
    OnLoadResult {
        result: Result<(), String>,
        state_snapshot: Snapshot,
    },
    OnTickResult {
        output: TickOutput,
        state_snapshot: Snapshot,
    },
    SaveResult(Result<Snapshot, String>),
    LoadResult {
        result: Result<(), String>,
        state_snapshot: Snapshot,
    },
    OnUnloadAck,
    QueryRequest(WorldQueryRequest),
    StoreRequest(StoreWireRequest),
}

/// Read-only `WorldQuery` callback sent by a guest during `on_tick`.
#[derive(Debug, Clone, PartialEq)]
pub enum WorldQueryRequest {
    GetVoxel(VoxelPos),
    ColumnTopY { x: i32, z: i32 },
    EntityTransform(EntityId),
    EntityHasTag { entity: EntityId, tag: String },
    EntitiesWithTag(String),
    EntitiesInRadius { center: Vec3, radius: f32 },
    IsReserved(EntityId),
}

/// Host response to a [`WorldQueryRequest`].
#[derive(Debug, Clone, PartialEq)]
pub enum WorldQueryResponse {
    Voxel(VoxelMaterialId),
    OptI32(Option<i32>),
    OptTransform(Option<Transform>),
    Bool(bool),
    Entities(Vec<EntityId>),
    OptEntity(Option<EntityId>),
}

/// Tier 3 `RawTypedStore` callback sent by a guest during `on_load` or `on_tick`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoreWireRequest {
    GetRaw(TypedKeyHeader),
    SetRaw { key: TypedKeyHeader, value: Vec<u8> },
    RemoveRaw(TypedKeyHeader),
    GetRawAnySchema { namespace: String, id: u64 },
    RemoveAnySchema { namespace: String, id: u64 },
}

/// Host response to a [`StoreWireRequest`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoreWireResponse {
    OptBytes(Result<Option<Vec<u8>>, StoreWireError>),
    Unit(Result<(), StoreWireError>),
    Bool(Result<bool, StoreWireError>),
    OptRawSchema(Result<Option<(u64, Vec<u8>)>, StoreWireError>),
}

/// Wire-serializable mirror of [`StoreError`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoreWireError {
    SchemaMismatch { expected: u64, found: u64 },
    PermissionDenied,
    Codec(String),
}

impl From<StoreError> for StoreWireError {
    fn from(value: StoreError) -> Self {
        match value {
            StoreError::SchemaMismatch { expected, found } => {
                Self::SchemaMismatch { expected, found }
            }
            StoreError::PermissionDenied => Self::PermissionDenied,
            StoreError::Codec(err) => Self::Codec(err.to_string()),
        }
    }
}

impl From<StoreWireError> for StoreError {
    fn from(value: StoreWireError) -> Self {
        match value {
            StoreWireError::SchemaMismatch { expected, found } => {
                Self::SchemaMismatch { expected, found }
            }
            StoreWireError::PermissionDenied => Self::PermissionDenied,
            StoreWireError::Codec(_) => Self::Codec(CodecError::InvalidValue(
                "store codec error across WASI boundary",
            )),
        }
    }
}

// ============================================================================
// Length-prefixed sync I/O helpers & WASI 0.3 guest entrypoint
// ============================================================================

/// Writes one length-prefixed binary frame to `writer` and flushes.
pub fn write_frame<W: Write>(writer: &mut W, payload: &[u8]) -> io::Result<()> {
    if payload.len() > MAX_WIRE_FRAME_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "wire frame size {} exceeds limit {}",
                payload.len(),
                MAX_WIRE_FRAME_BYTES
            ),
        ));
    }
    let len = payload.len() as u32;
    writer.write_all(&len.to_le_bytes())?;
    writer.write_all(payload)?;
    writer.flush()
}

/// Reads one length-prefixed binary frame from `reader`. Returns `Ok(None)` on clean EOF.
pub fn read_frame<R: Read>(reader: &mut R) -> io::Result<Option<Vec<u8>>> {
    let mut len_buf = [0u8; 4];
    let mut read_total = 0usize;
    while read_total < 4 {
        let n = reader.read(&mut len_buf[read_total..])?;
        if n == 0 {
            if read_total == 0 {
                return Ok(None);
            }
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "truncated wire frame length prefix",
            ));
        }
        read_total += n;
    }
    let len = u32::from_le_bytes(len_buf) as usize;
    if len > MAX_WIRE_FRAME_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("wire frame length {len} exceeds limit {MAX_WIRE_FRAME_BYTES}"),
        ));
    }
    let mut buf = vec![0u8; len];
    reader.read_exact(&mut buf)?;
    Ok(Some(buf))
}

/// Runs any [`Slice`] implementation as a WASI 0.3 (`wasm32-wasip3`) guest component
/// over standard input/output streams with full bidirectional `WorldQuery` and
/// `RawTypedStore` callback support.
pub fn run_slice_guest<S: Slice>(slice: &mut S) -> io::Result<()> {
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut reader = stdin.lock();
    let mut writer = stdout.lock();
    run_slice_guest_io(slice, &mut reader, &mut writer)
}

/// Stream-abstracted version of [`run_slice_guest`] for deterministic testing.
pub fn run_slice_guest_io<S: Slice, R: Read, W: Write>(
    slice: &mut S,
    reader: &mut R,
    writer: &mut W,
) -> io::Result<()> {
    let Some(frame) = read_frame(reader)? else {
        return Ok(());
    };
    let req = HostToGuest::decode(&frame)
        .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err.to_string()))?;

    let resp = match req {
        HostToGuest::Describe => {
            let initial_snapshot = slice.save().unwrap_or_else(|_| Snapshot::empty(1));
            GuestToHost::Metadata(SliceWireMetadata {
                protocol_version: WIRE_PROTOCOL_VERSION,
                id: slice.id().to_string(),
                subscriptions: slice.subscriptions().to_vec(),
                published_contracts: slice
                    .published_contracts()
                    .iter()
                    .copied()
                    .map(OwnedContractTopic::from)
                    .collect(),
                contract_subscriptions: slice
                    .contract_subscriptions()
                    .iter()
                    .copied()
                    .map(OwnedContractTopic::from)
                    .collect(),
                handled_contract_commands: slice
                    .handled_contract_commands()
                    .iter()
                    .copied()
                    .map(OwnedContractTopic::from)
                    .collect(),
                registered_elements: slice.registered_elements(),
                initial_snapshot,
            })
        }
        HostToGuest::OnLoad { state_snapshot } => {
            let mut result = restore_if_nonempty(slice, state_snapshot);
            if result.is_ok() {
                let mut proxy = GuestHostProxy::new(reader, writer);
                let bridge = QueryBridge::new(&mut proxy);
                let mut store = BridgeStore { bridge: &bridge };
                if let Err(err) = slice.on_load(&mut store) {
                    result = Err(err.to_string());
                }
            }
            let next_snap = slice.save().unwrap_or_else(|_| Snapshot::empty(1));
            GuestToHost::OnLoadResult {
                result,
                state_snapshot: next_snap,
            }
        }
        HostToGuest::OnTick {
            state_snapshot,
            tick,
            events,
        } => {
            let _ = restore_if_nonempty(slice, state_snapshot);
            let output = {
                let mut store_proxy = GuestHostProxy::new(reader, writer);
                // WorldQuery and RawTypedStore share the same RPC channel sequentially
                // because guest execution is single-threaded. We expose a RefCell-backed
                // bridge so `&dyn WorldQuery` and `&mut dyn RawTypedStore` coexist safely.
                let query_bridge = QueryBridge::new(&mut store_proxy);
                query_bridge.invoke_on_tick(slice, tick, &events)
            };
            let next_snap = slice.save().unwrap_or_else(|_| Snapshot::empty(1));
            GuestToHost::OnTickResult {
                output,
                state_snapshot: next_snap,
            }
        }
        HostToGuest::Save { state_snapshot } => {
            let _ = restore_if_nonempty(slice, state_snapshot);
            GuestToHost::SaveResult(slice.save().map_err(|e| e.to_string()))
        }
        HostToGuest::Load {
            state_snapshot,
            incoming,
        } => {
            let _ = restore_if_nonempty(slice, state_snapshot);
            let result = slice.load(incoming).map_err(|e| e.to_string());
            let next_snap = slice.save().unwrap_or_else(|_| Snapshot::empty(1));
            GuestToHost::LoadResult {
                result,
                state_snapshot: next_snap,
            }
        }
        HostToGuest::OnUnload { state_snapshot } => {
            let _ = restore_if_nonempty(slice, state_snapshot);
            slice.on_unload();
            GuestToHost::OnUnloadAck
        }
        HostToGuest::QueryResponse(_) | HostToGuest::StoreResponse(_) => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "unexpected response frame at top-level guest dispatch",
            ));
        }
    };

    write_frame(writer, &resp.encode())
}

fn restore_if_nonempty<S: Slice>(slice: &mut S, snapshot: Snapshot) -> Result<(), String> {
    if snapshot.payload.is_empty() && snapshot.schema_version == 0 {
        return Ok(());
    }
    slice.load(snapshot).map_err(|e| e.to_string())
}

struct GuestHostProxy<'a, R: Read, W: Write> {
    reader: &'a mut R,
    writer: &'a mut W,
}

impl<'a, R: Read, W: Write> GuestHostProxy<'a, R, W> {
    fn new(reader: &'a mut R, writer: &'a mut W) -> Self {
        Self { reader, writer }
    }

    fn call_query(&mut self, req: WorldQueryRequest) -> Option<WorldQueryResponse> {
        let payload = GuestToHost::QueryRequest(req).encode();
        write_frame(self.writer, &payload).ok()?;
        let resp_bytes = read_frame(self.reader).ok()??;
        match HostToGuest::decode(&resp_bytes).ok()? {
            HostToGuest::QueryResponse(resp) => Some(resp),
            _ => None,
        }
    }

    fn call_store(&mut self, req: StoreWireRequest) -> Option<StoreWireResponse> {
        let payload = GuestToHost::StoreRequest(req).encode();
        write_frame(self.writer, &payload).ok()?;
        let resp_bytes = read_frame(self.reader).ok()??;
        match HostToGuest::decode(&resp_bytes).ok()? {
            HostToGuest::StoreResponse(resp) => Some(resp),
            _ => None,
        }
    }
}

/// Safe `RefCell`-backed bridge sharing one sequential RPC pipe between `&dyn WorldQuery`
/// and `&mut dyn RawTypedStore` (including `&self` store reads like `get_raw`).
struct QueryBridge<'a, R: Read, W: Write> {
    cell: std::cell::RefCell<&'a mut GuestHostProxy<'a, R, W>>,
}

struct BridgeStore<'b, 'a, R: Read, W: Write> {
    bridge: &'b QueryBridge<'a, R, W>,
}

impl<'a, R: Read, W: Write> QueryBridge<'a, R, W> {
    fn new(proxy: &'a mut GuestHostProxy<'a, R, W>) -> Self {
        Self {
            cell: std::cell::RefCell::new(proxy),
        }
    }

    fn invoke_on_tick<S: Slice>(
        &self,
        slice: &mut S,
        tick: u64,
        events: &[CoreEvent],
    ) -> TickOutput {
        let mut store = BridgeStore { bridge: self };
        slice.on_tick(tick, events, self, &mut store)
    }
}

impl<R: Read, W: Write> WorldQuery for QueryBridge<'_, R, W> {
    fn get_voxel(&self, pos: VoxelPos) -> VoxelMaterialId {
        match self
            .cell
            .borrow_mut()
            .call_query(WorldQueryRequest::GetVoxel(pos))
        {
            Some(WorldQueryResponse::Voxel(mat)) => mat,
            _ => 0,
        }
    }

    fn column_top_y(&self, x: i32, z: i32) -> Option<i32> {
        match self
            .cell
            .borrow_mut()
            .call_query(WorldQueryRequest::ColumnTopY { x, z })
        {
            Some(WorldQueryResponse::OptI32(y)) => y,
            _ => None,
        }
    }

    fn entity_transform(&self, entity: EntityId) -> Option<Transform> {
        match self
            .cell
            .borrow_mut()
            .call_query(WorldQueryRequest::EntityTransform(entity))
        {
            Some(WorldQueryResponse::OptTransform(t)) => t,
            _ => None,
        }
    }

    fn entity_has_tag(&self, entity: EntityId, tag: &str) -> bool {
        match self
            .cell
            .borrow_mut()
            .call_query(WorldQueryRequest::EntityHasTag {
                entity,
                tag: tag.to_string(),
            }) {
            Some(WorldQueryResponse::Bool(v)) => v,
            _ => false,
        }
    }

    fn entities_with_tag(&self, tag: &str) -> Vec<EntityId> {
        match self
            .cell
            .borrow_mut()
            .call_query(WorldQueryRequest::EntitiesWithTag(tag.to_string()))
        {
            Some(WorldQueryResponse::Entities(list)) => list,
            _ => Vec::new(),
        }
    }

    fn entities_in_radius(&self, center: Vec3, radius: f32) -> Vec<EntityId> {
        match self
            .cell
            .borrow_mut()
            .call_query(WorldQueryRequest::EntitiesInRadius { center, radius })
        {
            Some(WorldQueryResponse::Entities(list)) => list,
            _ => Vec::new(),
        }
    }

    fn is_reserved(&self, target: EntityId) -> Option<EntityId> {
        match self
            .cell
            .borrow_mut()
            .call_query(WorldQueryRequest::IsReserved(target))
        {
            Some(WorldQueryResponse::OptEntity(e)) => e,
            _ => None,
        }
    }
}

impl<R: Read, W: Write> RawTypedStore for BridgeStore<'_, '_, R, W> {
    fn get_raw(&self, key: &TypedKeyHeader) -> Result<Option<Vec<u8>>, StoreError> {
        match self
            .bridge
            .cell
            .borrow_mut()
            .call_store(StoreWireRequest::GetRaw(key.clone()))
        {
            Some(StoreWireResponse::OptBytes(res)) => res.map_err(StoreError::from),
            _ => Err(StoreError::PermissionDenied),
        }
    }

    fn set_raw(&mut self, key: &TypedKeyHeader, value: Vec<u8>) -> Result<(), StoreError> {
        match self
            .bridge
            .cell
            .borrow_mut()
            .call_store(StoreWireRequest::SetRaw {
                key: key.clone(),
                value,
            }) {
            Some(StoreWireResponse::Unit(res)) => res.map_err(StoreError::from),
            _ => Err(StoreError::PermissionDenied),
        }
    }

    fn remove_raw(&mut self, key: &TypedKeyHeader) -> Result<bool, StoreError> {
        match self
            .bridge
            .cell
            .borrow_mut()
            .call_store(StoreWireRequest::RemoveRaw(key.clone()))
        {
            Some(StoreWireResponse::Bool(res)) => res.map_err(StoreError::from),
            _ => Err(StoreError::PermissionDenied),
        }
    }

    fn get_raw_any_schema(
        &self,
        namespace: &str,
        id: u64,
    ) -> Result<Option<(u64, Vec<u8>)>, StoreError> {
        match self
            .bridge
            .cell
            .borrow_mut()
            .call_store(StoreWireRequest::GetRawAnySchema {
                namespace: namespace.to_string(),
                id,
            }) {
            Some(StoreWireResponse::OptRawSchema(res)) => res.map_err(StoreError::from),
            _ => Err(StoreError::PermissionDenied),
        }
    }

    fn remove_any_schema(&mut self, namespace: &str, id: u64) -> Result<bool, StoreError> {
        match self
            .bridge
            .cell
            .borrow_mut()
            .call_store(StoreWireRequest::RemoveAnySchema {
                namespace: namespace.to_string(),
                id,
            }) {
            Some(StoreWireResponse::Bool(res)) => res.map_err(StoreError::from),
            _ => Err(StoreError::PermissionDenied),
        }
    }
}

// ============================================================================
// Binary encoder / decoder (100% safe, zero external dependencies)
// ============================================================================

struct Encoder {
    buf: Vec<u8>,
}

impl Encoder {
    fn new() -> Self {
        Self {
            buf: Vec::with_capacity(256),
        }
    }

    fn into_vec(self) -> Vec<u8> {
        self.buf
    }

    fn u8(&mut self, v: u8) {
        self.buf.push(v);
    }

    fn bool(&mut self, v: bool) {
        self.buf.push(u8::from(v));
    }

    fn u16(&mut self, v: u16) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }

    fn u32(&mut self, v: u32) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }

    fn i32(&mut self, v: i32) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }

    fn u64(&mut self, v: u64) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }

    fn f32(&mut self, v: f32) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }

    fn bytes(&mut self, slice: &[u8]) {
        self.u32(slice.len() as u32);
        self.buf.extend_from_slice(slice);
    }

    fn str(&mut self, s: &str) {
        self.bytes(s.as_bytes());
    }

    fn entity(&mut self, e: EntityId) {
        self.u32(e.index);
        self.u32(e.generation);
    }

    fn voxel_pos(&mut self, p: VoxelPos) {
        self.i32(p.x);
        self.i32(p.y);
        self.i32(p.z);
    }

    fn vec3(&mut self, v: Vec3) {
        self.f32(v.x);
        self.f32(v.y);
        self.f32(v.z);
    }

    fn quat(&mut self, q: Quat) {
        self.f32(q.x);
        self.f32(q.y);
        self.f32(q.z);
        self.f32(q.w);
    }

    fn transform(&mut self, t: Transform) {
        self.vec3(t.position);
        self.quat(t.rotation);
        self.vec3(t.scale);
    }

    fn snapshot(&mut self, s: &Snapshot) {
        self.u32(s.schema_version);
        self.bytes(&s.payload);
    }

    fn key_header(&mut self, k: &TypedKeyHeader) {
        self.str(&k.namespace);
        self.u64(k.id);
        self.u64(k.schema_hash);
    }

    fn event_topic(&mut self, t: EventTopic) {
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
        };
        self.u8(tag);
    }

    fn owned_contract_topic(&mut self, t: &OwnedContractTopic) {
        self.str(&t.interface_id);
        self.u64(t.schema_hash);
    }

    fn element_registration(&mut self, elem: &ElementRegistration) {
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

    fn core_event(&mut self, ev: &CoreEvent) {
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
        }
    }

    fn core_command(&mut self, cmd: &CoreCommand) {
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
        }
    }

    fn tick_output(&mut self, out: &TickOutput) {
        self.u32(out.commands.len() as u32);
        for cmd in &out.commands {
            self.core_command(cmd);
        }
        self.u32(out.events.len() as u32);
        for ev in &out.events {
            self.core_event(ev);
        }
    }

    fn store_wire_error(&mut self, err: &StoreWireError) {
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

struct Decoder<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl<'a> Decoder<'a> {
    fn new(buf: &'a [u8]) -> Self {
        Self { buf, pos: 0 }
    }

    fn finish(self) -> Result<(), CodecError> {
        if self.pos == self.buf.len() {
            Ok(())
        } else {
            Err(CodecError::TrailingBytes)
        }
    }

    fn take(&mut self, n: usize) -> Result<&'a [u8], CodecError> {
        let end = self.pos.checked_add(n).ok_or(CodecError::UnexpectedEof)?;
        if end > self.buf.len() {
            return Err(CodecError::UnexpectedEof);
        }
        let slice = &self.buf[self.pos..end];
        self.pos = end;
        Ok(slice)
    }

    fn u8(&mut self) -> Result<u8, CodecError> {
        Ok(self.take(1)?[0])
    }

    fn bool(&mut self) -> Result<bool, CodecError> {
        match self.u8()? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(CodecError::InvalidValue("bool must be 0 or 1")),
        }
    }

    fn u16(&mut self) -> Result<u16, CodecError> {
        let b: [u8; 2] = self.take(2)?.try_into().expect("2 bytes");
        Ok(u16::from_le_bytes(b))
    }

    fn u32(&mut self) -> Result<u32, CodecError> {
        let b: [u8; 4] = self.take(4)?.try_into().expect("4 bytes");
        Ok(u32::from_le_bytes(b))
    }

    fn i32(&mut self) -> Result<i32, CodecError> {
        let b: [u8; 4] = self.take(4)?.try_into().expect("4 bytes");
        Ok(i32::from_le_bytes(b))
    }

    fn u64(&mut self) -> Result<u64, CodecError> {
        let b: [u8; 8] = self.take(8)?.try_into().expect("8 bytes");
        Ok(u64::from_le_bytes(b))
    }

    fn f32(&mut self) -> Result<f32, CodecError> {
        let b: [u8; 4] = self.take(4)?.try_into().expect("4 bytes");
        Ok(f32::from_le_bytes(b))
    }

    fn bytes(&mut self) -> Result<Vec<u8>, CodecError> {
        let len = self.u32()? as usize;
        if len > MAX_WIRE_FRAME_BYTES {
            return Err(CodecError::InvalidValue("byte slice exceeds wire limit"));
        }
        Ok(self.take(len)?.to_vec())
    }

    fn string(&mut self) -> Result<String, CodecError> {
        let raw = self.bytes()?;
        String::from_utf8(raw).map_err(|_| CodecError::InvalidUtf8)
    }

    fn entity(&mut self) -> Result<EntityId, CodecError> {
        let index = self.u32()?;
        let generation = self.u32()?;
        Ok(EntityId::new(index, generation))
    }

    fn voxel_pos(&mut self) -> Result<VoxelPos, CodecError> {
        Ok(VoxelPos::new(self.i32()?, self.i32()?, self.i32()?))
    }

    fn vec3(&mut self) -> Result<Vec3, CodecError> {
        Ok(Vec3::new(self.f32()?, self.f32()?, self.f32()?))
    }

    fn quat(&mut self) -> Result<Quat, CodecError> {
        Ok(Quat {
            x: self.f32()?,
            y: self.f32()?,
            z: self.f32()?,
            w: self.f32()?,
        })
    }

    fn transform(&mut self) -> Result<Transform, CodecError> {
        Ok(Transform {
            position: self.vec3()?,
            rotation: self.quat()?,
            scale: self.vec3()?,
        })
    }

    fn snapshot(&mut self) -> Result<Snapshot, CodecError> {
        let schema_version = self.u32()?;
        let payload = self.bytes()?;
        Ok(Snapshot::new(schema_version, payload))
    }

    fn key_header(&mut self) -> Result<TypedKeyHeader, CodecError> {
        let namespace = self.string()?;
        let id = self.u64()?;
        let schema_hash = self.u64()?;
        Ok(TypedKeyHeader::new(namespace, id, schema_hash))
    }

    fn event_topic(&mut self) -> Result<EventTopic, CodecError> {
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
            _ => Err(CodecError::InvalidValue("invalid EventTopic tag")),
        }
    }

    fn owned_contract_topic(&mut self) -> Result<OwnedContractTopic, CodecError> {
        Ok(OwnedContractTopic {
            interface_id: self.string()?,
            schema_hash: self.u64()?,
        })
    }

    fn element_registration(&mut self) -> Result<ElementRegistration, CodecError> {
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

    fn core_event(&mut self) -> Result<CoreEvent, CodecError> {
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
            _ => Err(CodecError::InvalidValue("invalid CoreEvent tag")),
        }
    }

    fn core_command(&mut self) -> Result<CoreCommand, CodecError> {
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
            _ => Err(CodecError::InvalidValue("invalid CoreCommand tag")),
        }
    }

    fn tick_output(&mut self) -> Result<TickOutput, CodecError> {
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

    fn store_wire_error(&mut self) -> Result<StoreWireError, CodecError> {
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

impl HostToGuest {
    pub fn encode(&self) -> Vec<u8> {
        let mut enc = Encoder::new();
        match self {
            Self::Describe => enc.u8(0),
            Self::OnLoad { state_snapshot } => {
                enc.u8(1);
                enc.snapshot(state_snapshot);
            }
            Self::OnTick {
                state_snapshot,
                tick,
                events,
            } => {
                enc.u8(2);
                enc.snapshot(state_snapshot);
                enc.u64(*tick);
                enc.u32(events.len() as u32);
                for ev in events {
                    enc.core_event(ev);
                }
            }
            Self::Save { state_snapshot } => {
                enc.u8(3);
                enc.snapshot(state_snapshot);
            }
            Self::Load {
                state_snapshot,
                incoming,
            } => {
                enc.u8(4);
                enc.snapshot(state_snapshot);
                enc.snapshot(incoming);
            }
            Self::OnUnload { state_snapshot } => {
                enc.u8(5);
                enc.snapshot(state_snapshot);
            }
            Self::QueryResponse(resp) => {
                enc.u8(6);
                match resp {
                    WorldQueryResponse::Voxel(m) => {
                        enc.u8(0);
                        enc.u16(*m);
                    }
                    WorldQueryResponse::OptI32(opt) => {
                        enc.u8(1);
                        match opt {
                            Some(v) => {
                                enc.bool(true);
                                enc.i32(*v);
                            }
                            None => enc.bool(false),
                        }
                    }
                    WorldQueryResponse::OptTransform(opt) => {
                        enc.u8(2);
                        match opt {
                            Some(t) => {
                                enc.bool(true);
                                enc.transform(*t);
                            }
                            None => enc.bool(false),
                        }
                    }
                    WorldQueryResponse::Bool(v) => {
                        enc.u8(3);
                        enc.bool(*v);
                    }
                    WorldQueryResponse::Entities(list) => {
                        enc.u8(4);
                        enc.u32(list.len() as u32);
                        for e in list {
                            enc.entity(*e);
                        }
                    }
                    WorldQueryResponse::OptEntity(opt) => {
                        enc.u8(5);
                        match opt {
                            Some(e) => {
                                enc.bool(true);
                                enc.entity(*e);
                            }
                            None => enc.bool(false),
                        }
                    }
                }
            }
            Self::StoreResponse(resp) => {
                enc.u8(7);
                match resp {
                    StoreWireResponse::OptBytes(res) => {
                        enc.u8(0);
                        match res {
                            Ok(opt) => {
                                enc.bool(true);
                                match opt {
                                    Some(b) => {
                                        enc.bool(true);
                                        enc.bytes(b);
                                    }
                                    None => enc.bool(false),
                                }
                            }
                            Err(e) => {
                                enc.bool(false);
                                enc.store_wire_error(e);
                            }
                        }
                    }
                    StoreWireResponse::Unit(res) => {
                        enc.u8(1);
                        match res {
                            Ok(()) => enc.bool(true),
                            Err(e) => {
                                enc.bool(false);
                                enc.store_wire_error(e);
                            }
                        }
                    }
                    StoreWireResponse::Bool(res) => {
                        enc.u8(2);
                        match res {
                            Ok(b) => {
                                enc.bool(true);
                                enc.bool(*b);
                            }
                            Err(e) => {
                                enc.bool(false);
                                enc.store_wire_error(e);
                            }
                        }
                    }
                    StoreWireResponse::OptRawSchema(res) => {
                        enc.u8(3);
                        match res {
                            Ok(opt) => {
                                enc.bool(true);
                                match opt {
                                    Some((hash, bytes)) => {
                                        enc.bool(true);
                                        enc.u64(*hash);
                                        enc.bytes(bytes);
                                    }
                                    None => enc.bool(false),
                                }
                            }
                            Err(e) => {
                                enc.bool(false);
                                enc.store_wire_error(e);
                            }
                        }
                    }
                }
            }
        }
        enc.into_vec()
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut dec = Decoder::new(bytes);
        let msg = match dec.u8()? {
            0 => Self::Describe,
            1 => Self::OnLoad {
                state_snapshot: dec.snapshot()?,
            },
            2 => {
                let state_snapshot = dec.snapshot()?;
                let tick = dec.u64()?;
                let count = dec.u32()? as usize;
                let mut events = Vec::with_capacity(count.min(4096));
                for _ in 0..count {
                    events.push(dec.core_event()?);
                }
                Self::OnTick {
                    state_snapshot,
                    tick,
                    events,
                }
            }
            3 => Self::Save {
                state_snapshot: dec.snapshot()?,
            },
            4 => Self::Load {
                state_snapshot: dec.snapshot()?,
                incoming: dec.snapshot()?,
            },
            5 => Self::OnUnload {
                state_snapshot: dec.snapshot()?,
            },
            6 => {
                let resp = match dec.u8()? {
                    0 => WorldQueryResponse::Voxel(dec.u16()?),
                    1 => WorldQueryResponse::OptI32(if dec.bool()? {
                        Some(dec.i32()?)
                    } else {
                        None
                    }),
                    2 => WorldQueryResponse::OptTransform(if dec.bool()? {
                        Some(dec.transform()?)
                    } else {
                        None
                    }),
                    3 => WorldQueryResponse::Bool(dec.bool()?),
                    4 => {
                        let count = dec.u32()? as usize;
                        let mut list = Vec::with_capacity(count.min(4096));
                        for _ in 0..count {
                            list.push(dec.entity()?);
                        }
                        WorldQueryResponse::Entities(list)
                    }
                    5 => WorldQueryResponse::OptEntity(if dec.bool()? {
                        Some(dec.entity()?)
                    } else {
                        None
                    }),
                    _ => return Err(CodecError::InvalidValue("invalid WorldQueryResponse tag")),
                };
                Self::QueryResponse(resp)
            }
            7 => {
                let resp = match dec.u8()? {
                    0 => {
                        if dec.bool()? {
                            let opt = if dec.bool()? {
                                Some(dec.bytes()?)
                            } else {
                                None
                            };
                            StoreWireResponse::OptBytes(Ok(opt))
                        } else {
                            StoreWireResponse::OptBytes(Err(dec.store_wire_error()?))
                        }
                    }
                    1 => {
                        if dec.bool()? {
                            StoreWireResponse::Unit(Ok(()))
                        } else {
                            StoreWireResponse::Unit(Err(dec.store_wire_error()?))
                        }
                    }
                    2 => {
                        if dec.bool()? {
                            StoreWireResponse::Bool(Ok(dec.bool()?))
                        } else {
                            StoreWireResponse::Bool(Err(dec.store_wire_error()?))
                        }
                    }
                    3 => {
                        if dec.bool()? {
                            let opt = if dec.bool()? {
                                Some((dec.u64()?, dec.bytes()?))
                            } else {
                                None
                            };
                            StoreWireResponse::OptRawSchema(Ok(opt))
                        } else {
                            StoreWireResponse::OptRawSchema(Err(dec.store_wire_error()?))
                        }
                    }
                    _ => return Err(CodecError::InvalidValue("invalid StoreWireResponse tag")),
                };
                Self::StoreResponse(resp)
            }
            _ => return Err(CodecError::InvalidValue("invalid HostToGuest tag")),
        };
        dec.finish()?;
        Ok(msg)
    }
}

impl GuestToHost {
    pub fn encode(&self) -> Vec<u8> {
        let mut enc = Encoder::new();
        match self {
            Self::Metadata(meta) => {
                enc.u8(0);
                enc.u32(meta.protocol_version);
                enc.str(&meta.id);
                enc.u32(meta.subscriptions.len() as u32);
                for &t in &meta.subscriptions {
                    enc.event_topic(t);
                }
                enc.u32(meta.published_contracts.len() as u32);
                for c in &meta.published_contracts {
                    enc.owned_contract_topic(c);
                }
                enc.u32(meta.contract_subscriptions.len() as u32);
                for c in &meta.contract_subscriptions {
                    enc.owned_contract_topic(c);
                }
                enc.u32(meta.handled_contract_commands.len() as u32);
                for c in &meta.handled_contract_commands {
                    enc.owned_contract_topic(c);
                }
                enc.u32(meta.registered_elements.len() as u32);
                for e in &meta.registered_elements {
                    enc.element_registration(e);
                }
                enc.snapshot(&meta.initial_snapshot);
            }
            Self::OnLoadResult {
                result,
                state_snapshot,
            } => {
                enc.u8(1);
                match result {
                    Ok(()) => enc.bool(true),
                    Err(msg) => {
                        enc.bool(false);
                        enc.str(msg);
                    }
                }
                enc.snapshot(state_snapshot);
            }
            Self::OnTickResult {
                output,
                state_snapshot,
            } => {
                enc.u8(2);
                enc.tick_output(output);
                enc.snapshot(state_snapshot);
            }
            Self::SaveResult(res) => {
                enc.u8(3);
                match res {
                    Ok(snap) => {
                        enc.bool(true);
                        enc.snapshot(snap);
                    }
                    Err(msg) => {
                        enc.bool(false);
                        enc.str(msg);
                    }
                }
            }
            Self::LoadResult {
                result,
                state_snapshot,
            } => {
                enc.u8(4);
                match result {
                    Ok(()) => enc.bool(true),
                    Err(msg) => {
                        enc.bool(false);
                        enc.str(msg);
                    }
                }
                enc.snapshot(state_snapshot);
            }
            Self::OnUnloadAck => enc.u8(5),
            Self::QueryRequest(req) => {
                enc.u8(6);
                match req {
                    WorldQueryRequest::GetVoxel(p) => {
                        enc.u8(0);
                        enc.voxel_pos(*p);
                    }
                    WorldQueryRequest::ColumnTopY { x, z } => {
                        enc.u8(1);
                        enc.i32(*x);
                        enc.i32(*z);
                    }
                    WorldQueryRequest::EntityTransform(e) => {
                        enc.u8(2);
                        enc.entity(*e);
                    }
                    WorldQueryRequest::EntityHasTag { entity, tag } => {
                        enc.u8(3);
                        enc.entity(*entity);
                        enc.str(tag);
                    }
                    WorldQueryRequest::EntitiesWithTag(tag) => {
                        enc.u8(4);
                        enc.str(tag);
                    }
                    WorldQueryRequest::EntitiesInRadius { center, radius } => {
                        enc.u8(5);
                        enc.vec3(*center);
                        enc.f32(*radius);
                    }
                    WorldQueryRequest::IsReserved(target) => {
                        enc.u8(6);
                        enc.entity(*target);
                    }
                }
            }
            Self::StoreRequest(req) => {
                enc.u8(7);
                match req {
                    StoreWireRequest::GetRaw(k) => {
                        enc.u8(0);
                        enc.key_header(k);
                    }
                    StoreWireRequest::SetRaw { key, value } => {
                        enc.u8(1);
                        enc.key_header(key);
                        enc.bytes(value);
                    }
                    StoreWireRequest::RemoveRaw(k) => {
                        enc.u8(2);
                        enc.key_header(k);
                    }
                    StoreWireRequest::GetRawAnySchema { namespace, id } => {
                        enc.u8(3);
                        enc.str(namespace);
                        enc.u64(*id);
                    }
                    StoreWireRequest::RemoveAnySchema { namespace, id } => {
                        enc.u8(4);
                        enc.str(namespace);
                        enc.u64(*id);
                    }
                }
            }
        }
        enc.into_vec()
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut dec = Decoder::new(bytes);
        let msg = match dec.u8()? {
            0 => {
                let protocol_version = dec.u32()?;
                let id = dec.string()?;
                let sub_count = dec.u32()? as usize;
                let mut subscriptions = Vec::with_capacity(sub_count.min(64));
                for _ in 0..sub_count {
                    subscriptions.push(dec.event_topic()?);
                }
                let pub_count = dec.u32()? as usize;
                let mut published_contracts = Vec::with_capacity(pub_count.min(256));
                for _ in 0..pub_count {
                    published_contracts.push(dec.owned_contract_topic()?);
                }
                let csub_count = dec.u32()? as usize;
                let mut contract_subscriptions = Vec::with_capacity(csub_count.min(256));
                for _ in 0..csub_count {
                    contract_subscriptions.push(dec.owned_contract_topic()?);
                }
                let cmd_count = dec.u32()? as usize;
                let mut handled_contract_commands = Vec::with_capacity(cmd_count.min(256));
                for _ in 0..cmd_count {
                    handled_contract_commands.push(dec.owned_contract_topic()?);
                }
                let elem_count = dec.u32()? as usize;
                let mut registered_elements = Vec::with_capacity(elem_count.min(1024));
                for _ in 0..elem_count {
                    registered_elements.push(dec.element_registration()?);
                }
                let initial_snapshot = dec.snapshot()?;
                Self::Metadata(SliceWireMetadata {
                    protocol_version,
                    id,
                    subscriptions,
                    published_contracts,
                    contract_subscriptions,
                    handled_contract_commands,
                    registered_elements,
                    initial_snapshot,
                })
            }
            1 => {
                let result = if dec.bool()? {
                    Ok(())
                } else {
                    Err(dec.string()?)
                };
                let state_snapshot = dec.snapshot()?;
                Self::OnLoadResult {
                    result,
                    state_snapshot,
                }
            }
            2 => {
                let output = dec.tick_output()?;
                let state_snapshot = dec.snapshot()?;
                Self::OnTickResult {
                    output,
                    state_snapshot,
                }
            }
            3 => {
                let res = if dec.bool()? {
                    Ok(dec.snapshot()?)
                } else {
                    Err(dec.string()?)
                };
                Self::SaveResult(res)
            }
            4 => {
                let result = if dec.bool()? {
                    Ok(())
                } else {
                    Err(dec.string()?)
                };
                let state_snapshot = dec.snapshot()?;
                Self::LoadResult {
                    result,
                    state_snapshot,
                }
            }
            5 => Self::OnUnloadAck,
            6 => {
                let req = match dec.u8()? {
                    0 => WorldQueryRequest::GetVoxel(dec.voxel_pos()?),
                    1 => WorldQueryRequest::ColumnTopY {
                        x: dec.i32()?,
                        z: dec.i32()?,
                    },
                    2 => WorldQueryRequest::EntityTransform(dec.entity()?),
                    3 => WorldQueryRequest::EntityHasTag {
                        entity: dec.entity()?,
                        tag: dec.string()?,
                    },
                    4 => WorldQueryRequest::EntitiesWithTag(dec.string()?),
                    5 => WorldQueryRequest::EntitiesInRadius {
                        center: dec.vec3()?,
                        radius: dec.f32()?,
                    },
                    6 => WorldQueryRequest::IsReserved(dec.entity()?),
                    _ => return Err(CodecError::InvalidValue("invalid WorldQueryRequest tag")),
                };
                Self::QueryRequest(req)
            }
            7 => {
                let req = match dec.u8()? {
                    0 => StoreWireRequest::GetRaw(dec.key_header()?),
                    1 => StoreWireRequest::SetRaw {
                        key: dec.key_header()?,
                        value: dec.bytes()?,
                    },
                    2 => StoreWireRequest::RemoveRaw(dec.key_header()?),
                    3 => StoreWireRequest::GetRawAnySchema {
                        namespace: dec.string()?,
                        id: dec.u64()?,
                    },
                    4 => StoreWireRequest::RemoveAnySchema {
                        namespace: dec.string()?,
                        id: dec.u64()?,
                    },
                    _ => return Err(CodecError::InvalidValue("invalid StoreWireRequest tag")),
                };
                Self::StoreRequest(req)
            }
            _ => return Err(CodecError::InvalidValue("invalid GuestToHost tag")),
        };
        dec.finish()?;
        Ok(msg)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bus::ModifyNeedCmd;

    #[test]
    fn host_and_guest_wire_messages_roundtrip_losslessly() {
        let on_tick = HostToGuest::OnTick {
            state_snapshot: Snapshot::new(2, vec![1, 2, 3, 4]),
            tick: 42,
            events: vec![
                CoreEvent::TickStarted(42),
                CoreEvent::ItemDispensed(ItemDispensedEvent {
                    dispenser: EntityId::new(1, 2),
                    recipient: EntityId::new(3, 4),
                    item_element_id: "slice_faulty_vending:synth_noodles".into(),
                    position: Vec3::new(1.5, 2.0, -3.25),
                }),
                CoreEvent::contract_command(&ModifyNeedCmd {
                    entity: EntityId::new(3, 4),
                    need: NeedKind::Mood,
                    delta: -20.0,
                }),
            ],
        };
        assert_eq!(HostToGuest::decode(&on_tick.encode()).unwrap(), on_tick);

        let mut output = TickOutput::new();
        output.push_command(CoreCommand::SetVoxel(SetVoxelCmd {
            pos: VoxelPos::new(4, 5, 6),
            material: 3,
        }));
        output.push_command(CoreCommand::SetExpression(SetExpressionCmd::new(
            EntityId::new(3, 4),
            ExpressionId::Annoyed,
            80,
            4,
            "slice-faulty-vending",
        )));
        output.push_event(CoreEvent::SparkEffect(SparkEffectEvent {
            position: Vec3::new(1.0, 2.0, 3.0),
            intensity: 0.9,
        }));
        let guest_resp = GuestToHost::OnTickResult {
            output,
            state_snapshot: Snapshot::new(2, vec![9, 8, 7]),
        };
        assert_eq!(
            GuestToHost::decode(&guest_resp.encode()).unwrap(),
            guest_resp
        );
    }
}
