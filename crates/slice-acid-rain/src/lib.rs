//! Uniform vertical slice: `slice-acid-rain`.
//!
//! Drives a deterministic cyberpunk weather cycle (`Clear` -> `NeonDrizzle` ->
//! `AcidDownpour` -> `Clear`), publishes typed [`WeatherState`] to the Tier 3
//! [`TypedStore`] via [`WEATHER_STATE_KEY`], and queries authoritative Core world
//! state directly through [`WorldQuery`] (`column_top_y`, `entities_with_tag`,
//! `entity_transform`) with zero shadowed voxel/entity mirrors and zero substring hacks.

use chromaturm_slice_sdk::{
    CoreCommand, CoreEvent, CorePrimitive, EXPRESSION_PRIORITY_WEATHER, ElementRegistration,
    EventTopic, ExpressionId, FallbackChain, ModifyNeedCmd, NeedKind, RawTypedStore, SchemaTyped,
    SetExpressionCmd, Slice, SliceError, Snapshot, SparkEffectEvent, TAG_ACTOR_PAWN,
    TAG_POWERED_ELECTRONIC, TickOutput, TypedStore, WorldQuery,
};

mod content;
mod sim;
mod state;

pub use content::{
    ELEMENT_ACID_PUDDLE, ELEMENT_RAIN_COLLECTOR, MAT_ACID_GREEN, MAT_ACID_RAIN_STREAK,
    material_defs,
};
pub use sim::is_sheltered;
pub use state::{AcidRainConfig, WEATHER_STATE_KEY, WeatherPhase, WeatherState};

use state::{ACID_EXPRESSION_TTL_TICKS, SNAPSHOT_ENCODED_LEN, SNAPSHOT_VERSION};

/// Uniform vertical slice implementing Chromaturm's cyberpunk acid-rain weather system.
///
/// Holds zero shadowed voxel or entity mirrors — all shelter and exposure checks
/// query the authoritative Core [`WorldQuery`] directly, so mid-game hot-mounting
/// immediately sees pre-existing roofs, pawns, and powered electronics.
#[derive(Debug)]
pub struct AcidRainSlice {
    config: AcidRainConfig,
    rng_state: u64,
    weather: WeatherState,
}

impl Default for AcidRainSlice {
    fn default() -> Self {
        Self::new(AcidRainConfig::default())
    }
}

impl AcidRainSlice {
    /// Creates a new `AcidRainSlice` initialized at the start of `WeatherPhase::Clear`.
    pub fn new(mut config: AcidRainConfig) -> Self {
        config.clear_ticks = config.clear_ticks.max(1);
        config.drizzle_ticks = config.drizzle_ticks.max(1);
        config.downpour_ticks = config.downpour_ticks.max(1);
        config.spark_interval_ticks = config.spark_interval_ticks.max(1);
        config.exposed_mood_penalty = config.exposed_mood_penalty.abs();

        let mut slice = Self {
            config,
            rng_state: config.seed.max(1),
            weather: WeatherState {
                phase: WeatherPhase::Clear,
                ticks_in_phase: 0,
                phase_duration: config.clear_ticks,
                cycle_count: 0,
                intensity: 0.0,
            },
        };
        let initial_duration = slice.roll_phase_duration(WeatherPhase::Clear);
        slice.weather.phase_duration = initial_duration;
        slice
    }

    /// Returns the active [`WeatherState`].
    pub const fn weather(&self) -> WeatherState {
        self.weather
    }

    fn next_u64(&mut self) -> u64 {
        let mut x = self.rng_state;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.rng_state = x.max(1);
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn next_unit_f32(&mut self) -> f32 {
        let bits = (self.next_u64() >> 40) as u32;
        (bits as f32) / ((1u32 << 24) - 1) as f32
    }

    fn base_duration_for(&self, phase: WeatherPhase) -> u32 {
        match phase {
            WeatherPhase::Clear => self.config.clear_ticks,
            WeatherPhase::NeonDrizzle => self.config.drizzle_ticks,
            WeatherPhase::AcidDownpour => self.config.downpour_ticks,
        }
    }

    fn roll_phase_duration(&mut self, phase: WeatherPhase) -> u32 {
        let base = self.base_duration_for(phase);
        if self.config.phase_jitter_ticks == 0 {
            return base;
        }
        let span = u64::from(self.config.phase_jitter_ticks) + 1;
        let jitter = (self.next_u64() % span) as u32;
        base.saturating_add(jitter)
    }

    fn roll_phase_intensity(&mut self, phase: WeatherPhase) -> f32 {
        match phase {
            WeatherPhase::Clear => 0.0,
            WeatherPhase::NeonDrizzle => 0.25 + self.next_unit_f32() * 0.20,
            WeatherPhase::AcidDownpour => 0.80 + self.next_unit_f32() * 0.20,
        }
    }

    fn advance_phase_if_due(&mut self) {
        if self.weather.ticks_in_phase >= self.weather.phase_duration {
            let next_phase = self.weather.phase.next();
            if self.weather.phase == WeatherPhase::AcidDownpour && next_phase == WeatherPhase::Clear
            {
                self.weather.cycle_count += 1;
            }
            self.weather.phase = next_phase;
            self.weather.ticks_in_phase = 0;
            self.weather.phase_duration = self.roll_phase_duration(next_phase);
            self.weather.intensity = self.roll_phase_intensity(next_phase);
        }
    }
}

impl Slice for AcidRainSlice {
    fn visuals(&self) -> lib_render_desc::Visuals {
        let mut out = lib_render_desc::Visuals {
            materials: crate::material_defs(),
            ..Default::default()
        };
        crate::content::visuals::register(&mut out.prefabs);
        out
    }
    fn id(&self) -> &'static str {
        "slice-acid-rain"
    }

    fn subscriptions(&self) -> &[EventTopic] {
        &[EventTopic::TickStarted]
    }

    fn registered_elements(&self) -> Vec<ElementRegistration> {
        vec![
            ElementRegistration::new(
                ELEMENT_RAIN_COLLECTOR,
                FallbackChain::builder()
                    .prefer_tag("tag:weather_utility")
                    .floor(CorePrimitive::PropStatic),
            )
            .with_tag("weather_utility")
            .with_tag("outdoor_prop"),
            ElementRegistration::new(
                ELEMENT_ACID_PUDDLE,
                FallbackChain::builder()
                    .prefer_tag("tag:hazard_decal")
                    .floor(CorePrimitive::PropStatic),
            )
            .with_tag("hazard_decal")
            .with_tag("environmental_prop"),
        ]
    }

    fn on_load(&mut self, store: &mut dyn RawTypedStore) -> Result<(), SliceError> {
        if store
            .get(WEATHER_STATE_KEY)
            .map_err(|err| SliceError::new(err.to_string()))?
            .is_none()
        {
            store
                .set(WEATHER_STATE_KEY, &self.weather)
                .map_err(|err| SliceError::new(err.to_string()))?;
        }
        Ok(())
    }

    fn on_tick(
        &mut self,
        _tick: u64,
        events: &[CoreEvent],
        query: &dyn WorldQuery,
        store: &mut dyn RawTypedStore,
    ) -> TickOutput {
        let mut out = TickOutput::new();
        if !events
            .iter()
            .any(|event| matches!(event, CoreEvent::TickStarted(_)))
        {
            return out;
        }

        self.advance_phase_if_due();

        let phase_tick_index = self.weather.ticks_in_phase;

        if self.weather.phase == WeatherPhase::AcidDownpour {
            let emit_sparks_this_tick =
                phase_tick_index.is_multiple_of(self.config.spark_interval_ticks);
            let mood_delta = -self.config.exposed_mood_penalty;

            for entity in query.entities_with_tag(TAG_ACTOR_PAWN) {
                let Some(tf) = query.entity_transform(entity) else {
                    continue;
                };
                if is_sheltered(query, tf.position) {
                    continue;
                }
                if mood_delta < 0.0 {
                    out.push_contract_command(&ModifyNeedCmd {
                        entity,
                        need: NeedKind::Mood,
                        delta: mood_delta,
                    });
                }
                out.push_command(CoreCommand::SetExpression(SetExpressionCmd::new(
                    entity,
                    ExpressionId::Annoyed,
                    EXPRESSION_PRIORITY_WEATHER,
                    ACID_EXPRESSION_TTL_TICKS,
                    self.id(),
                )));
            }

            if emit_sparks_this_tick {
                for entity in query.entities_with_tag(TAG_POWERED_ELECTRONIC) {
                    let Some(tf) = query.entity_transform(entity) else {
                        continue;
                    };
                    if is_sheltered(query, tf.position) {
                        continue;
                    }
                    let spark_intensity = 0.65 + self.next_unit_f32() * 0.35;
                    out.push_command(CoreCommand::EmitSpark(SparkEffectEvent {
                        position: tf.position,
                        intensity: spark_intensity,
                    }));
                }
            }
        }

        self.weather.ticks_in_phase += 1;
        let _ = store.set(WEATHER_STATE_KEY, &self.weather);

        out
    }

    fn save(&self) -> Result<Snapshot, SliceError> {
        let mut bytes = Vec::with_capacity(SNAPSHOT_ENCODED_LEN);
        bytes.extend_from_slice(&self.rng_state.to_le_bytes());
        bytes.extend_from_slice(&self.weather.encode());
        Ok(Snapshot::new(SNAPSHOT_VERSION, bytes))
    }

    fn load(&mut self, snapshot: Snapshot) -> Result<(), SliceError> {
        if snapshot.schema_version != SNAPSHOT_VERSION {
            return Err(SliceError::new(format!(
                "unsupported slice-acid-rain snapshot version {}",
                snapshot.schema_version
            )));
        }
        if snapshot.payload.len() != SNAPSHOT_ENCODED_LEN {
            return Err(SliceError::new(
                "corrupt slice-acid-rain snapshot payload length",
            ));
        }

        let rng_state =
            u64::from_le_bytes(snapshot.payload[0..8].try_into().expect("8 bytes")).max(1);
        let weather = WeatherState::decode(&snapshot.payload[8..SNAPSHOT_ENCODED_LEN])
            .map_err(|err| SliceError::new(format!("corrupt weather state in snapshot: {err}")))?;

        self.rng_state = rng_state;
        self.weather = weather;
        Ok(())
    }
}

#[cfg(test)]
#[path = "acid_rain_tests.rs"]
mod tests;
