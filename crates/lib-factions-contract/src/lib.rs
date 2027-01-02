//! Pure shared Tier 3 / Tier 4 contract library for the Public Bounty Network,
//! Two-Path Megacorp Basement Breaches, Megaguards, 4+ Open Boss Archetypes,
//! Breakout Starter, Persistent Async Faction Bases, and Bidirectional NPC Boundary Crossing
//! (`slice-factions`, GitHub Issues #57 & #72).
//!
//! Strictly `lib-*` only: zero `core-*`, `slice-*`, or `app-*` dependencies.

pub mod async_pool;
mod bounty;
mod bounty_commands;
mod bounty_events;
pub mod codec;
mod commands;
mod events;
mod megacorp;
mod megacorp_commands;
mod summary;
mod types;

pub use bounty::{
    BountyCondition, BountyId, BountyKioskSnapshot, BountyRecord, BountyStatus,
    BountyTurnInRejectReason, CAMERA_ID_TICKS_CLEAN_FACEPLATE,
    CAMERA_ID_TICKS_REGISTERED_FACEPLATE, DEFAULT_STARTER_CALLIN_BOUNTY_CREDITS,
    DEFAULT_VAULT_PULSE_BOUNTY_CREDITS, HoldingCellSnapshot, MAX_BOUNTIES_IN_SNAPSHOT,
    MAX_HOLDING_CELLS_IN_SNAPSHOT, MAX_KIOSKS_IN_SNAPSHOT, MAX_RESCUE_QUESTS_IN_SNAPSHOT,
    RescueQuestId, RescueQuestSnapshot, RescueQuestStatus, camera_identification_ticks,
};
pub use bounty_commands::{
    AmbushRescueInTransitCmd, CancelBountyCmd, CaptureBountyTargetCmd, CompleteRescueQuestCmd,
    EvaluateCameraIdCmd, PostBountyCmd, RegisterBountyKioskCmd, ReportStarterThugCallInCmd,
    SubmitBountyAtKioskCmd,
};
pub use bounty_events::{
    BountyPostedEvent, BountyTargetCapturedEvent, BountyTransitAmbushRescuedEvent,
    BountyTurnInRejectedEvent, BountyTurnedInEvent, CameraIdEvaluatedEvent,
    FactionBountyPulseEvent, KeystickAcquiredEvent, RescueQuestCompletedEvent,
    RescueQuestGeneratedEvent, VaultUnsealedEvent,
};
pub use commands::{
    BreakoutCutFreeCmd, DemoteNpcToAbstractSimCmd, PromoteNpcToFullSimCmd, RegisterFactionBaseCmd,
    RegisterFactionCmd, RequestBaseHydrationCmd, TriggerRaidCheckCmd,
};
pub use events::{
    BaseHydratedEvent, BreakoutCompletedEvent, NpcBoundaryCrossedEvent, RaidDispatchedEvent,
};
pub use megacorp::{
    BossArchetypeDef, MAX_BOSS_ARCHETYPES_IN_SNAPSHOT, MAX_MEGAGUARDS_PER_TOWER,
    MAX_VAULTS_IN_SNAPSHOT, MegacorpRing, MegacorpVaultSnapshot, OUTER_RING_MIN_DISTANCE,
    STARTER_RING_MAX_DISTANCE, STARTER_RING_MEGACORP_COUNT, STARTER_RING_MIN_DISTANCE,
    VaultBreachMethod,
};
pub use megacorp_commands::{
    AttemptVaultBruteHackCmd, GenerateMegacorpWorldCmd, LootBossKeystickCmd,
    RegisterBossArchetypeCmd, UnlockVaultWithKeystickCmd,
};
pub use summary::{FactionBaseSnapshot, FactionRecordSnapshot, FactionsSummarySnapshot};
pub use types::{
    BaseHydrationState, BasePerimeterBounds, BoundaryDirection, BreakoutState,
    DEFAULT_ELBOW_BLADE_MAX_DURABILITY, FACTIONS_NAMESPACE, FACTIONS_SUMMARY_KEY, FactionBaseId,
    FactionId, FactionKind, MAX_BASES_IN_SNAPSHOT, MAX_FACTIONS_IN_SNAPSHOT, MAX_GARRISON_IDS,
    NpcSimTier, RaidDoctrine,
};

#[cfg(test)]
mod tests;
