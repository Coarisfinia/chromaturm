//! Ergonomic SDK shared by all Chromaturm vertical slices and the Thin Core.
//!
//! All types in this crate mirror `wit/core-protocol.wit` 1:1 so slices remain
//! 100% strongly typed both when tested in-process and when compiled to
//! `wasm32-wasip3` WASI 0.3 components.

pub mod bus;
pub mod contract;
pub mod fallback;
pub mod slice;
pub mod typed_key;
pub mod types;

pub use bus::{
    CoreCommand, CoreEvent, DispenseItemCmd, EntityMovedEvent, EntitySpawnedEvent, EventTopic,
    ExpressionChangedEvent, ItemDispensedEvent, ModifyNeedCmd, MoveEntityCmd, NeedChangedEvent,
    SetVoxelCmd, SparkEffectEvent, SpawnEntityCmd, TickOutput, VoxelChangedEvent,
};
pub use contract::{
    ContractError, ContractEventEnvelope, ContractTopic, SliceContractEvent,
    decode_contract_events,
};
pub use fallback::{
    CorePrimitive, ElementRegistration, FallbackChain, FallbackChainBuilder, FallbackEntry,
};
pub use slice::{Slice, SliceError};
pub use typed_key::{
    CodecError, RawTypedStore, SchemaTyped, StoreError, TypedKey, TypedStore, fnv1a_64,
    fnv1a_64_pair, fnv1a_64_str,
};
pub use types::{
    ChunkCoord, EntityId, ExpressionId, NeedKind, Quat, RenderMeshId, Snapshot, Transform,
    TypedKeyHeader, Vec3, VoxelMaterialId, VoxelPos,
};
