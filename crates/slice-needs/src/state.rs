use chromaturm_slice_sdk::{CodecError, EntityId, ExpressionId, NeedKind, SchemaTyped, TypedKey};

/// Tier 3 shared telemetry key storing the average mood across active colonists.
pub const AVERAGE_MOOD_KEY: TypedKey<f32> = TypedKey::new("slice_needs", 1);

/// Returns the Tier 3 read-only [`TypedKey`] publishing `entity`'s authoritative [`NeedsProfile`].
///
/// Live generational [`EntityId`]s have `generation >= 1` in the upper 32 bits, so
/// `entity.to_u64()` never collides with low reserved summary keys like `AVERAGE_MOOD_KEY` (`id = 1`).
pub const fn entity_needs_key(entity: EntityId) -> TypedKey<NeedsProfile> {
    TypedKey::new("slice_needs", entity.to_u64())
}

pub(crate) const SNAPSHOT_VERSION: u32 = 2;
pub(crate) const PROFILE_ENCODED_LEN: usize = 17; // 4 * f32 (16) + ExpressionId u8 (1)

/// Tier 2 slice-owned needs state for one colonist.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NeedsProfile {
    pub hunger: f32,
    pub sleep: f32,
    pub entertainment: f32,
    pub mood: f32,
    pub last_expression: ExpressionId,
}

impl Default for NeedsProfile {
    fn default() -> Self {
        Self {
            hunger: 100.0,
            sleep: 100.0,
            entertainment: 100.0,
            mood: 100.0,
            last_expression: ExpressionId::Neutral,
        }
    }
}

impl NeedsProfile {
    /// Derives the baseline colonist expression from current mood and fatigue.
    pub fn derived_expression(&self) -> ExpressionId {
        if self.mood < 50.0 {
            ExpressionId::Annoyed
        } else if self.sleep < 30.0 {
            ExpressionId::Exhausted
        } else if self.mood >= 85.0 {
            ExpressionId::Happy
        } else {
            ExpressionId::Neutral
        }
    }

    /// Applies `delta` to `need`, clamping to `[0.0, 100.0]` and returning the new value.
    pub fn apply_delta(&mut self, need: NeedKind, delta: f32) -> f32 {
        let slot = match need {
            NeedKind::Hunger => &mut self.hunger,
            NeedKind::Sleep => &mut self.sleep,
            NeedKind::Entertainment => &mut self.entertainment,
            NeedKind::Mood => &mut self.mood,
            _ => return 100.0,
        };
        *slot = (*slot + delta).clamp(0.0, 100.0);
        *slot
    }
}

impl SchemaTyped for NeedsProfile {
    const SCHEMA_NAME: &'static str = "chromaturm:slice_needs/needs_profile:v1";

    fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(PROFILE_ENCODED_LEN);
        out.extend_from_slice(&self.hunger.to_le_bytes());
        out.extend_from_slice(&self.sleep.to_le_bytes());
        out.extend_from_slice(&self.entertainment.to_le_bytes());
        out.extend_from_slice(&self.mood.to_le_bytes());
        out.push(self.last_expression as u8);
        out
    }

    fn decode(bytes: &[u8]) -> Result<Self, CodecError> {
        if bytes.len() < PROFILE_ENCODED_LEN {
            return Err(CodecError::UnexpectedEof);
        }
        if bytes.len() > PROFILE_ENCODED_LEN {
            return Err(CodecError::TrailingBytes);
        }
        let hunger = f32::from_le_bytes(bytes[0..4].try_into().expect("4 bytes"));
        let sleep = f32::from_le_bytes(bytes[4..8].try_into().expect("4 bytes"));
        let entertainment = f32::from_le_bytes(bytes[8..12].try_into().expect("4 bytes"));
        let mood = f32::from_le_bytes(bytes[12..16].try_into().expect("4 bytes"));
        let last_expression = ExpressionId::from_u8(bytes[16])?;
        Ok(Self {
            hunger,
            sleep,
            entertainment,
            mood,
            last_expression,
        })
    }
}
