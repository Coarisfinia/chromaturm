pub use chromaturm_slice_sdk::weather::*;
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
