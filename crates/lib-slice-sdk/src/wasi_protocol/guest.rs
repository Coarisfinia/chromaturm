use std::io::{self, Read, Write};

use crate::bus::{CoreEvent, TickOutput};
use crate::slice::Slice;
use crate::typed_key::{RawTypedStore, StoreError};
use crate::types::{
    EntityId, Snapshot, Transform, TypedKeyHeader, Vec3, VoxelMaterialId, VoxelPos,
};
use crate::world_query::WorldQuery;

use super::{
    GuestToHost, HostToGuest, OwnedContractTopic, SliceWireMetadata, StoreWireRequest,
    StoreWireResponse, WIRE_PROTOCOL_VERSION, WorldQueryRequest, WorldQueryResponse, read_frame,
    write_frame,
};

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
    // Keep the guest alive across reactive subpasses. Save-game snapshots omit
    // transient path requests, UI hashes and per-tick budgets by design.
    while let Some(frame) = read_frame(reader)? {
        respond(slice, reader, writer, frame)?;
    }
    Ok(())
}

fn respond<S: Slice, R: Read, W: Write>(
    slice: &mut S,
    reader: &mut R,
    writer: &mut W,
    frame: Vec<u8>,
) -> io::Result<()> {
    let req = HostToGuest::decode(&frame)
        .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err.to_string()))?;

    macro_rules! checkpoint {
        () => {
            match slice.save() {
                Ok(snapshot) => snapshot,
                Err(err) => {
                    return write_frame(
                        writer,
                        &GuestToHost::CheckpointFailed(err.to_string()).encode(),
                    )
                }
            }
        };
    }
    let resp = match req {
        HostToGuest::Describe => {
            let initial_snapshot = checkpoint!();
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
                visuals: slice.visuals().encode().map_err(io::Error::other)?,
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
            let next_snap = checkpoint!();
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
            let next_snap = checkpoint!();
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
            let next_snap = checkpoint!();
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

    fn positions(&self, ids: &[EntityId], sky: bool) -> Vec<(EntityId, Vec3)> {
        let mut result = Vec::new();
        for batch in ids.chunks(65536) {
            if let Some(WorldQueryResponse::Positions(values)) = self
                .cell
                .borrow_mut()
                .call_query(WorldQueryRequest::Positions(batch.to_vec(), sky))
            {
                result.extend(values);
            }
        }
        result
    }
    fn entities_in_chunks(&self, c: &[crate::ChunkCoord]) -> Vec<EntityId> {
        match self
            .cell
            .borrow_mut()
            .call_query(WorldQueryRequest::Chunks(c.to_vec()))
        {
            Some(WorldQueryResponse::Entities(v)) => v,
            _ => Default::default(),
        }
    }
    fn entities_in_radius_with_tag(&self, p: Vec3, r: f32, t: &str) -> Vec<EntityId> {
        match self
            .cell
            .borrow_mut()
            .call_query(WorldQueryRequest::Tagged(p, r, t.to_owned()))
        {
            Some(WorldQueryResponse::Entities(v)) => v,
            _ => Default::default(),
        }
    }
    fn chunk_version(&self, c: crate::ChunkCoord) -> u64 {
        match self
            .cell
            .borrow_mut()
            .call_query(WorldQueryRequest::Version(c))
        {
            Some(WorldQueryResponse::Version(v)) => v,
            _ => Default::default(),
        }
    }
    fn has_line_of_sight(&self, a: Vec3, b: Vec3) -> bool {
        match self
            .cell
            .borrow_mut()
            .call_query(WorldQueryRequest::Los(a, b))
        {
            Some(WorldQueryResponse::Bool(v)) => v,
            _ => Default::default(),
        }
    }
    fn entities_in_fov(&self, a: Vec3, b: Vec3, r: f32, m: f32) -> Vec<EntityId> {
        match self
            .cell
            .borrow_mut()
            .call_query(WorldQueryRequest::Fov(a, b, r, m))
        {
            Some(WorldQueryResponse::Entities(v)) => v,
            _ => Default::default(),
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
    fn publish_raw(&mut self, entries: Vec<(TypedKeyHeader, Vec<u8>)>) {
        let mut pending = Vec::new();
        let mut bytes = 6;
        for (k, v) in entries {
            let size = 24 + k.namespace.len() + v.len();
            if !pending.is_empty() && bytes + size > 128 * 1024 {
                self.bridge
                    .cell
                    .borrow_mut()
                    .call_store(StoreWireRequest::Publish(std::mem::take(&mut pending)));
                bytes = 6;
            }
            bytes += size;
            pending.push((k, v));
        }
        if !pending.is_empty() {
            self.bridge
                .cell
                .borrow_mut()
                .call_store(StoreWireRequest::Publish(pending));
        }
    }
    fn projections(&self, keys: &[TypedKeyHeader]) -> Vec<Option<Vec<u8>>> {
        let mut result = Vec::with_capacity(keys.len());
        for batch in keys.chunks(128) {
            let response = self
                .bridge
                .cell
                .borrow_mut()
                .call_store(StoreWireRequest::Projections(batch.to_vec()));
            if let Some(StoreWireResponse::Projections(values)) = response
                && values.len() == batch.len()
            {
                result.extend(values);
            } else {
                result.extend(batch.iter().map(|k| self.get_raw(k).ok().flatten()));
            }
        }
        result
    }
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
