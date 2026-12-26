//! Tick-batched Central Event Bus types mirroring `interface bus` in `wit/core-protocol.wit`.

use crate::contract::{ContractError, ContractEventEnvelope, SliceContractEvent};
use crate::types::{
    EntityId, ExpressionId, NeedKind, RenderMeshId, Transform, Vec3, VoxelMaterialId, VoxelPos,
};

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
    SliceLifecycle,
    /// Tier 4 slice-to-slice typed contract event (routed exclusively via [`crate::ContractTopic`]).
    Contract,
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

/// Strictly typed Core events delivered in a single contiguous batch per tick.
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
    SliceMounted(String),
    SliceUnmounted(String),
    /// Tier 4 strongly typed cross-slice contract event envelope.
    Contract(ContractEventEnvelope),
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
            Self::SliceMounted(_) | Self::SliceUnmounted(_) => EventTopic::SliceLifecycle,
            Self::Contract(_) => EventTopic::Contract,
        }
    }

    /// Wraps a strongly typed Tier 4 [`SliceContractEvent`] into a [`CoreEvent::Contract`].
    pub fn contract<E: SliceContractEvent>(event: &E) -> Self {
        Self::Contract(event.to_envelope())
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

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ModifyNeedCmd {
    pub entity: EntityId,
    pub need: NeedKind,
    pub delta: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DispenseItemCmd {
    pub dispenser: EntityId,
    pub recipient: EntityId,
    pub item_element_id: String,
}

/// Strictly typed Core commands applied deterministically in slice load order.
#[derive(Debug, Clone, PartialEq)]
pub enum CoreCommand {
    SpawnEntity(SpawnEntityCmd),
    DespawnEntity(EntityId),
    SetVoxel(SetVoxelCmd),
    MoveEntity(MoveEntityCmd),
    ModifyNeed(ModifyNeedCmd),
    DispenseItem(DispenseItemCmd),
    EmitSpark(SparkEffectEvent),
    SetExpression(ExpressionChangedEvent),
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

    pub fn push_event(&mut self, event: CoreEvent) {
        self.events.push(event);
    }

    /// Enqueues a strongly typed Tier 4 slice-to-slice contract event for Tick `N + 1`.
    pub fn push_contract_event<E: SliceContractEvent>(&mut self, event: &E) {
        self.events.push(CoreEvent::contract(event));
    }

    pub fn is_empty(&self) -> bool {
        self.commands.is_empty() && self.events.is_empty()
    }
}
