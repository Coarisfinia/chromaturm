//! Pure shared Tier 3 / Tier 4 contract library for Chromaturm's abstract pawn stats ledger.
//!
//! Completely domain-agnostic and category-free by design:
//! - Uses compile-time strictly typed [`StatId(u64)`] + open [`StatTag`] + zero-sized [`StatKey<S>`]
//!   + [`define_stat_tag!`] macro (zero arbitrary string lookups at call sites!).
//! - [`StatDefinition`] still carries `canonical_name: String` for HUD/debug labels and
//!   hash-collision rejection in `slice-pawn-stats`.
//! - Supports arbitrary numeric stats with optional free-form grouping `tags`, base values,
//!   optional threshold crossings, and named/TTL modifiers.

use core::fmt;
use core::hash::{Hash, Hasher};
use core::marker::PhantomData;

use chromaturm_slice_sdk::{
    CodecError, EntityId, SchemaTyped, SliceContractCommand, SliceContractEvent, TypedKey,
    fnv1a_64_str,
};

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

// =============================================================================
// Compile-Time Strictly Typed Stat Identifiers (`StatId`, `StatTag`, `StatKey<S>`)
// =============================================================================

/// 8-byte `Copy` deterministic identifier for a pawn stat, derived at compile time via
/// FNV-1a 64-bit hashing of its canonical `namespace:name` string.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct StatId(pub u64);

impl StatId {
    /// Computes a [`StatId`] at compile time from a canonical `namespace:name` identifier.
    pub const fn from_canonical_name(canonical_name: &str) -> Self {
        Self(fnv1a_64_str(canonical_name))
    }

    pub const fn as_u64(self) -> u64 {
        self.0
    }

    pub const fn from_u64(raw: u64) -> Self {
        Self(raw)
    }
}

impl fmt::Display for StatId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "stat(0x{:016x})", self.0)
    }
}

/// Open compile-time marker trait implemented by zero-sized stat tag types.
///
/// Any slice may define its own stat tag with [`define_stat_tag!`] without modifying
/// `lib-stat-contract` or `slice-pawn-stats`.
pub trait StatTag: Copy + 'static {
    /// Canonical `namespace:name` identifier (used for hashing, HUD/debug labels, and collision detection).
    const CANONICAL_NAME: &'static str;

    /// Deterministic compile-time [`StatId`] derived from [`Self::CANONICAL_NAME`].
    const ID: StatId = StatId::from_canonical_name(Self::CANONICAL_NAME);
}

/// Zero-sized, `Copy` compile-time typed handle for a stat tag `S`.
pub struct StatKey<S: StatTag>(PhantomData<fn() -> S>);

impl<S: StatTag> StatKey<S> {
    /// Constructs the zero-sized [`StatKey`] for tag `S` at compile time.
    pub const fn new() -> Self {
        Self(PhantomData)
    }

    /// Returns the deterministic 8-byte [`StatId`] for `S`.
    pub const fn id(self) -> StatId {
        S::ID
    }

    /// Returns the canonical `namespace:name` identifier for `S`.
    pub const fn canonical_name(self) -> &'static str {
        S::CANONICAL_NAME
    }
}

impl<S: StatTag> Clone for StatKey<S> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<S: StatTag> Copy for StatKey<S> {}

impl<S: StatTag> Default for StatKey<S> {
    fn default() -> Self {
        Self::new()
    }
}

impl<S: StatTag> PartialEq for StatKey<S> {
    fn eq(&self, _other: &Self) -> bool {
        true
    }
}

impl<S: StatTag> Eq for StatKey<S> {}

impl<S: StatTag> Hash for StatKey<S> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        S::ID.hash(state);
    }
}

impl<S: StatTag> fmt::Debug for StatKey<S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "StatKey({:?}, {})", S::CANONICAL_NAME, S::ID)
    }
}

/// Declares a zero-sized [`StatTag`] type bound to a compile-time canonical `namespace:name`.
///
/// # Examples
/// ```
/// use lib_stat_contract::{StatKey, define_stat_tag};
///
/// define_stat_tag!(pub struct NanomeshActive = "slice_nanomesh:active");
/// pub const NANOMESH_ACTIVE: StatKey<NanomeshActive> = StatKey::new();
///
/// // Or declare the tag and const key together:
/// define_stat_tag!(pub struct Caffeinated = "slice_coffee:caffeinated", const CAFFEINATED);
/// ```
#[macro_export]
macro_rules! define_stat_tag {
    ($(#[$meta:meta])* $vis:vis struct $name:ident = $canonical:literal $(;)?) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
        $vis struct $name;

        impl $crate::StatTag for $name {
            const CANONICAL_NAME: &'static str = $canonical;
        }
    };
    ($(#[$meta:meta])* $vis:vis struct $name:ident = $canonical:literal, const $key_const:ident $(;)?) => {
        $crate::define_stat_tag!($(#[$meta])* $vis struct $name = $canonical);
        $vis const $key_const: $crate::StatKey<$name> = $crate::StatKey::new();
    };
}

/// Shared zero-sized stat tag types and [`StatKey`] constants for cross-slice interop.
///
/// Note: `lib-stat-contract` attaches zero simulation semantics or categories to these tags;
/// slices remain free to register, ignore, or define their own tags via [`define_stat_tag!`].
pub mod tags {
    define_stat_tag!(
        /// Colonist emotional baseline stat tag (`"stat:mood"`).
        pub struct Mood = "stat:mood",
        const MOOD
    );

    define_stat_tag!(
        /// Colonist hydration stat tag (`"stat:thirst"`).
        pub struct Thirst = "stat:thirst",
        const THIRST
    );

    define_stat_tag!(
        /// Colonist vitality / hit-point stat tag (`"stat:health"`).
        pub struct Health = "stat:health",
        const HEALTH
    );

    define_stat_tag!(
        /// Colonist cognitive/neural/tech/social throughput (`"slice_stat_baseline:bandwidth"`).
        pub struct Bandwidth = "slice_stat_baseline:bandwidth",
        const BANDWIDTH
    );

    define_stat_tag!(
        /// Colonist physical pace, reflexes, work & movement cadence (`"slice_stat_baseline:tempo"`).
        pub struct Tempo = "slice_stat_baseline:tempo",
        const TEMPO
    );

    define_stat_tag!(
        /// Colonist mental & physical resilience against stress, acid rain, and withdrawal (`"slice_stat_baseline:stability"`).
        pub struct Stability = "slice_stat_baseline:stability",
        const STABILITY
    );
}

/// Returns the Tier 3 read-only [`TypedKey`] publishing `entity`'s live [`StatTableSnapshot`].
///
/// Generational [`EntityId`]s have `generation >= 1` in the upper 32 bits, so `entity.to_u64()`
/// never collides with low reserved summary keys.
pub const fn entity_stat_snapshot_key(entity: EntityId) -> TypedKey<StatTableSnapshot> {
    TypedKey::new(PAWN_STATS_NAMESPACE, entity.to_u64())
}

/// Threshold transition emitted when a stat's effective value crosses a configured boundary.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u8)]
pub enum StatThresholdKind {
    Low = 0,
    Critical = 1,
    High = 2,
    Recovered = 3,
}

impl StatThresholdKind {
    pub const fn as_u8(self) -> u8 {
        self as u8
    }

    pub const fn from_u8(raw: u8) -> Result<Self, CodecError> {
        match raw {
            0 => Ok(Self::Low),
            1 => Ok(Self::Critical),
            2 => Ok(Self::High),
            3 => Ok(Self::Recovered),
            _ => Err(CodecError::InvalidValue(
                "unknown StatThresholdKind discriminant",
            )),
        }
    }
}

/// Purely abstract, domain-agnostic schema for a single pawn stat registered with `slice-pawn-stats`.
#[derive(Debug, Clone, PartialEq)]
pub struct StatDefinition {
    pub stat_id: StatId,
    /// Canonical `namespace:name` used for HUD/debug labels and hash-collision rejection.
    pub canonical_name: String,
    pub display_name: String,
    pub min_value: f32,
    pub max_value: f32,
    pub default_value: f32,
    /// Signed per-tick base drain rate clamped to `[min_value, max_value]`:
    /// positive drains toward `min_value`, negative regenerates toward `max_value`, `0.0` is static.
    pub decay_per_tick: f32,
    pub low_threshold: Option<f32>,
    pub critical_threshold: Option<f32>,
    pub high_threshold: Option<f32>,
    pub owner_slice: String,
    /// Optional free-form tags (e.g. for UI grouping or filtering); `slice-pawn-stats` assigns no semantics to them.
    pub tags: Vec<String>,
    /// Transparent player-facing description surfaced in live `(?)` docs popovers.
    pub description: String,
    /// Transparent cross-stat and slice influence notes surfaced in live `(?)` docs popovers.
    pub influences: Vec<String>,
}

impl StatDefinition {
    /// Constructs a strongly typed [`StatDefinition`] bound to `key`.
    pub fn for_key<S: StatTag>(
        key: StatKey<S>,
        display_name: impl Into<String>,
        min_value: f32,
        max_value: f32,
        default_value: f32,
        decay_per_tick: f32,
        owner_slice: impl Into<String>,
    ) -> Self {
        Self {
            stat_id: key.id(),
            canonical_name: key.canonical_name().to_string(),
            display_name: display_name.into(),
            min_value,
            max_value,
            default_value,
            decay_per_tick,
            low_threshold: None,
            critical_threshold: None,
            high_threshold: None,
            owner_slice: owner_slice.into(),
            tags: Vec::new(),
            description: String::new(),
            influences: Vec::new(),
        }
    }

    /// Configures optional low/critical/high threshold crossings.
    pub fn with_thresholds(
        mut self,
        low: Option<f32>,
        critical: Option<f32>,
        high: Option<f32>,
    ) -> Self {
        self.low_threshold = low;
        self.critical_threshold = critical;
        self.high_threshold = high;
        self
    }

    /// Attaches free-form grouping tags (UI/debug metadata only).
    pub fn with_tags<I, T>(mut self, tags: I) -> Self
    where
        I: IntoIterator<Item = T>,
        T: Into<String>,
    {
        self.tags = tags.into_iter().map(Into::into).collect();
        self
    }

    /// Sets the transparent player-facing description surfaced in live `(?)` docs popovers.
    pub fn with_description(mut self, description: impl Into<String>) -> Self {
        self.description = description.into();
        self
    }

    /// Sets transparent cross-stat influence notes surfaced in live `(?)` docs popovers.
    pub fn with_influences<I, T>(mut self, influences: I) -> Self
    where
        I: IntoIterator<Item = T>,
        T: Into<String>,
    {
        self.influences = influences.into_iter().map(Into::into).collect();
        self
    }

    /// Validates invariants required for safe deterministic simulation.
    pub fn validate(&self) -> Result<(), CodecError> {
        if self.stat_id.as_u64() == 0 {
            return Err(CodecError::InvalidValue(
                "StatDefinition stat_id must be non-zero",
            ));
        }
        if self.canonical_name.is_empty() || self.canonical_name.len() > MAX_IDENTIFIER_LEN {
            return Err(CodecError::InvalidValue(
                "StatDefinition canonical_name must be non-empty and within length bounds",
            ));
        }
        if self.display_name.len() > MAX_IDENTIFIER_LEN {
            return Err(CodecError::InvalidValue(
                "StatDefinition display_name exceeds length bounds",
            ));
        }
        if self.owner_slice.is_empty() || self.owner_slice.len() > MAX_IDENTIFIER_LEN {
            return Err(CodecError::InvalidValue(
                "StatDefinition owner_slice must be non-empty and within length bounds",
            ));
        }
        if self.tags.len() > MAX_STAT_TAGS {
            return Err(CodecError::InvalidValue(
                "StatDefinition tags count exceeds maximum",
            ));
        }
        if self
            .tags
            .iter()
            .any(|t| t.is_empty() || t.len() > MAX_IDENTIFIER_LEN)
        {
            return Err(CodecError::InvalidValue(
                "StatDefinition tags must be non-empty and within length bounds",
            ));
        }
        if self.description.len() > MAX_DOC_TEXT_LEN {
            return Err(CodecError::InvalidValue(
                "StatDefinition description exceeds length bounds",
            ));
        }
        if self.influences.len() > MAX_STAT_INFLUENCES {
            return Err(CodecError::InvalidValue(
                "StatDefinition influences count exceeds maximum",
            ));
        }
        if self
            .influences
            .iter()
            .any(|line| line.is_empty() || line.len() > MAX_DOC_TEXT_LEN)
        {
            return Err(CodecError::InvalidValue(
                "StatDefinition influences must be non-empty and within length bounds",
            ));
        }
        if !self.min_value.is_finite()
            || !self.max_value.is_finite()
            || !self.default_value.is_finite()
            || !self.decay_per_tick.is_finite()
        {
            return Err(CodecError::InvalidValue(
                "StatDefinition numeric bounds/defaults/decay must be finite",
            ));
        }
        if self.min_value > self.max_value {
            return Err(CodecError::InvalidValue(
                "StatDefinition min_value must be <= max_value",
            ));
        }
        if self.low_threshold.is_some_and(|v| !v.is_finite())
            || self.critical_threshold.is_some_and(|v| !v.is_finite())
            || self.high_threshold.is_some_and(|v| !v.is_finite())
        {
            return Err(CodecError::InvalidValue(
                "StatDefinition thresholds must be finite when set",
            ));
        }
        Ok(())
    }

    /// Clamps `value` to `[self.min_value, self.max_value]`.
    pub fn clamp(&self, value: f32) -> f32 {
        value.clamp(self.min_value, self.max_value)
    }

    /// Normalizes `value` into `[0.0, 1.0]` relative to `[min_value, max_value]`.
    pub fn normalize(&self, value: f32) -> f32 {
        let span = self.max_value - self.min_value;
        if span <= f32::EPSILON {
            if value >= self.max_value { 1.0 } else { 0.0 }
        } else {
            ((value - self.min_value) / span).clamp(0.0, 1.0)
        }
    }

    /// Encodes this definition into canonical wire bytes.
    pub fn encode_bytes(&self, out: &mut Vec<u8>) {
        write_stat_id(out, self.stat_id);
        write_str(out, &self.canonical_name);
        write_str(out, &self.display_name);
        write_f32(out, self.min_value);
        write_f32(out, self.max_value);
        write_f32(out, self.default_value);
        write_f32(out, self.decay_per_tick);
        write_opt_f32(out, self.low_threshold);
        write_opt_f32(out, self.critical_threshold);
        write_opt_f32(out, self.high_threshold);
        write_str(out, &self.owner_slice);
        let tag_count = u32::try_from(self.tags.len()).unwrap_or(u32::MAX);
        out.extend_from_slice(&tag_count.to_le_bytes());
        for tag in &self.tags {
            write_str(out, tag);
        }
        write_str(out, &self.description);
        let inf_count = u32::try_from(self.influences.len()).unwrap_or(u32::MAX);
        out.extend_from_slice(&inf_count.to_le_bytes());
        for line in &self.influences {
            write_str(out, line);
        }
    }

    /// Decodes a `StatDefinition` from a [`ByteReader`].
    pub fn decode_from(reader: &mut ByteReader<'_>) -> Result<Self, CodecError> {
        let stat_id = reader.read_stat_id()?;
        let canonical_name = reader.read_non_empty_str()?;
        let display_name = reader.read_str()?;
        let min_value = reader.read_finite_f32()?;
        let max_value = reader.read_finite_f32()?;
        let default_value = reader.read_finite_f32()?;
        let decay_per_tick = reader.read_finite_f32()?;
        let low_threshold = reader.read_opt_finite_f32()?;
        let critical_threshold = reader.read_opt_finite_f32()?;
        let high_threshold = reader.read_opt_finite_f32()?;
        let owner_slice = reader.read_str()?;
        let tag_count = reader.read_u32()? as usize;
        if tag_count > MAX_STAT_TAGS {
            return Err(CodecError::InvalidValue(
                "StatDefinition tags count exceeds maximum",
            ));
        }
        let mut tags = Vec::with_capacity(tag_count);
        for _ in 0..tag_count {
            tags.push(reader.read_non_empty_str()?);
        }
        let description = reader.read_doc_str()?;
        let inf_count = reader.read_u32()? as usize;
        if inf_count > MAX_STAT_INFLUENCES {
            return Err(CodecError::InvalidValue(
                "StatDefinition influences count exceeds maximum",
            ));
        }
        let mut influences = Vec::with_capacity(inf_count);
        for _ in 0..inf_count {
            let line = reader.read_doc_str()?;
            if line.is_empty() {
                return Err(CodecError::InvalidValue(
                    "StatDefinition influence line must not be empty",
                ));
            }
            influences.push(line);
        }
        let def = Self {
            stat_id,
            canonical_name,
            display_name,
            min_value,
            max_value,
            default_value,
            decay_per_tick,
            low_threshold,
            critical_threshold,
            high_threshold,
            owner_slice,
            tags,
            description,
            influences,
        };
        def.validate()?;
        Ok(def)
    }
}

// =============================================================================
// Tier 4 Contract Commands (handled by `slice-pawn-stats`)
// =============================================================================

/// Registers (or updates) a stat definition in `slice-pawn-stats`.
#[derive(Debug, Clone, PartialEq)]
pub struct RegisterStatCmd(pub StatDefinition);

impl RegisterStatCmd {
    /// Strongly typed constructor binding this registration to `key`.
    pub fn for_key<S: StatTag>(
        key: StatKey<S>,
        display_name: impl Into<String>,
        min_value: f32,
        max_value: f32,
        default_value: f32,
        decay_per_tick: f32,
        owner_slice: impl Into<String>,
    ) -> Self {
        Self(StatDefinition::for_key(
            key,
            display_name,
            min_value,
            max_value,
            default_value,
            decay_per_tick,
            owner_slice,
        ))
    }

    /// Configures optional low/critical/high threshold crossings.
    pub fn with_thresholds(
        mut self,
        low: Option<f32>,
        critical: Option<f32>,
        high: Option<f32>,
    ) -> Self {
        self.0 = self.0.with_thresholds(low, critical, high);
        self
    }

    /// Attaches free-form grouping tags (UI/debug metadata only).
    pub fn with_tags<I, T>(mut self, tags: I) -> Self
    where
        I: IntoIterator<Item = T>,
        T: Into<String>,
    {
        self.0 = self.0.with_tags(tags);
        self
    }

    /// Sets the transparent player-facing description surfaced in live `(?)` docs popovers.
    pub fn with_description(mut self, description: impl Into<String>) -> Self {
        self.0 = self.0.with_description(description);
        self
    }

    /// Sets transparent cross-stat influence notes surfaced in live `(?)` docs popovers.
    pub fn with_influences<I, T>(mut self, influences: I) -> Self
    where
        I: IntoIterator<Item = T>,
        T: Into<String>,
    {
        self.0 = self.0.with_influences(influences);
        self
    }
}

impl SliceContractCommand for RegisterStatCmd {
    const INTERFACE_ID: &'static str = "chromaturm:pawn-stats/register-stat@0.2.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:pawn-stats/register-stat@0.2.0|RegisterStatCmd(StatDefinition:v4:stat_id_u64+docs)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(72);
        self.0.encode_bytes(&mut out);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut reader = ByteReader::new(bytes);
        let def = StatDefinition::decode_from(&mut reader)?;
        reader.finish()?;
        Ok(Self(def))
    }
}

/// Cleanly unregisters a stat owned by `owner_slice` from `slice-pawn-stats`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnregisterStatCmd {
    pub stat_id: StatId,
    pub owner_slice: String,
}

impl UnregisterStatCmd {
    /// Strongly typed constructor bound to `key`.
    pub fn new<S: StatTag>(key: StatKey<S>, owner_slice: impl Into<String>) -> Self {
        Self {
            stat_id: key.id(),
            owner_slice: owner_slice.into(),
        }
    }
}

impl SliceContractCommand for UnregisterStatCmd {
    const INTERFACE_ID: &'static str = "chromaturm:pawn-stats/unregister-stat@0.2.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:pawn-stats/unregister-stat@0.2.0|UnregisterStatCmd(stat_id:u64,owner_slice:str)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(12 + self.owner_slice.len());
        write_stat_id(&mut out, self.stat_id);
        write_str(&mut out, &self.owner_slice);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut reader = ByteReader::new(bytes);
        let stat_id = reader.read_stat_id()?;
        let owner_slice = reader.read_non_empty_str()?;
        reader.finish()?;
        Ok(Self {
            stat_id,
            owner_slice,
        })
    }
}

/// Adjusts an entity's base value for `stat_id` by `delta` (clamped to `[min_value, max_value]`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ModifyStatCmd {
    pub entity: EntityId,
    pub stat_id: StatId,
    pub delta: f32,
}

impl ModifyStatCmd {
    /// Strongly typed constructor bound to `key`.
    pub const fn new<S: StatTag>(entity: EntityId, key: StatKey<S>, delta: f32) -> Self {
        Self {
            entity,
            stat_id: key.id(),
            delta,
        }
    }
}

impl SliceContractCommand for ModifyStatCmd {
    const INTERFACE_ID: &'static str = "chromaturm:pawn-stats/modify-stat@0.2.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:pawn-stats/modify-stat@0.2.0|ModifyStatCmd(entity:u64,stat_id:u64,delta:f32)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(20);
        write_entity(&mut out, self.entity);
        write_stat_id(&mut out, self.stat_id);
        write_f32(&mut out, self.delta);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut reader = ByteReader::new(bytes);
        let entity = reader.read_entity()?;
        let stat_id = reader.read_stat_id()?;
        let delta = reader.read_finite_f32()?;
        reader.finish()?;
        Ok(Self {
            entity,
            stat_id,
            delta,
        })
    }
}

/// Sets an entity's base value for `stat_id` to `value` (clamped to `[min_value, max_value]`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SetStatCmd {
    pub entity: EntityId,
    pub stat_id: StatId,
    pub value: f32,
}

impl SetStatCmd {
    /// Strongly typed constructor bound to `key`.
    pub const fn new<S: StatTag>(entity: EntityId, key: StatKey<S>, value: f32) -> Self {
        Self {
            entity,
            stat_id: key.id(),
            value,
        }
    }
}

impl SliceContractCommand for SetStatCmd {
    const INTERFACE_ID: &'static str = "chromaturm:pawn-stats/set-stat@0.2.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:pawn-stats/set-stat@0.2.0|SetStatCmd(entity:u64,stat_id:u64,value:f32)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(20);
        write_entity(&mut out, self.entity);
        write_stat_id(&mut out, self.stat_id);
        write_f32(&mut out, self.value);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut reader = ByteReader::new(bytes);
        let entity = reader.read_entity()?;
        let stat_id = reader.read_stat_id()?;
        let value = reader.read_finite_f32()?;
        reader.finish()?;
        Ok(Self {
            entity,
            stat_id,
            value,
        })
    }
}

/// Applies or updates a named modifier on `(entity, stat_id)` owned by `owner_slice`.
///
/// Effective ceiling = `(max_value + sum(modifiers.max_delta)).max(min_value)`.
/// Effective stat value = `(base_value + sum(modifiers.flat_delta)).clamp(min_value, effective_max)`.
/// - `max_delta: 0.0` (default) preserves the stat's base `max_value` ceiling.
/// - `max_delta > 0.0` raises the ceiling (e.g. enabling 30+ values on a `0..=30` baseline).
/// - `ttl_ticks: None` creates a permanent modifier until explicitly removed or `owner_slice` is unmounted.
/// - `ttl_ticks: Some(n)` expires automatically after `n` simulation ticks.
#[derive(Debug, Clone, PartialEq)]
pub struct ApplyStatModifierCmd {
    pub entity: EntityId,
    pub stat_id: StatId,
    pub modifier_id: String,
    pub flat_delta: f32,
    pub max_delta: f32,
    pub ttl_ticks: Option<u32>,
    pub owner_slice: String,
}

impl ApplyStatModifierCmd {
    /// Strongly typed constructor bound to `key` (defaults `max_delta` to `0.0`).
    pub fn new<S: StatTag>(
        entity: EntityId,
        key: StatKey<S>,
        modifier_id: impl Into<String>,
        flat_delta: f32,
        ttl_ticks: Option<u32>,
        owner_slice: impl Into<String>,
    ) -> Self {
        Self {
            entity,
            stat_id: key.id(),
            modifier_id: modifier_id.into(),
            flat_delta,
            max_delta: 0.0,
            ttl_ticks,
            owner_slice: owner_slice.into(),
        }
    }

    /// Configures an additive ceiling adjustment (`max_delta`) applied to the stat's `max_value`
    /// while this modifier is active.
    pub const fn with_max_delta(mut self, max_delta: f32) -> Self {
        self.max_delta = max_delta;
        self
    }
}

impl SliceContractCommand for ApplyStatModifierCmd {
    const INTERFACE_ID: &'static str = "chromaturm:pawn-stats/apply-stat-modifier@0.2.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:pawn-stats/apply-stat-modifier@0.2.0|ApplyStatModifierCmd(entity:u64,stat_id:u64,modifier_id:str,flat_delta:f32,max_delta:f32,ttl_ticks:opt_u32,owner_slice:str)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(36 + self.modifier_id.len() + self.owner_slice.len());
        write_entity(&mut out, self.entity);
        write_stat_id(&mut out, self.stat_id);
        write_str(&mut out, &self.modifier_id);
        write_f32(&mut out, self.flat_delta);
        write_f32(&mut out, self.max_delta);
        write_opt_u32(&mut out, self.ttl_ticks);
        write_str(&mut out, &self.owner_slice);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut reader = ByteReader::new(bytes);
        let entity = reader.read_entity()?;
        let stat_id = reader.read_stat_id()?;
        let modifier_id = reader.read_non_empty_str()?;
        let flat_delta = reader.read_finite_f32()?;
        let max_delta = reader.read_finite_f32()?;
        let ttl_ticks = reader.read_opt_u32()?;
        let owner_slice = reader.read_non_empty_str()?;
        reader.finish()?;
        Ok(Self {
            entity,
            stat_id,
            modifier_id,
            flat_delta,
            max_delta,
            ttl_ticks,
            owner_slice,
        })
    }
}

/// Removes a named modifier owned by `owner_slice` from `(entity, stat_id)`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoveStatModifierCmd {
    pub entity: EntityId,
    pub stat_id: StatId,
    pub modifier_id: String,
    pub owner_slice: String,
}

impl RemoveStatModifierCmd {
    /// Strongly typed constructor bound to `key`.
    pub fn new<S: StatTag>(
        entity: EntityId,
        key: StatKey<S>,
        modifier_id: impl Into<String>,
        owner_slice: impl Into<String>,
    ) -> Self {
        Self {
            entity,
            stat_id: key.id(),
            modifier_id: modifier_id.into(),
            owner_slice: owner_slice.into(),
        }
    }
}

impl SliceContractCommand for RemoveStatModifierCmd {
    const INTERFACE_ID: &'static str = "chromaturm:pawn-stats/remove-stat-modifier@0.2.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:pawn-stats/remove-stat-modifier@0.2.0|RemoveStatModifierCmd(entity:u64,stat_id:u64,modifier_id:str,owner_slice:str)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(24 + self.modifier_id.len() + self.owner_slice.len());
        write_entity(&mut out, self.entity);
        write_stat_id(&mut out, self.stat_id);
        write_str(&mut out, &self.modifier_id);
        write_str(&mut out, &self.owner_slice);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut reader = ByteReader::new(bytes);
        let entity = reader.read_entity()?;
        let stat_id = reader.read_stat_id()?;
        let modifier_id = reader.read_non_empty_str()?;
        let owner_slice = reader.read_non_empty_str()?;
        reader.finish()?;
        Ok(Self {
            entity,
            stat_id,
            modifier_id,
            owner_slice,
        })
    }
}

// =============================================================================
// Tier 4 Contract Events (published by `slice-pawn-stats`)
// =============================================================================

/// Published on the Central Event Bus whenever a pawn's effective stat value changes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StatChangedEvent {
    pub entity: EntityId,
    pub stat_id: StatId,
    pub old_value: f32,
    pub new_value: f32,
    pub normalized: f32,
}

impl StatChangedEvent {
    /// Returns `true` if this event refers to the stat identified by `key`.
    pub const fn is<S: StatTag>(&self, key: StatKey<S>) -> bool {
        self.stat_id.as_u64() == key.id().as_u64()
    }
}

impl SliceContractEvent for StatChangedEvent {
    const INTERFACE_ID: &'static str = "chromaturm:pawn-stats/stat-changed@0.2.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:pawn-stats/stat-changed@0.2.0|StatChangedEvent(entity:u64,stat_id:u64,old:f32,new:f32,norm:f32)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(28);
        write_entity(&mut out, self.entity);
        write_stat_id(&mut out, self.stat_id);
        write_f32(&mut out, self.old_value);
        write_f32(&mut out, self.new_value);
        write_f32(&mut out, self.normalized);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut reader = ByteReader::new(bytes);
        let entity = reader.read_entity()?;
        let stat_id = reader.read_stat_id()?;
        let old_value = reader.read_finite_f32()?;
        let new_value = reader.read_finite_f32()?;
        let normalized = reader.read_finite_f32()?;
        reader.finish()?;
        Ok(Self {
            entity,
            stat_id,
            old_value,
            new_value,
            normalized,
        })
    }
}

/// Published on the Central Event Bus when a pawn's effective stat value crosses a threshold.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StatThresholdCrossedEvent {
    pub entity: EntityId,
    pub stat_id: StatId,
    pub threshold: StatThresholdKind,
    pub value: f32,
}

impl StatThresholdCrossedEvent {
    /// Returns `true` if this event refers to the stat identified by `key`.
    pub const fn is<S: StatTag>(&self, key: StatKey<S>) -> bool {
        self.stat_id.as_u64() == key.id().as_u64()
    }
}

impl SliceContractEvent for StatThresholdCrossedEvent {
    const INTERFACE_ID: &'static str = "chromaturm:pawn-stats/stat-threshold-crossed@0.2.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:pawn-stats/stat-threshold-crossed@0.2.0|StatThresholdCrossedEvent(entity:u64,stat_id:u64,threshold:u8,value:f32)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(21);
        write_entity(&mut out, self.entity);
        write_stat_id(&mut out, self.stat_id);
        out.push(self.threshold.as_u8());
        write_f32(&mut out, self.value);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut reader = ByteReader::new(bytes);
        let entity = reader.read_entity()?;
        let stat_id = reader.read_stat_id()?;
        let threshold = StatThresholdKind::from_u8(reader.read_u8()?)?;
        let value = reader.read_finite_f32()?;
        reader.finish()?;
        Ok(Self {
            entity,
            stat_id,
            threshold,
            value,
        })
    }
}

// =============================================================================
// Tier 3 TypedStore Read-Only Snapshot
// =============================================================================

/// Single stat entry published in an entity's read-only [`StatTableSnapshot`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StatEntrySnapshot {
    pub stat_id: StatId,
    pub base_value: f32,
    pub effective_value: f32,
    pub normalized: f32,
    pub active_modifier_count: u16,
}

/// Read-only snapshot of all live stats on one pawn, published under [`entity_stat_snapshot_key`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct StatTableSnapshot {
    pub entries: Vec<StatEntrySnapshot>,
}

impl StatTableSnapshot {
    /// Looks up a stat entry by compile-time typed [`StatKey`].
    pub fn get<S: StatTag>(&self, key: StatKey<S>) -> Option<&StatEntrySnapshot> {
        self.get_by_id(key.id())
    }

    /// Looks up a stat entry by raw [`StatId`].
    pub fn get_by_id(&self, stat_id: StatId) -> Option<&StatEntrySnapshot> {
        self.entries.iter().find(|e| e.stat_id == stat_id)
    }

    /// Returns the live effective value for `key`, if registered.
    pub fn effective<S: StatTag>(&self, key: StatKey<S>) -> Option<f32> {
        self.get(key).map(|e| e.effective_value)
    }

    /// Returns the live base value (before modifiers) for `key`, if registered.
    pub fn base<S: StatTag>(&self, key: StatKey<S>) -> Option<f32> {
        self.get(key).map(|e| e.base_value)
    }
}

impl SchemaTyped for StatTableSnapshot {
    const SCHEMA_NAME: &'static str = "chromaturm:lib_stat_contract/stat_table_snapshot:v2";

    fn encode(&self) -> Vec<u8> {
        let count = u32::try_from(self.entries.len()).unwrap_or(u32::MAX);
        let mut out = Vec::with_capacity(4 + self.entries.len() * 22);
        out.extend_from_slice(&count.to_le_bytes());
        for entry in &self.entries {
            write_stat_id(&mut out, entry.stat_id);
            write_f32(&mut out, entry.base_value);
            write_f32(&mut out, entry.effective_value);
            write_f32(&mut out, entry.normalized);
            out.extend_from_slice(&entry.active_modifier_count.to_le_bytes());
        }
        out
    }

    fn decode(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut reader = ByteReader::new(bytes);
        let count = reader.read_u32()? as usize;
        if count > MAX_SNAPSHOT_ENTRIES {
            return Err(CodecError::InvalidValue(
                "StatTableSnapshot entry count exceeds limit",
            ));
        }
        let mut entries = Vec::with_capacity(count);
        for _ in 0..count {
            let stat_id = reader.read_stat_id()?;
            let base_value = reader.read_finite_f32()?;
            let effective_value = reader.read_finite_f32()?;
            let normalized = reader.read_finite_f32()?;
            let active_modifier_count = reader.read_u16()?;
            entries.push(StatEntrySnapshot {
                stat_id,
                base_value,
                effective_value,
                normalized,
                active_modifier_count,
            });
        }
        reader.finish()?;
        Ok(Self { entries })
    }
}

// =============================================================================
// Bounds-checked wire codec helpers
// =============================================================================

fn write_entity(out: &mut Vec<u8>, entity: EntityId) {
    out.extend_from_slice(&entity.to_u64().to_le_bytes());
}

fn write_stat_id(out: &mut Vec<u8>, stat_id: StatId) {
    out.extend_from_slice(&stat_id.as_u64().to_le_bytes());
}

fn write_f32(out: &mut Vec<u8>, value: f32) {
    out.extend_from_slice(&value.to_le_bytes());
}

fn write_opt_f32(out: &mut Vec<u8>, value: Option<f32>) {
    match value {
        Some(v) => {
            out.push(1);
            write_f32(out, v);
        }
        None => out.push(0),
    }
}

fn write_opt_u32(out: &mut Vec<u8>, value: Option<u32>) {
    match value {
        Some(v) => {
            out.push(1);
            out.extend_from_slice(&v.to_le_bytes());
        }
        None => out.push(0),
    }
}

fn write_str(out: &mut Vec<u8>, s: &str) {
    let len = u32::try_from(s.len()).unwrap_or(u32::MAX);
    out.extend_from_slice(&len.to_le_bytes());
    out.extend_from_slice(s.as_bytes());
}

/// Bounds-checked sequential wire reader shared across contract types and snapshots.
#[derive(Debug)]
pub struct ByteReader<'a> {
    bytes: &'a [u8],
    offset: usize,
}

impl<'a> ByteReader<'a> {
    pub const fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, offset: 0 }
    }

    pub fn read_slice(&mut self, len: usize) -> Result<&'a [u8], CodecError> {
        let end = self
            .offset
            .checked_add(len)
            .ok_or(CodecError::UnexpectedEof)?;
        if end > self.bytes.len() {
            return Err(CodecError::UnexpectedEof);
        }
        let slice = &self.bytes[self.offset..end];
        self.offset = end;
        Ok(slice)
    }

    pub fn read_u8(&mut self) -> Result<u8, CodecError> {
        Ok(self.read_slice(1)?[0])
    }

    pub fn read_u16(&mut self) -> Result<u16, CodecError> {
        let b = self.read_slice(2)?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }

    pub fn read_u32(&mut self) -> Result<u32, CodecError> {
        let b = self.read_slice(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    pub fn read_u64(&mut self) -> Result<u64, CodecError> {
        let b = self.read_slice(8)?;
        Ok(u64::from_le_bytes([
            b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7],
        ]))
    }

    pub fn read_entity(&mut self) -> Result<EntityId, CodecError> {
        Ok(EntityId::from_u64(self.read_u64()?))
    }

    pub fn read_stat_id(&mut self) -> Result<StatId, CodecError> {
        let id = StatId::from_u64(self.read_u64()?);
        if id.as_u64() == 0 {
            return Err(CodecError::InvalidValue("StatId must be non-zero"));
        }
        Ok(id)
    }

    pub fn read_finite_f32(&mut self) -> Result<f32, CodecError> {
        let b = self.read_slice(4)?;
        let v = f32::from_le_bytes([b[0], b[1], b[2], b[3]]);
        if !v.is_finite() {
            return Err(CodecError::InvalidValue("float must be finite"));
        }
        Ok(v)
    }

    pub fn read_opt_finite_f32(&mut self) -> Result<Option<f32>, CodecError> {
        match self.read_u8()? {
            0 => Ok(None),
            1 => Ok(Some(self.read_finite_f32()?)),
            _ => Err(CodecError::InvalidValue("Option tag must be 0 or 1")),
        }
    }

    pub fn read_opt_u32(&mut self) -> Result<Option<u32>, CodecError> {
        match self.read_u8()? {
            0 => Ok(None),
            1 => Ok(Some(self.read_u32()?)),
            _ => Err(CodecError::InvalidValue("Option tag must be 0 or 1")),
        }
    }

    pub fn read_str(&mut self) -> Result<String, CodecError> {
        let len = self.read_u32()? as usize;
        if len > MAX_IDENTIFIER_LEN {
            return Err(CodecError::InvalidValue("string exceeds maximum length"));
        }
        let raw = self.read_slice(len)?;
        std::str::from_utf8(raw)
            .map(ToOwned::to_owned)
            .map_err(|_| CodecError::InvalidUtf8)
    }

    pub fn read_doc_str(&mut self) -> Result<String, CodecError> {
        let len = self.read_u32()? as usize;
        if len > MAX_DOC_TEXT_LEN {
            return Err(CodecError::InvalidValue(
                "doc string exceeds maximum length",
            ));
        }
        let raw = self.read_slice(len)?;
        std::str::from_utf8(raw)
            .map(ToOwned::to_owned)
            .map_err(|_| CodecError::InvalidUtf8)
    }

    pub fn read_non_empty_str(&mut self) -> Result<String, CodecError> {
        let s = self.read_str()?;
        if s.is_empty() {
            return Err(CodecError::InvalidValue("identifier must not be empty"));
        }
        Ok(s)
    }

    pub fn finish(&self) -> Result<(), CodecError> {
        if self.offset != self.bytes.len() {
            return Err(CodecError::TrailingBytes);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chromaturm_slice_sdk::ContractError;

    define_stat_tag!(struct AlphaMetric = "slice_alpha:metric", const ALPHA_METRIC);

    fn sample_def() -> StatDefinition {
        StatDefinition::for_key(
            ALPHA_METRIC,
            "Alpha Metric",
            1.0,
            20.0,
            10.0,
            0.0,
            "slice-alpha",
        )
        .with_thresholds(None, None, Some(18.0))
        .with_tags(["ui:primary", "combat"])
        .with_description("Synthetic metric measuring neural signal clarity.")
        .with_influences(["Boosted by cyberdecks", "Drained by signal jammers"])
    }

    #[test]
    fn stat_key_is_zero_sized_and_compile_time_hashed() {
        assert_eq!(core::mem::size_of::<StatKey<AlphaMetric>>(), 0);
        assert_eq!(core::mem::size_of::<StatId>(), 8);
        assert_eq!(
            ALPHA_METRIC.id(),
            StatId::from_canonical_name("slice_alpha:metric")
        );
        assert_ne!(tags::MOOD.id(), tags::THIRST.id());
        assert_ne!(tags::HEALTH.id(), tags::BANDWIDTH.id());
        assert_ne!(tags::BANDWIDTH.id(), tags::TEMPO.id());
        assert_ne!(tags::TEMPO.id(), tags::STABILITY.id());
        assert_ne!(tags::BANDWIDTH.id(), tags::STABILITY.id());
    }

    #[test]
    fn register_and_unregister_stat_cmd_roundtrip_and_bounds() {
        let cmd = RegisterStatCmd(sample_def());
        let env = cmd.to_envelope();
        assert_eq!(env.decode::<RegisterStatCmd>().unwrap(), cmd);

        // Truncated & trailing bytes rejected.
        let mut bytes = cmd.encode_contract();
        assert_eq!(
            RegisterStatCmd::decode_contract(&bytes[..bytes.len() - 1]),
            Err(CodecError::UnexpectedEof)
        );
        bytes.push(0xAA);
        assert_eq!(
            RegisterStatCmd::decode_contract(&bytes),
            Err(CodecError::TrailingBytes)
        );

        // Invalid min > max rejected.
        let mut bad = sample_def();
        bad.min_value = 30.0;
        let bad_bytes = RegisterStatCmd(bad).encode_contract();
        assert!(matches!(
            RegisterStatCmd::decode_contract(&bad_bytes),
            Err(CodecError::InvalidValue(_))
        ));

        let unreg = UnregisterStatCmd::new(ALPHA_METRIC, "slice-alpha");
        let env = unreg.to_envelope();
        assert_eq!(env.decode::<UnregisterStatCmd>().unwrap(), unreg);
    }

    #[test]
    fn modify_set_and_modifier_commands_roundtrip() {
        let pawn = EntityId::new(7, 2);

        let modify = ModifyStatCmd::new(pawn, tags::MOOD, -12.5);
        assert_eq!(
            modify.to_envelope().decode::<ModifyStatCmd>().unwrap(),
            modify
        );

        let set = SetStatCmd::new(pawn, tags::THIRST, 42.0);
        assert_eq!(set.to_envelope().decode::<SetStatCmd>().unwrap(), set);

        let apply = ApplyStatModifierCmd::new(
            pawn,
            tags::TEMPO,
            "caffeine_tempo_jolt",
            4.0,
            Some(20),
            "slice-coffee",
        )
        .with_max_delta(10.0);
        assert_eq!(
            apply
                .to_envelope()
                .decode::<ApplyStatModifierCmd>()
                .unwrap(),
            apply
        );
        assert_eq!(apply.max_delta, 10.0);

        let remove =
            RemoveStatModifierCmd::new(pawn, tags::TEMPO, "caffeine_tempo_jolt", "slice-coffee");
        assert_eq!(
            remove
                .to_envelope()
                .decode::<RemoveStatModifierCmd>()
                .unwrap(),
            remove
        );

        // Wrong schema hash rejected cleanly.
        let mut bad_env = modify.to_envelope();
        bad_env.schema_hash ^= 0x1;
        assert!(matches!(
            bad_env.decode::<ModifyStatCmd>(),
            Err(ContractError::SchemaMismatch { .. })
        ));
    }

    #[test]
    fn events_and_snapshot_roundtrip_with_typed_keys() {
        let pawn = EntityId::new(3, 1);

        let changed = StatChangedEvent {
            entity: pawn,
            stat_id: tags::MOOD.id(),
            old_value: 75.0,
            new_value: 87.0,
            normalized: 0.87,
        };
        assert!(changed.is(tags::MOOD));
        assert!(!changed.is(tags::THIRST));
        assert_eq!(
            changed.to_envelope().decode::<StatChangedEvent>().unwrap(),
            changed
        );

        let crossed = StatThresholdCrossedEvent {
            entity: pawn,
            stat_id: tags::THIRST.id(),
            threshold: StatThresholdKind::Low,
            value: 29.4,
        };
        assert!(crossed.is(tags::THIRST));
        assert!(!crossed.is(tags::MOOD));
        assert_eq!(
            crossed
                .to_envelope()
                .decode::<StatThresholdCrossedEvent>()
                .unwrap(),
            crossed
        );

        let snap = StatTableSnapshot {
            entries: vec![StatEntrySnapshot {
                stat_id: tags::TEMPO.id(),
                base_value: 15.0,
                effective_value: 19.0,
                normalized: 19.0 / 30.0,
                active_modifier_count: 1,
            }],
        };
        let encoded = snap.encode();
        let decoded = StatTableSnapshot::decode(&encoded).unwrap();
        assert_eq!(decoded, snap);
        assert_eq!(decoded.effective(tags::TEMPO), Some(19.0));
        assert_eq!(decoded.base(tags::TEMPO), Some(15.0));
        assert_eq!(decoded.effective(tags::BANDWIDTH), None);
        assert_eq!(decoded.effective(tags::STABILITY), None);
    }
}
