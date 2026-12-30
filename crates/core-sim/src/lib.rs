//! Chromaturm Thin Core — headless, deterministic simulation kernel.
//!
//! Zero GPU or OS windowing dependencies by design. Runs identically in
//! headless CI tests, benchmarks, dedicated servers, or inside `chromaturm-shell`.

pub mod bus;
pub mod entity;
pub mod fallback;
pub mod hot_reload;
pub mod pathfinding;
pub mod perf;
pub mod permissions;
pub mod render_delta;
pub mod save;
pub mod simulation;
pub mod slice_loader;
pub mod typed_store;
pub mod voxel;
pub mod wasm_host;

pub use chromaturm_slice_sdk as sdk;
pub use chromaturm_slice_sdk::{
    AsyncPathResolvedEvent, ChunkCoord, CodecError, ContractCommandEnvelope, ContractError,
    ContractEventEnvelope, ContractTopic, CoreCommand, CoreEvent, CorePrimitive, DispenseItemCmd,
    EXPRESSION_PRIORITY_ACUTE, EXPRESSION_PRIORITY_BASELINE, EXPRESSION_PRIORITY_WEATHER,
    ElementRegistration, EmptyWorldQuery, EntityId, EntityMovedEvent, EntitySpawnedEvent,
    EventTopic, ExpressionChangedEvent, ExpressionId, FallbackChain, FallbackChainBuilder,
    FallbackEntry, ItemDispensedEvent, ModifyNeedCmd, MoveEntityCmd, NeedChangedEvent, NeedKind,
    PathCostProfile, PathShaftHint, Quat, RawTypedStore, ReleaseReservationCmd, RenderMeshId,
    RequestAsyncPathCmd, ReservationDeniedEvent, ReservationGrantedEvent, ReservationReleasedEvent,
    SchemaTyped, SetExpressionCmd, SetVoxelCmd, Slice, SliceContractCommand, SliceContractEvent,
    SliceError, Snapshot, SparkEffectEvent, SpawnEntityCmd, StoreError, TAG_ACTOR_PAWN,
    TAG_POWERED_ELECTRONIC, TickOutput, Transform, TryReserveCmd, TypedKey, TypedKeyHeader,
    TypedStore, Vec3, VoxelChangedEvent, VoxelMaterialId, VoxelPos, WorldQuery,
    canonical_slice_namespace, decode_contract_commands, decode_contract_events,
    entity_pawn_rig_key,
};

pub use bus::{CommandBatch, EventBus};
pub use entity::{EntityRecord, EntityRegistry, ExpressionSlot};
pub use fallback::{EntityTombstone, FallbackRegistry, RemovalWarning, ResolvedElement};
pub use hot_reload::{
    AppliedSwapReport, HotReloadError, SliceStageQueue, StagedSliceOp, StagedSliceSwap,
    prepare_discovered_slice_op, validate_slice_for_staging,
};
pub use pathfinding::{AsyncPathPool, CowChunkMap, default_worker_count};
pub use perf::{
    DEFAULT_MAX_P95_TICK_US, DEFAULT_MAX_SINGLE_TICK_US, DEFAULT_PERF_WINDOW_TICKS,
    DeterministicWorkBudget, DeterministicWorkBudgetViolation, PerfBudget, PerfBudgetViolation,
    PerfSnapshot, PerfTracker, RenderDeltaMetrics, RollingWorkCounters, SLICE_SOFT_WARN_US,
    SlicePerfMetrics, TickWorkCounters, WorkBudgetBreach, WorkCounterStats,
};
pub use permissions::{
    Capability, LockedSliceEntry, ManifestElement, PermissionDiff, RiskAssessment, SliceChangeKind,
    SliceManifest, SlicesLock, ToggleDefault, assess_removed_slice, assess_slice_change,
    is_valid_slice_id,
};
pub use render_delta::{
    DirtyChunkSnapshot, ExpressionDelta, LightDelta, PawnRigDelta, RenderDelta, RenderableSpawn,
    TransformDelta,
};
pub use save::{
    AsyncAutosaveWorker, AutosaveError, AutosaveOutcome, AutosaveReceipt, DormantTombstone,
    EntityRegistrySnapshot, SAVE_FORMAT_VERSION, SAVE_HEADER_BYTES, SAVE_MAGIC, SaveError,
    SaveGameSnapshot, TypedStoreEntry, decode_save_bytes, encode_save_bytes, save_sha256_bytes,
    save_sha256_hex,
};
pub use simulation::{MAX_REACTIVE_SUBPASS_DEPTH, ReservationLease, Simulation, SimulationConfig};
pub use slice_loader::{
    DiscoveredSlice, Sha256, SliceChangeAssessment, SliceKind, SliceLoadError, SliceScanDiff,
    diff_slices_against_lock, discover_slices, load_slices_lock, save_slices_lock,
    scan_and_diff_slices, sha256_bytes, sha256_file, sha256_hex,
};
pub use typed_store::{InMemoryTypedStore, KvCommitStats, ScopedTypedStore};
pub use voxel::{CHUNK_SIZE, CHUNK_VOLUME, VoxelChunk, VoxelGrid, world_to_chunk_and_local};
pub use wasm_host::{
    CapabilityDeniedError, CompiledSliceArtifact, DEFAULT_EPOCH_TIMEOUT_MS, DEFAULT_FUEL_PER_TICK,
    DEFAULT_MAX_INSTANCES, DEFAULT_MAX_MEMORY_BYTES, DEFAULT_MAX_MEMORY_OPT_IN_BYTES,
    DEFAULT_MAX_TABLE_ELEMENTS, DEFAULT_SOFT_TICK_WARNING_US, HostError, InProcessSliceHost,
    SliceResourceLimiter, SliceResourceLimits, SliceRuntimeHost, WASM_MAGIC, WasiCapabilityScope,
    WasmHostError, WasmHostPlaceholder, WasmtimeHostScaffold, WasmtimeSlice, WasmtimeSliceHost,
    validate_wasm_header,
};
