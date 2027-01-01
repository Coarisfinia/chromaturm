//! Pure shared Tier 3 / Tier 4 contract library for Breakout Starter, Emergent
//! Faction Reputation, Tiered Raid Doctrine, Persistent Async Faction Bases, and
//! Bidirectional NPC Boundary Crossing (`slice-factions`, GitHub Issue #57).
//!
//! Strictly `lib-*` only: zero `core-*`, `slice-*`, or `app-*` dependencies.

pub mod async_pool;
pub mod codec;
mod commands;
mod events;
mod summary;
mod types;

pub use commands::{
    AdjustFactionOpinionCmd, BreakoutCutFreeCmd, DemoteNpcToAbstractSimCmd, PromoteNpcToFullSimCmd,
    RegisterFactionBaseCmd, RegisterFactionCmd, RequestBaseHydrationCmd, TriggerRaidCheckCmd,
};
pub use events::{
    BaseHydratedEvent, BreakoutCompletedEvent, FactionOpinionChangedEvent, NpcBoundaryCrossedEvent,
    RaidDispatchedEvent,
};
pub use summary::{FactionBaseSnapshot, FactionRecordSnapshot, FactionsSummarySnapshot};
pub use types::{
    BaseHydrationState, BasePerimeterBounds, BoundaryDirection, BreakoutState,
    DEFAULT_ELBOW_BLADE_MAX_DURABILITY, FACTIONS_NAMESPACE, FACTIONS_SUMMARY_KEY, FactionBaseId,
    FactionId, FactionKind, MAX_BASES_IN_SNAPSHOT, MAX_FACTIONS_IN_SNAPSHOT, MAX_GARRISON_IDS,
    NpcSimTier, RaidDoctrine, SEVERE_HOSTILE_OPINION_THRESHOLD,
};

#[cfg(test)]
mod tests;
