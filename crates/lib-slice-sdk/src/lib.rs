//! Ergonomic SDK shared by all Chromaturm vertical slices and the Thin Core.
//!
//! All types in this crate mirror `wit/core-protocol.wit` 1:1 so slices remain
//! 100% strongly typed both when tested in-process and when compiled to
//! `wasm32-wasip3` WASI 0.3 components.

pub mod bus;
pub mod content;
pub mod contract;
pub mod fallback;
pub mod slice;
pub mod typed_key;
pub mod types;
pub mod wasi_protocol;
pub mod world_query;

pub use bus::{
    AsyncPathResolvedEvent, CoreCommand, CoreEvent, DispenseItemCmd, EXPRESSION_PRIORITY_ACUTE,
    EXPRESSION_PRIORITY_BASELINE, EXPRESSION_PRIORITY_WEATHER, EntityMovedEvent,
    EntitySpawnedEvent, EventTopic, ExpressionChangedEvent, ItemDispensedEvent, ModifyNeedCmd,
    MoveEntityCmd, NeedChangedEvent, PathCostProfile, PathShaftHint, ReleaseReservationCmd,
    RequestAsyncPathCmd, ReservationDeniedEvent, ReservationGrantedEvent, ReservationReleasedEvent,
    SetExpressionCmd, SetVoxelCmd, SparkEffectEvent, SpawnEntityCmd, TickOutput, TryReserveCmd,
    VoxelChangedEvent,
};
pub use content::{BuiltSlice, ContentEntry, EntrySpec, SliceBuilder};
pub use contract::{
    ContractCommandEnvelope, ContractError, ContractEventEnvelope, ContractTopic,
    SliceContractCommand, SliceContractEvent, decode_contract_commands, decode_contract_events,
};
pub use fallback::{
    CorePrimitive, ElementRegistration, FallbackChain, FallbackChainBuilder, FallbackEntry,
    TAG_ACTOR_PAWN, TAG_POWERED_ELECTRONIC,
};
pub use slice::{Slice, SliceError};
pub use typed_key::{
    CodecError, RawTypedStore, SchemaTyped, StoreError, TypedKey, TypedStore,
    canonical_slice_namespace, entity_pawn_rig_key, fnv1a_64, fnv1a_64_pair, fnv1a_64_str,
};
pub use types::{
    ChunkCoord, EntityId, ExpressionId, NeedKind, Quat, RenderMeshId, Snapshot, Transform,
    TypedKeyHeader, Vec3, VoxelMaterialId, VoxelPos,
};
pub use world_query::{ElementMetadata, EmptyWorldQuery, NamingCatalog, NamingPool, WorldQuery};

pub mod build;
pub mod weather;
