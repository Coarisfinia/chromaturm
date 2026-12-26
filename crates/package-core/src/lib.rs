//! Chromaturm Thin Core — headless, deterministic simulation kernel.
//!
//! Zero GPU or OS windowing dependencies by design. Runs identically in
//! headless CI tests, benchmarks, dedicated servers, or inside `chromaturm-shell`.

pub mod bus;
pub mod entity;
pub mod fallback;
pub mod permissions;
pub mod render_delta;
pub mod simulation;
pub mod typed_store;
pub mod voxel;
pub mod wasm_host;

pub use chromaturm_slice_sdk as sdk;
pub use chromaturm_slice_sdk::{
    ChunkCoord, CodecError, CoreCommand, CoreEvent, CorePrimitive, DispenseItemCmd,
    ElementRegistration, EntityId, EntityMovedEvent, EntitySpawnedEvent, EventTopic,
    ExpressionChangedEvent, ExpressionId, FallbackChain, FallbackChainBuilder, FallbackEntry,
    ItemDispensedEvent, ModifyNeedCmd, MoveEntityCmd, NeedChangedEvent, NeedKind, Quat,
    RawTypedStore, RenderMeshId, SchemaTyped, SetVoxelCmd, Slice, SliceError, Snapshot,
    SparkEffectEvent, SpawnEntityCmd, StoreError, TickOutput, Transform, TypedKey, TypedKeyHeader,
    TypedStore, Vec3, VoxelChangedEvent, VoxelMaterialId, VoxelPos,
};

pub use bus::{CommandBatch, EventBus};
pub use entity::{EntityRecord, EntityRegistry};
pub use fallback::{EntityTombstone, FallbackRegistry, RemovalWarning, ResolvedElement};
pub use permissions::{
    Capability, LockedSliceEntry, PermissionDiff, RiskAssessment, SliceChangeKind, SliceManifest,
    SlicesLock, ToggleDefault, assess_slice_change,
};
pub use render_delta::{ExpressionDelta, LightDelta, RenderDelta, RenderableSpawn, TransformDelta};
pub use simulation::{Simulation, SimulationConfig};
pub use typed_store::InMemoryTypedStore;
pub use voxel::{CHUNK_SIZE, CHUNK_VOLUME, VoxelChunk, VoxelGrid};
pub use wasm_host::{WasiCapabilityScope, WasmHostPlaceholder};
