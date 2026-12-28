use chromaturm_slice_sdk::{CodecError, SchemaTyped, TypedKey};
use lib_render_desc::{WeatherVisualPhase, WeatherVisualState};

/// Tier 3 strictly typed key publishing the live [`WeatherState`] for cross-slice queries & saves.
pub const WEATHER_STATE_KEY: TypedKey<WeatherState> = TypedKey::new("slice_acid_rain", 1);

pub(crate) const SNAPSHOT_VERSION: u32 = 2;
pub(crate) const WEATHER_STATE_ENCODED_LEN: usize = 21;
pub(crate) const SNAPSHOT_ENCODED_LEN: usize = 8 + WEATHER_STATE_ENCODED_LEN;
pub(crate) const ACID_EXPRESSION_TTL_TICKS: u32 = 2;

/// Discrete phase in Chromaturm's deterministic cyberpunk weather loop.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[repr(u8)]
pub enum WeatherPhase {
    #[default]
    Clear = 0,
    NeonDrizzle = 1,
    AcidDownpour = 2,
}

impl WeatherPhase {
    /// Converts a serialized discriminant byte into a [`WeatherPhase`].
    pub const fn from_u8(raw: u8) -> Result<Self, CodecError> {
        match raw {
            0 => Ok(Self::Clear),
            1 => Ok(Self::NeonDrizzle),
            2 => Ok(Self::AcidDownpour),
            _ => Err(CodecError::InvalidValue(
                "invalid WeatherPhase discriminant",
            )),
        }
    }

    /// Returns the next phase in the cyclic transition:
    /// `Clear` -> `NeonDrizzle` -> `AcidDownpour` -> `Clear`.
    pub const fn next(self) -> Self {
        match self {
            Self::Clear => Self::NeonDrizzle,
            Self::NeonDrizzle => Self::AcidDownpour,
            Self::AcidDownpour => Self::Clear,
        }
    }
}

impl From<WeatherPhase> for WeatherVisualPhase {
    fn from(phase: WeatherPhase) -> Self {
        match phase {
            WeatherPhase::Clear => Self::Clear,
            WeatherPhase::NeonDrizzle => Self::Drizzle,
            WeatherPhase::AcidDownpour => Self::AcidDownpour,
        }
    }
}

/// Typed weather snapshot published to the Tier 3 [`TypedStore`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WeatherState {
    pub phase: WeatherPhase,
    pub ticks_in_phase: u32,
    pub phase_duration: u32,
    pub cycle_count: u64,
    /// Normalized precipitation intensity in `[0.0, 1.0]`.
    pub intensity: f32,
}

impl From<WeatherState> for WeatherVisualState {
    fn from(state: WeatherState) -> Self {
        Self {
            phase: state.phase.into(),
            intensity: state.intensity,
            phase_tick: state.ticks_in_phase,
            phase_duration: state.phase_duration,
            cycle_count: state.cycle_count,
        }
    }
}

impl SchemaTyped for WeatherState {
    const SCHEMA_NAME: &'static str = "chromaturm:slice_acid_rain/weather_state:v1";

    fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(WEATHER_STATE_ENCODED_LEN);
        out.push(self.phase as u8);
        out.extend_from_slice(&self.ticks_in_phase.to_le_bytes());
        out.extend_from_slice(&self.phase_duration.to_le_bytes());
        out.extend_from_slice(&self.cycle_count.to_le_bytes());
        out.extend_from_slice(&self.intensity.to_le_bytes());
        out
    }

    fn decode(bytes: &[u8]) -> Result<Self, CodecError> {
        if bytes.len() < WEATHER_STATE_ENCODED_LEN {
            return Err(CodecError::UnexpectedEof);
        }
        if bytes.len() > WEATHER_STATE_ENCODED_LEN {
            return Err(CodecError::TrailingBytes);
        }

        let phase = WeatherPhase::from_u8(bytes[0])?;
        let ticks_in_phase = u32::from_le_bytes(bytes[1..5].try_into().expect("4 bytes"));
        let phase_duration = u32::from_le_bytes(bytes[5..9].try_into().expect("4 bytes"));
        let cycle_count = u64::from_le_bytes(bytes[9..17].try_into().expect("8 bytes"));
        let intensity = f32::from_le_bytes(bytes[17..21].try_into().expect("4 bytes"));

        if phase_duration == 0 {
            return Err(CodecError::InvalidValue("phase_duration must be >= 1"));
        }
        if !intensity.is_finite() || !(0.0..=1.0).contains(&intensity) {
            return Err(CodecError::InvalidValue(
                "weather intensity must be finite and within [0.0, 1.0]",
            ));
        }

        Ok(Self {
            phase,
            ticks_in_phase,
            phase_duration,
            cycle_count,
            intensity,
        })
    }
}

/// Configuration for [`AcidRainSlice`]'s deterministic weather cycle and exposure reactions.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AcidRainConfig {
    /// Initial deterministic seed for the internal xorshift64* PRNG.
    pub seed: u64,
    /// Base duration in ticks for `WeatherPhase::Clear` (clamped to `>= 1`).
    pub clear_ticks: u32,
    /// Base duration in ticks for `WeatherPhase::NeonDrizzle` (clamped to `>= 1`).
    pub drizzle_ticks: u32,
    /// Base duration in ticks for `WeatherPhase::AcidDownpour` (clamped to `>= 1`).
    pub downpour_ticks: u32,
    /// Optional deterministic extra duration variance (`0..=phase_jitter_ticks`) added per phase.
    pub phase_jitter_ticks: u32,
    /// Mood penalty magnitude applied to exposed pawns each `AcidDownpour` tick.
    pub exposed_mood_penalty: f32,
    /// Tick cadence between periodic sparks emitted by exposed electronics during `AcidDownpour`.
    pub spark_interval_ticks: u32,
}

impl Default for AcidRainConfig {
    fn default() -> Self {
        Self {
            seed: 0xAC1D_BA1E_2077_0001,
            clear_ticks: 60,
            drizzle_ticks: 30,
            downpour_ticks: 40,
            phase_jitter_ticks: 0,
            exposed_mood_penalty: 2.5,
            spark_interval_ticks: 4,
        }
    }
}
