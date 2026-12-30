//! Tick-batched Central Event Bus types mirroring `interface bus` in `wit/core-protocol.wit`.

use crate::contract::{
    ContractCommandEnvelope, ContractError, ContractEventEnvelope, SliceContractCommand,
    SliceContractEvent,
};
use crate::typed_key::{CodecError, fnv1a_64_str};
use crate::types::{
    EntityId, ExpressionId, NeedKind, RenderMeshId, Transform, Vec3, VoxelMaterialId, VoxelPos,
};

/// Default low priority for persistent baseline mood/fatigue expressions (`slice-needs`).
pub const EXPRESSION_PRIORITY_BASELINE: u8 = 10;
/// Medium-high priority for ongoing environmental discomfort (e.g., `slice-acid-rain`).
pub const EXPRESSION_PRIORITY_WEATHER: u8 = 60;
/// High priority for acute burst reactions (e.g., `slice-faulty-vending` sparks).
pub const EXPRESSION_PRIORITY_ACUTE: u8 = 80;

/// Typed subscription topics used by the Core to filter event batches per slice.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum EventTopic {
    TickStarted,
    EntityLifecycle,
    VoxelChanged,
    EntityMoved,
    NeedChanged,
    ItemDispensed,
    SparkEffect,
    ExpressionChanged,
    Reservation,
    SliceLifecycle,
    /// Async multi-core COW batch pathfinding results resolved at the tick barrier.
    AsyncPath,
    /// Tier 4 slice-to-slice typed contract event (routed exclusively via [`crate::ContractTopic`]).
    Contract,
    /// Tier 4 typed slice command envelope (routed exclusively via [`crate::Slice::handled_contract_commands`]).
    ContractCommand,
}

#[derive(Debug, Clone, PartialEq)]
pub struct EntitySpawnedEvent {
    pub entity: EntityId,
    pub element_id: String,
    pub transform: Transform,
    pub mesh: Option<RenderMeshId>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VoxelChangedEvent {
    pub pos: VoxelPos,
    pub old_material: VoxelMaterialId,
    pub new_material: VoxelMaterialId,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EntityMovedEvent {
    pub entity: EntityId,
    pub from: Transform,
    pub to: Transform,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NeedChangedEvent {
    pub entity: EntityId,
    pub need: NeedKind,
    pub delta: f32,
    pub new_value: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ItemDispensedEvent {
    pub dispenser: EntityId,
    pub recipient: EntityId,
    pub item_element_id: String,
    pub position: Vec3,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SparkEffectEvent {
    pub position: Vec3,
    pub intensity: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExpressionChangedEvent {
    pub entity: EntityId,
    pub expression: ExpressionId,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReservationGrantedEvent {
    pub target: EntityId,
    pub claimant: EntityId,
    pub expires_at_tick: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReservationDeniedEvent {
    pub target: EntityId,
    pub claimant: EntityId,
    pub current_holder: EntityId,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReservationReleasedEvent {
    pub target: EntityId,
    pub claimant: EntityId,
}

/// Pure domain-agnostic vertical shaft column hint supplied inside [`PathCostProfile`].
///
/// Costs are expressed in fixed-point milli-units (`1000` = 1.0 base step cost) so A*
/// pathfinding uses 100% deterministic integer arithmetic across all platforms.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PathShaftHint {
    pub x: i32,
    pub z: i32,
    pub min_y: i32,
    pub max_y: i32,
    pub vertical_cost_milli: u32,
    pub allow_up: bool,
    pub allow_down: bool,
}

/// Pure domain-agnostic pathfinding cost profile passed to `core-sim`'s async COW pathfinder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PathCostProfile {
    /// Horizontal step cost in fixed-point milli-units (default `1000`).
    pub horizontal_cost_milli: u32,
    /// Optional free vertical climb step cost in milli-units (`None` = cannot climb without a shaft).
    pub climb_cost_milli: Option<u32>,
    /// Maximum A* node expansions before aborting cleanly (default `4096`).
    pub max_expansions: u32,
    /// Optional vertical shaft column hints (e.g. background `-Z` transport shafts).
    pub shaft_hints: Vec<PathShaftHint>,
}

impl Default for PathCostProfile {
    fn default() -> Self {
        Self {
            horizontal_cost_milli: 1000,
            climb_cost_milli: Some(2850),
            max_expansions: 4096,
            shaft_hints: Vec::new(),
        }
    }
}

/// Domain-agnostic async pathfinding request submitted at Tick `N` and resolved off-thread
/// against a zero-copy `Arc<VoxelChunk>` COW snapshot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RequestAsyncPathCmd {
    pub request_id: u64,
    pub requester_entity: EntityId,
    pub start: VoxelPos,
    pub goal: VoxelPos,
    pub cost_profile: PathCostProfile,
}

/// Deterministic async pathfinding result emitted at the tick barrier sorted by
/// `(origin_tick, request_id)`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AsyncPathResolvedEvent {
    pub request_id: u64,
    pub requester_entity: EntityId,
    pub origin_tick: u64,
    pub path: Option<Vec<VoxelPos>>,
}

/// Strictly typed Core events delivered in a single contiguous batch per tick (or reactive sub-pass).
#[derive(Debug, Clone, PartialEq)]
pub enum CoreEvent {
    TickStarted(u64),
    EntitySpawned(EntitySpawnedEvent),
    EntityDespawned(EntityId),
    VoxelChanged(VoxelChangedEvent),
    EntityMoved(EntityMovedEvent),
    NeedChanged(NeedChangedEvent),
    ItemDispensed(ItemDispensedEvent),
    SparkEffect(SparkEffectEvent),
    ExpressionChanged(ExpressionChangedEvent),
    ReservationGranted(ReservationGrantedEvent),
    ReservationDenied(ReservationDeniedEvent),
    ReservationReleased(ReservationReleasedEvent),
    SliceMounted(String),
    SliceUnmounted(String),
    /// Resolved async multi-core COW batch pathfinding result.
    AsyncPathResolved(AsyncPathResolvedEvent),
    /// Tier 4 strongly typed cross-slice contract event envelope.
    Contract(ContractEventEnvelope),
    /// Tier 4 strongly typed slice command envelope routed via [`CoreCommand::DispatchContract`].
    ContractCommand(ContractCommandEnvelope),
}

impl CoreEvent {
    /// Returns the typed subscription topic for this event.
    pub const fn topic(&self) -> EventTopic {
        match self {
            Self::TickStarted(_) => EventTopic::TickStarted,
            Self::EntitySpawned(_) | Self::EntityDespawned(_) => EventTopic::EntityLifecycle,
            Self::VoxelChanged(_) => EventTopic::VoxelChanged,
            Self::EntityMoved(_) => EventTopic::EntityMoved,
            Self::NeedChanged(_) => EventTopic::NeedChanged,
            Self::ItemDispensed(_) => EventTopic::ItemDispensed,
            Self::SparkEffect(_) => EventTopic::SparkEffect,
            Self::ExpressionChanged(_) => EventTopic::ExpressionChanged,
            Self::ReservationGranted(_)
            | Self::ReservationDenied(_)
            | Self::ReservationReleased(_) => EventTopic::Reservation,
            Self::SliceMounted(_) | Self::SliceUnmounted(_) => EventTopic::SliceLifecycle,
            Self::AsyncPathResolved(_) => EventTopic::AsyncPath,
            Self::Contract(_) => EventTopic::Contract,
            Self::ContractCommand(_) => EventTopic::ContractCommand,
        }
    }

    /// Wraps a strongly typed Tier 4 [`SliceContractEvent`] into a [`CoreEvent::Contract`].
    pub fn contract<E: SliceContractEvent>(event: &E) -> Self {
        Self::Contract(event.to_envelope())
    }

    /// Wraps a strongly typed Tier 4 [`SliceContractCommand`] into a [`CoreEvent::ContractCommand`].
    pub fn contract_command<C: SliceContractCommand>(command: &C) -> Self {
        Self::ContractCommand(command.to_envelope())
    }

    /// Attempts to decode this event as Tier 4 contract event `E` if its interface ID matches.
    pub fn as_contract<E: SliceContractEvent>(&self) -> Option<Result<E, ContractError>> {
        match self {
            Self::Contract(envelope) if envelope.interface_id == E::INTERFACE_ID => {
                Some(E::from_envelope(envelope))
            }
            _ => None,
        }
    }

    /// Attempts to decode this event as Tier 4 contract command `C` if its interface ID matches.
    pub fn as_contract_command<C: SliceContractCommand>(&self) -> Option<Result<C, ContractError>> {
        match self {
            Self::ContractCommand(envelope) if envelope.interface_id == C::INTERFACE_ID => {
                Some(C::from_envelope(envelope))
            }
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct SpawnEntityCmd {
    pub element_id: String,
    pub transform: Transform,
    pub mesh: Option<RenderMeshId>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SetVoxelCmd {
    pub pos: VoxelPos,
    pub material: VoxelMaterialId,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MoveEntityCmd {
    pub entity: EntityId,
    pub transform: Transform,
}

/// Tier 4 typed command contract requesting a colonist need adjustment from `slice-needs`.
///
/// Dispatched through [`CoreCommand::DispatchContract`] so `core-sim` remains domain-agnostic
/// and `slice-needs` is the single authoritative owner of colonist needs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ModifyNeedCmd {
    pub entity: EntityId,
    pub need: NeedKind,
    pub delta: f32,
}

impl SliceContractCommand for ModifyNeedCmd {
    const INTERFACE_ID: &'static str = "chromaturm:needs/modify@0.1.0";
    const SCHEMA_HASH: u64 =
        fnv1a_64_str("chromaturm:needs/modify@0.1.0|ModifyNeedCmd(entity:u64,need:u8,delta:f32)");

    fn encode_contract(&self) -> Vec<u8> {
        let mut buf = Vec::with_capacity(13);
        buf.extend_from_slice(&self.entity.to_u64().to_le_bytes());
        buf.push(self.need as u8);
        buf.extend_from_slice(&self.delta.to_le_bytes());
        buf
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        if bytes.len() < 13 {
            return Err(CodecError::UnexpectedEof);
        }
        if bytes.len() > 13 {
            return Err(CodecError::TrailingBytes);
        }
        let entity = EntityId::from_u64(u64::from_le_bytes(bytes[0..8].try_into().expect("8")));
        let need = NeedKind::from_u8(bytes[8])?;
        let delta = f32::from_le_bytes(bytes[9..13].try_into().expect("4"));
        if !delta.is_finite() {
            return Err(CodecError::InvalidValue(
                "ModifyNeedCmd delta must be finite",
            ));
        }
        Ok(Self {
            entity,
            need,
            delta,
        })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct DispenseItemCmd {
    pub dispenser: EntityId,
    pub recipient: EntityId,
    pub item_element_id: String,
}

/// Prioritized, TTL-scoped expression request applied to Core's per-entity expression stack.
///
/// - Higher `priority` overrides lower priority (preventing mount-order thrashing).
/// - `ttl_ticks == 0` means persistent until replaced by the same `source_slice`.
/// - `ttl_ticks > 0` automatically expires after `ttl_ticks` ticks, falling back cleanly
///   to the next highest-priority slot on the stack.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetExpressionCmd {
    pub entity: EntityId,
    pub expression: ExpressionId,
    pub priority: u8,
    pub ttl_ticks: u32,
    pub source_slice: String,
}

impl SetExpressionCmd {
    pub fn new(
        entity: EntityId,
        expression: ExpressionId,
        priority: u8,
        ttl_ticks: u32,
        source_slice: impl Into<String>,
    ) -> Self {
        Self {
            entity,
            expression,
            priority,
            ttl_ticks,
            source_slice: source_slice.into(),
        }
    }
}

/// Atomic exclusive resource lease request applied in deterministic order by `core-sim`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TryReserveCmd {
    pub target: EntityId,
    pub claimant: EntityId,
    pub ttl_ticks: u32,
}

/// Releases an active resource lease if currently held by `claimant`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReleaseReservationCmd {
    pub target: EntityId,
    pub claimant: EntityId,
}

/// Strictly typed Core commands applied deterministically in slice load order.
#[derive(Debug, Clone, PartialEq)]
pub enum CoreCommand {
    SpawnEntity(SpawnEntityCmd),
    DespawnEntity(EntityId),
    SetVoxel(SetVoxelCmd),
    MoveEntity(MoveEntityCmd),
    DispenseItem(DispenseItemCmd),
    EmitSpark(SparkEffectEvent),
    SetExpression(SetExpressionCmd),
    TryReserve(TryReserveCmd),
    ReleaseReservation(ReleaseReservationCmd),
    /// Tier 4 typed slice command routed through the Central Event Bus.
    DispatchContract(ContractCommandEnvelope),
    /// Explicitly strips dormant tombstones for a missing slice (or all missing slices if `None`).
    PurgeDormantTombstones {
        slice_id: Option<String>,
    },
    /// Submits a domain-agnostic async pathfinding request to `core-sim`'s COW worker pool.
    RequestAsyncPath(RequestAsyncPathCmd),
}

impl CoreCommand {
    /// Wraps a strongly typed Tier 4 [`SliceContractCommand`] into [`CoreCommand::DispatchContract`].
    pub fn dispatch_contract<C: SliceContractCommand>(command: &C) -> Self {
        Self::DispatchContract(command.to_envelope())
    }
}

/// Return payload from a single slice's `on_tick` boundary crossing.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TickOutput {
    pub commands: Vec<CoreCommand>,
    pub events: Vec<CoreEvent>,
}

impl TickOutput {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push_command(&mut self, command: CoreCommand) {
        self.commands.push(command);
    }

    /// Dispatches a strongly typed Tier 4 [`SliceContractCommand`] via [`CoreCommand::DispatchContract`].
    pub fn push_contract_command<C: SliceContractCommand>(&mut self, command: &C) {
        self.commands.push(CoreCommand::dispatch_contract(command));
    }

    pub fn push_event(&mut self, event: CoreEvent) {
        self.events.push(event);
    }

    /// Enqueues a strongly typed Tier 4 slice-to-slice contract event.
    pub fn push_contract_event<E: SliceContractEvent>(&mut self, event: &E) {
        self.events.push(CoreEvent::contract(event));
    }

    pub fn is_empty(&self) -> bool {
        self.commands.is_empty() && self.events.is_empty()
    }
}
