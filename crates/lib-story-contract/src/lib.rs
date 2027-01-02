//! Pure shared Tier 3 / Tier 4 contract library for Chromaturm's Overarching Story & City
//! Ecology (`slice-story`, GitHub Issue #67):
//! - Secret Megacorp Basement Pawn Fabrication Vats (~1/3 desertion rate)
//! - Self-balancing city population & soft-cap excess-burning proxy wars
//! - Three-act story spine (*"The Batch & The Basement"*: Blank Serial, Basement Revelation,
//!   Zero-Day Firmware Recall Protocol respecting open backdoor-free `#68` faceplates)
//! - Three systemic resolutions (Liberation -> Usurpation, Scorched Earth, Ascension / Exodus
//!   with lossless cross-world Shuttle Manifest serialization)
//!
//! Strictly `lib-*` only: zero `core-*`, `slice-*`, or `app-*` dependencies.

pub mod codec;
mod commands;
mod events;
mod shuttle;
mod summary;
mod types;

#[cfg(test)]
mod tests;

use chromaturm_slice_sdk::TypedKey;

pub use commands::{
    ArmRecallProtocolCmd, BoardSkyLinerCmd, CaptureOrRebuildVatCmd, ConstructBroadcastSpireCmd,
    DestroyFabricationVatCmd, DiscoverBasementVatCmd, ExtractRootSigningKeyCmd, HijackSkyLinerCmd,
    LaunchExodusCmd, RegisterFabricationVatCmd, RegisterFactionEcologyCmd, RegisterSkyLinerCmd,
    RegisterStarterOriginCmd, SetVatBlueprintCmd, TransmitRootFirmwarePatchCmd,
};
pub use events::{
    BasementVatDiscoveredEvent, ExodusLaunchedEvent, FabricationVatDestroyedEvent,
    PawnFabricatedEvent, RecallProtocolArmedEvent, RootFirmwarePatchTransmittedEvent,
    SoftCapProxyWarEvent, StoryResolvedEvent, ZeroDayRecallFiredEvent,
};
pub use shuttle::{
    MAX_SHUTTLE_ANATOMY_PARTS, MAX_SHUTTLE_CARGO_PER_PAWN, MAX_SHUTTLE_PAWNS,
    MAX_SHUTTLE_PROVENANCE_LINES, ShuttleAnatomyPartState, ShuttleCargoEntry,
    ShuttleManifestSnapshot, ShuttlePawnManifest, ShuttleRecordSnapshot,
};
pub use summary::StorySummarySnapshot;
pub use types::{
    DEFAULT_CITY_TRANSFER_DISTANCE_KM, DEFAULT_RECALL_COUNTDOWN_TICKS, DEFAULT_SOFT_POP_CAP,
    DEFAULT_VAT_PRODUCTION_INTERVAL_TICKS, DESERTION_DENOMINATOR, DESERTION_NUMERATOR,
    ExodusDestination, FACEPLATE_BACKDOOR_FREE_TAG, FabricationVatSnapshot, FactionEcologySnapshot,
    MAX_ECOLOGY_RECORDS_IN_SNAPSHOT, MAX_SHUTTLES_IN_SNAPSHOT, MAX_VATS_IN_SNAPSHOT,
    OBEDIENCE_FIRMWARE_STUB_TAG, OPEN_FACEPLATE_TAG, PawnBlueprintSpec, REDACTED_ORIGIN_BATCH_TAG,
    RecallProtocolSnapshot, STORY_NAMESPACE, ShuttleId, StoryAct, StoryResolution,
    VAT_YIELD_TELEMETRY, VatId, VatOwnerKind,
};

/// Global Tier 3 summary snapshot key published by `slice-story`.
pub const STORY_SUMMARY_KEY: TypedKey<StorySummarySnapshot> = TypedKey::new(STORY_NAMESPACE, 1);

/// Lossless cross-world Shuttle Manifest key published by `slice-story` upon Exodus launch.
pub const SHUTTLE_MANIFEST_KEY: TypedKey<ShuttleManifestSnapshot> =
    TypedKey::new(STORY_NAMESPACE, 2);
