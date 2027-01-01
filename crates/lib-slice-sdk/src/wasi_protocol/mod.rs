//! Strictly typed binary wire protocol and WASI 0.3 (`wasm32-wasip3`) guest runner
//! bridging `core-sim`'s Wasmtime host and uniform vertical slices without any `unsafe` code.
//!
//! Every message mirrors `wit/core-protocol.wit` 1:1 (Tier 1 Core types, Tier 2 `Snapshot`,
//! Tier 3 `RawTypedStore`, Tier 4 `ContractTopic` / envelopes, and read-only `WorldQuery`).
//! Length-prefixed frames (`u32` LE length + payload) travel over WASI 0.3 stdin/stdout
//! streams so slices compile cleanly to `wasm32-wasip3` under `#![forbid(unsafe_code)]`.

use std::io::{self, Read, Write};

use crate::bus::{CoreEvent, EventTopic, TickOutput};
use crate::contract::ContractTopic;
use crate::fallback::ElementRegistration;
use crate::typed_key::{CodecError, StoreError};
use crate::types::{
    EntityId, Snapshot, Transform, TypedKeyHeader, Vec3, VoxelMaterialId, VoxelPos,
};

/// Maximum wire frame size (16 MiB) preventing unbounded allocation on hostile frames.
pub const MAX_WIRE_FRAME_BYTES: usize = 16 * 1024 * 1024;

/// Wire protocol version checked on every handshake.
pub const WIRE_PROTOCOL_VERSION: u32 = 3;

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
    pub visuals: Vec<u8>,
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
    CheckpointFailed(String),
    QueryRequest(WorldQueryRequest),
    StoreRequest(StoreWireRequest),
}

/// Read-only `WorldQuery` callback sent by a guest during `on_tick`.
#[derive(Debug, Clone, PartialEq)]
pub enum WorldQueryRequest {
    EntityMetadata(EntityId),
    ElementMetadata(String),
    NamingPool(String),
    GetVoxel(VoxelPos),
    ColumnTopY { x: i32, z: i32 },
    EntityTransform(EntityId),
    EntityHasTag { entity: EntityId, tag: String },
    EntitiesWithTag(String),
    EntitiesInRadius { center: Vec3, radius: f32 },
    IsReserved(EntityId),
    Positions(Vec<EntityId>, bool),
    Chunks(Vec<crate::ChunkCoord>),
    Tagged(Vec3, f32, String),
    Version(crate::ChunkCoord),
    Los(Vec3, Vec3),
    Fov(Vec3, Vec3, f32, f32),
}

/// Host response to a [`WorldQueryRequest`].
#[derive(Debug, Clone, PartialEq)]
pub enum WorldQueryResponse {
    ElementMetadata(crate::ElementMetadata),
    NamingPool(Option<crate::NamingPool>),
    Voxel(VoxelMaterialId),
    OptI32(Option<i32>),
    OptTransform(Option<Transform>),
    Bool(bool),
    Entities(Vec<EntityId>),
    OptEntity(Option<EntityId>),
    Positions(Vec<(EntityId, Vec3)>),
    Version(u64),
}

/// Tier 3 `RawTypedStore` callback sent by a guest during `on_load` or `on_tick`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoreWireRequest {
    Publish(Vec<(TypedKeyHeader, Vec<u8>)>),
    Projections(Vec<TypedKeyHeader>),
    GetRaw(TypedKeyHeader),
    SetRaw { key: TypedKeyHeader, value: Vec<u8> },
    RemoveRaw(TypedKeyHeader),
    GetRawAnySchema { namespace: String, id: u64 },
    RemoveAnySchema { namespace: String, id: u64 },
}

/// Host response to a [`StoreWireRequest`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoreWireResponse {
    Projections(Vec<Option<Vec<u8>>>),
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

mod codec_guest;
mod codec_host;
mod decoder;
mod encoder;
mod guest;

pub use guest::{run_slice_guest, run_slice_guest_io};

#[cfg(test)]
mod tests;

/// Public UTF-8 assets ordered by (mount ID, relative asset path). Only available
/// during display projection, via the same typed store bridge on both hosts.
#[derive(Clone, Debug, Default)]
pub struct MountedAssets(pub std::collections::BTreeMap<(String, String), String>);
pub const MOUNTED_ASSETS: crate::TypedKey<MountedAssets> = crate::TypedKey::new("core", 1);

impl crate::SchemaTyped for MountedAssets {
    const SCHEMA_NAME: &'static str = "chromaturm:mounted-assets/v1";
    fn encode(&self) -> Vec<u8> {
        let mut enc = encoder::Encoder::new();
        enc.u32(self.0.len() as u32);
        for ((owner, path), text) in &self.0 {
            enc.str(owner);
            enc.str(path);
            enc.str(text);
        }
        enc.into_vec()
    }
    fn decode(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut dec = decoder::Decoder::new(bytes);
        let mut assets = Self::default();
        for _ in 0..dec.u32()? {
            assets
                .0
                .insert((dec.string()?, dec.string()?), dec.string()?);
        }
        dec.finish()?;
        Ok(assets)
    }
}
