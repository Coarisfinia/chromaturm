use core::fmt;
use core::hash::{Hash, Hasher};
use core::marker::PhantomData;

use chromaturm_slice_sdk::{CodecError, EntityId, TypedKey, fnv1a_64_str};

use crate::anatomy::BodyPartId;
use crate::codec::{
    ByteReader, write_f32, write_opt_f32, write_opt_stat_id, write_stat_id, write_str,
};
use crate::{
    MAX_DOC_TEXT_LEN, MAX_IDENTIFIER_LEN, MAX_STAT_INFLUENCES, MAX_STAT_TAGS, PAWN_STATS_NAMESPACE,
    StatTableSnapshot,
};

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
    /// Optional parent [`StatId`] for hierarchical anatomy/organ/cyberware attachment topology.
    pub parent_stat_id: Option<StatId>,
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
            parent_stat_id: None,
            description: String::new(),
            influences: Vec::new(),
        }
    }

    /// Constructs a strongly typed durability HP [`StatDefinition`] for a [`BodyPartId`],
    /// automatically wiring its canonical name, display name, `0..=max_hp` bounds, and parent
    /// topology [`StatId`].
    pub fn for_body_part(part: BodyPartId, owner_slice: impl Into<String>) -> Self {
        let max_hp = part.max_hp();
        Self {
            stat_id: part.stat_id(),
            canonical_name: part.canonical_name().to_string(),
            display_name: part.display_name().to_string(),
            min_value: 0.0,
            max_value: max_hp,
            default_value: max_hp,
            decay_per_tick: 0.0,
            low_threshold: None,
            critical_threshold: None,
            high_threshold: None,
            owner_slice: owner_slice.into(),
            tags: vec!["anatomy".into(), part.kind().tag_label().into()],
            parent_stat_id: part.parent_stat_id(),
            description: String::new(),
            influences: Vec::new(),
        }
    }

    /// Attaches an optional parent [`StatId`] (e.g., attaching an optical augment to
    /// [`crate::anatomy::tags::HOLO_FACEPLATE`] or a bionic hand to [`crate::anatomy::tags::LEFT_ARM`]).
    pub const fn with_parent_stat(mut self, parent_stat_id: Option<StatId>) -> Self {
        self.parent_stat_id = parent_stat_id;
        self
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
        if self.parent_stat_id.is_some_and(|p| p.as_u64() == 0) {
            return Err(CodecError::InvalidValue(
                "StatDefinition parent_stat_id must be non-zero when set",
            ));
        }
        if self.parent_stat_id == Some(self.stat_id) {
            return Err(CodecError::InvalidValue(
                "StatDefinition parent_stat_id must not equal stat_id",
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
        write_opt_stat_id(out, self.parent_stat_id);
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
        let parent_stat_id = reader.read_opt_stat_id()?;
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
            parent_stat_id,
            description,
            influences,
        };
        def.validate()?;
        Ok(def)
    }
}
