//! Pure shared Tier 3 / Tier 4 contract library for Chromaturm's abstract pawn stats ledger.
//!
//! Completely domain-agnostic and category-free by design:
//! - Uses compile-time strictly typed [`StatId(u64)`] + open [`StatTag`] + zero-sized [`StatKey<S>`]
//!   + [`define_stat_tag!`] macro (zero arbitrary string lookups at call sites!).
//! - [`StatDefinition`] still carries `canonical_name: String` for HUD/debug labels and
//!   hash-collision rejection in `slice-pawn-stats`.
//! - Supports arbitrary numeric stats with optional free-form grouping `tags`, base values,
//!   optional threshold crossings, and named/TTL modifiers.

/// Canonical Tier 3 `TypedStore` namespace owned by `slice-pawn-stats`.
pub const PAWN_STATS_NAMESPACE: &str = "slice_pawn_stats";

/// Maximum UTF-8 byte length permitted for canonical names, labels, modifier IDs, slice IDs, and tags.
pub const MAX_IDENTIFIER_LEN: usize = 1024;

/// Maximum UTF-8 byte length permitted for player-facing stat descriptions and influence lines.
pub const MAX_DOC_TEXT_LEN: usize = 2048;

/// Maximum number of free-form tags permitted on a single [`StatDefinition`].
pub const MAX_STAT_TAGS: usize = 64;

/// Maximum number of cross-stat influence notes permitted on a single [`StatDefinition`].
pub const MAX_STAT_INFLUENCES: usize = 32;

/// Maximum number of stat entries permitted in a single [`StatTableSnapshot`].
pub const MAX_SNAPSHOT_ENTRIES: usize = 4096;

pub mod anatomy;
mod codec;
mod commands;
mod definition;
mod events;
pub mod rig;
pub mod tags;

pub use anatomy::{BodyPartId, BodyPartKind};
pub use rig::{RemoveRigAttachmentCmd, SetRigAttachmentCmd, body_part_to_socket};

pub use codec::ByteReader;
pub use commands::{
    ApplyStatModifierCmd, ModifyStatCmd, RegisterStatCmd, RemoveStatModifierCmd, SetStatCmd,
    UnregisterStatCmd,
};
pub use definition::{
    StatDefinition, StatId, StatKey, StatTag, StatThresholdKind, entity_stat_snapshot_key,
};
pub use events::{
    StatChangedEvent, StatEntrySnapshot, StatTableSnapshot, StatThresholdCrossedEvent,
};

#[cfg(test)]
mod tests;

pub mod augment;
