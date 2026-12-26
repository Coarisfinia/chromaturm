//! Data-driven weather visual descriptors decoupled from any specific weather slice.

/// Canonical namespace identifier for shared weather visual state descriptors.
pub const WEATHER_VISUAL_KEY_NAMESPACE: &str = "chromaturm_weather_visual";

/// Canonical numeric key ID paired with [`WEATHER_VISUAL_KEY_NAMESPACE`].
pub const WEATHER_VISUAL_KEY_ID: u64 = 1;

/// Slice-agnostic atmospheric visual phase consumed by the renderer and HUD.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[repr(u8)]
pub enum WeatherVisualPhase {
    #[default]
    Clear = 0,
    Drizzle = 1,
    AcidDownpour = 2,
}

impl WeatherVisualPhase {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Clear => "Clear",
            Self::Drizzle => "Drizzle",
            Self::AcidDownpour => "AcidDownpour",
        }
    }
}

/// Slice-agnostic weather presentation snapshot supplied to the renderer and HUD.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WeatherVisualState {
    pub phase: WeatherVisualPhase,
    /// Normalized precipitation intensity in `[0.0, 1.0]`.
    pub intensity: f32,
    /// Deterministic tick counter within the current weather phase (drives procedural rain hash).
    pub phase_tick: u32,
    /// Total tick duration of the current phase (for HUD telemetry display).
    pub phase_duration: u32,
    /// Number of completed weather cycles.
    pub cycle_count: u64,
}

impl Default for WeatherVisualState {
    fn default() -> Self {
        Self {
            phase: WeatherVisualPhase::Clear,
            intensity: 0.0,
            phase_tick: 0,
            phase_duration: 1,
            cycle_count: 0,
        }
    }
}

impl WeatherVisualState {
    /// Returns normalized sky/ambient storm shift intensity in `[0.0, 1.0]`.
    pub fn storm_intensity(&self) -> f32 {
        match self.phase {
            WeatherVisualPhase::Clear => 0.0,
            WeatherVisualPhase::Drizzle => (self.intensity * 0.55).clamp(0.0, 1.0),
            WeatherVisualPhase::AcidDownpour => self.intensity.clamp(0.35, 1.0),
        }
    }

    /// Returns `true` when falling precipitation streaks should be generated.
    pub const fn is_precipitating(&self) -> bool {
        !matches!(self.phase, WeatherVisualPhase::Clear)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn storm_intensity_scales_by_phase() {
        let clear = WeatherVisualState {
            phase: WeatherVisualPhase::Clear,
            intensity: 0.9,
            ..WeatherVisualState::default()
        };
        assert_eq!(clear.storm_intensity(), 0.0);
        assert!(!clear.is_precipitating());

        let drizzle = WeatherVisualState {
            phase: WeatherVisualPhase::Drizzle,
            intensity: 0.6,
            ..WeatherVisualState::default()
        };
        assert!((drizzle.storm_intensity() - 0.33).abs() < 1e-5);
        assert!(drizzle.is_precipitating());

        let downpour = WeatherVisualState {
            phase: WeatherVisualPhase::AcidDownpour,
            intensity: 0.95,
            ..WeatherVisualState::default()
        };
        assert!((downpour.storm_intensity() - 0.95).abs() < 1e-5);
        assert!(downpour.is_precipitating());
    }
}
