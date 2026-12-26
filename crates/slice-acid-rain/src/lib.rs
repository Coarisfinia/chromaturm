//! Uniform vertical slice: `slice-acid-rain`.
//!
//! Drives a deterministic cyberpunk weather cycle (`Clear` -> `NeonDrizzle` ->
//! `AcidDownpour` -> `Clear`), publishes typed [`WeatherState`] to the Tier 3
//! [`TypedStore`] via [`WEATHER_STATE_KEY`], and tracks overhead voxel columns
//! `(x, z)` so exposed pawns and electronics react to `AcidDownpour` while
//! entities sheltered under a solid voxel roof (`y' > entity_y`) stay protected.

use std::collections::{BTreeMap, BTreeSet};

use chromaturm_slice_sdk::{
    CodecError, CoreCommand, CoreEvent, CorePrimitive, ElementRegistration, EntityId, EventTopic,
    ExpressionChangedEvent, ExpressionId, FallbackChain, ModifyNeedCmd, NeedKind, RawTypedStore,
    SchemaTyped, Slice, SliceError, Snapshot, SparkEffectEvent, TickOutput, TypedKey, TypedStore,
    Vec3,
};
use lib_render_desc::{
    MaterialDef, MaterialId, SurfacePattern, WeatherVisualPhase, WeatherVisualState,
};

/// Material palette IDs owned by `slice-acid-rain`.
pub const MAT_ACID_GREEN: MaterialId = 9;
pub const MAT_ACID_RAIN_STREAK: MaterialId = 10;

/// Returns data-driven [`MaterialDef`] descriptors owned by `slice-acid-rain`.
pub fn material_defs() -> Vec<(MaterialId, MaterialDef)> {
    vec![
        (
            MAT_ACID_GREEN,
            MaterialDef {
                albedo: [0.06, 0.95, 0.22],
                emissive_rgb: [0.08, 0.98, 0.24],
                emissive_strength: 1.95,
                roughness: 0.15,
                specular: 0.85,
                shininess: 72.0,
                pattern: SurfacePattern::AcidLiquid,
                neon_white_mix: 0.0,
            },
        ),
        (
            MAT_ACID_RAIN_STREAK,
            MaterialDef {
                albedo: [0.12, 1.0, 0.42],
                emissive_rgb: [0.12, 0.98, 0.36],
                emissive_strength: 1.85,
                roughness: 0.40,
                specular: 0.5,
                shininess: 48.0,
                pattern: SurfacePattern::AcidRainStreak,
                neon_white_mix: 0.0,
            },
        ),
    ]
}

/// Canonical element ID for the rooftop rainwater collector utility prop.
pub const ELEMENT_RAIN_COLLECTOR: &str = "slice_acid_rain:rain_collector";

/// Canonical element ID for the acid-rain puddle environmental hazard prop.
pub const ELEMENT_ACID_PUDDLE: &str = "slice_acid_rain:acid_puddle";

/// Tier 3 strictly typed key publishing the live [`WeatherState`] for cross-slice queries & saves.
pub const WEATHER_STATE_KEY: TypedKey<WeatherState> = TypedKey::new("slice_acid_rain", 1);

const SNAPSHOT_VERSION: u32 = 1;
const WEATHER_STATE_ENCODED_LEN: usize = 21;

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

/// Exposure category tracked by [`AcidRainSlice`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum EntityExposureKind {
    Pawn = 0,
    Electronic = 1,
}

impl EntityExposureKind {
    const fn from_u8(raw: u8) -> Option<Self> {
        match raw {
            0 => Some(Self::Pawn),
            1 => Some(Self::Electronic),
            _ => None,
        }
    }
}

/// Classifies an entity's canonical `element_id` into an acid-rain exposure category.
pub fn classify_element(element_id: &str) -> Option<EntityExposureKind> {
    let lower = element_id.to_ascii_lowercase();
    if lower.contains("pawn")
        || lower.contains("runner")
        || lower.contains("colonist")
        || lower.contains("tenant")
    {
        return Some(EntityExposureKind::Pawn);
    }
    if lower.contains("vender")
        || lower.contains("vending")
        || lower.contains("electronic")
        || lower.contains("dispenser")
        || lower.contains("outdoor_gear")
        || lower.contains("terminal")
        || lower.contains("server")
        || lower.contains("neon_tv")
    {
        return Some(EntityExposureKind::Electronic);
    }
    None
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

#[derive(Debug, Clone, Copy, PartialEq)]
struct TrackedEntity {
    kind: EntityExposureKind,
    position: Vec3,
}

/// Uniform vertical slice implementing Chromaturm's cyberpunk acid-rain weather system.
#[derive(Debug)]
pub struct AcidRainSlice {
    config: AcidRainConfig,
    rng_state: u64,
    weather: WeatherState,
    /// Tracked pawns and outdoor/electronic entities indexed deterministically by [`EntityId`].
    tracked_entities: BTreeMap<EntityId, TrackedEntity>,
    /// Per `(x, z)` column, sorted set of `y` coordinates occupied by solid (`material != 0`) voxels.
    solid_columns: BTreeMap<(i32, i32), BTreeSet<i32>>,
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
            tracked_entities: BTreeMap::new(),
            solid_columns: BTreeMap::new(),
        };
        let initial_duration = slice.roll_phase_duration(WeatherPhase::Clear);
        slice.weather.phase_duration = initial_duration;
        slice
    }

    /// Returns the active [`WeatherState`].
    pub const fn weather(&self) -> WeatherState {
        self.weather
    }

    /// Returns the number of tracked pawns & electronics currently monitored for rain exposure.
    pub fn tracked_entity_count(&self) -> usize {
        self.tracked_entities.len()
    }

    /// Returns the highest solid voxel `y` coordinate in column `(x, z)`, if any.
    pub fn highest_solid_y(&self, x: i32, z: i32) -> Option<i32> {
        self.solid_columns
            .get(&(x, z))
            .and_then(|ys| ys.last().copied())
    }

    /// Returns `true` if at least one solid voxel exists directly above `position` (`y' > entity_y`).
    pub fn is_sheltered(&self, position: Vec3) -> bool {
        let vx = position.x.floor() as i32;
        let vy = position.y.floor() as i32;
        let vz = position.z.floor() as i32;
        self.highest_solid_y(vx, vz).is_some_and(|top_y| top_y > vy)
    }

    fn next_u64(&mut self) -> u64 {
        // Deterministic xorshift64* generator.
        let mut x = self.rng_state;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.rng_state = x.max(1);
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn next_unit_f32(&mut self) -> f32 {
        // Upper 24 bits mapped deterministically to [0.0, 1.0].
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

    fn apply_world_event(&mut self, event: &CoreEvent) {
        match event {
            CoreEvent::EntitySpawned(spawned) => {
                if let Some(kind) = classify_element(&spawned.element_id) {
                    self.tracked_entities.insert(
                        spawned.entity,
                        TrackedEntity {
                            kind,
                            position: spawned.transform.position,
                        },
                    );
                }
            }
            CoreEvent::EntityDespawned(id) => {
                self.tracked_entities.remove(id);
            }
            CoreEvent::EntityMoved(moved) => {
                if let Some(tracked) = self.tracked_entities.get_mut(&moved.entity) {
                    tracked.position = moved.to.position;
                }
            }
            CoreEvent::VoxelChanged(changed) => {
                let col = (changed.pos.x, changed.pos.z);
                if changed.new_material != 0 {
                    self.solid_columns
                        .entry(col)
                        .or_default()
                        .insert(changed.pos.y);
                } else if let Some(ys) = self.solid_columns.get_mut(&col) {
                    ys.remove(&changed.pos.y);
                    if ys.is_empty() {
                        self.solid_columns.remove(&col);
                    }
                }
            }
            _ => {}
        }
    }
}

impl Slice for AcidRainSlice {
    fn id(&self) -> &'static str {
        "slice-acid-rain"
    }

    fn subscriptions(&self) -> &[EventTopic] {
        &[
            EventTopic::TickStarted,
            EventTopic::EntityLifecycle,
            EventTopic::EntityMoved,
            EventTopic::VoxelChanged,
        ]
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
        store: &mut dyn RawTypedStore,
    ) -> TickOutput {
        let mut out = TickOutput::new();
        let mut saw_tick_started = false;

        for event in events {
            if matches!(event, CoreEvent::TickStarted(_)) {
                saw_tick_started = true;
            } else {
                self.apply_world_event(event);
            }
        }

        if !saw_tick_started {
            return out;
        }

        // Transition phase when the prior phase's duration has elapsed.
        self.advance_phase_if_due();

        let phase_tick_index = self.weather.ticks_in_phase;

        if self.weather.phase == WeatherPhase::AcidDownpour {
            let emit_sparks_this_tick =
                phase_tick_index.is_multiple_of(self.config.spark_interval_ticks);
            let mood_delta = -self.config.exposed_mood_penalty;

            // Collect exposed entities first so PRNG calls don't borrow `self` mutably while iterating.
            let mut exposed_pawns = Vec::new();
            let mut exposed_electronics = Vec::new();
            for (&entity, &tracked) in &self.tracked_entities {
                if self.is_sheltered(tracked.position) {
                    continue;
                }
                match tracked.kind {
                    EntityExposureKind::Pawn => exposed_pawns.push(entity),
                    EntityExposureKind::Electronic => exposed_electronics.push(tracked.position),
                }
            }

            for entity in exposed_pawns {
                if mood_delta < 0.0 {
                    out.push_command(CoreCommand::ModifyNeed(ModifyNeedCmd {
                        entity,
                        need: NeedKind::Mood,
                        delta: mood_delta,
                    }));
                }
                out.push_command(CoreCommand::SetExpression(ExpressionChangedEvent {
                    entity,
                    expression: ExpressionId::Annoyed,
                }));
            }

            if emit_sparks_this_tick {
                for position in exposed_electronics {
                    let spark_intensity = 0.65 + self.next_unit_f32() * 0.35;
                    out.push_command(CoreCommand::EmitSpark(SparkEffectEvent {
                        position,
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
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&self.rng_state.to_le_bytes());
        bytes.extend_from_slice(&self.weather.encode());

        let entity_count = u32::try_from(self.tracked_entities.len())
            .map_err(|_| SliceError::new("too many tracked entities for snapshot"))?;
        bytes.extend_from_slice(&entity_count.to_le_bytes());
        for (&id, tracked) in &self.tracked_entities {
            bytes.extend_from_slice(&id.to_u64().to_le_bytes());
            bytes.push(tracked.kind as u8);
            bytes.extend_from_slice(&tracked.position.x.to_le_bytes());
            bytes.extend_from_slice(&tracked.position.y.to_le_bytes());
            bytes.extend_from_slice(&tracked.position.z.to_le_bytes());
        }

        let column_count = u32::try_from(self.solid_columns.len())
            .map_err(|_| SliceError::new("too many voxel columns for snapshot"))?;
        bytes.extend_from_slice(&column_count.to_le_bytes());
        for (&(x, z), ys) in &self.solid_columns {
            bytes.extend_from_slice(&x.to_le_bytes());
            bytes.extend_from_slice(&z.to_le_bytes());
            let y_count = u32::try_from(ys.len())
                .map_err(|_| SliceError::new("too many voxel heights in column for snapshot"))?;
            bytes.extend_from_slice(&y_count.to_le_bytes());
            for &y in ys {
                bytes.extend_from_slice(&y.to_le_bytes());
            }
        }

        Ok(Snapshot::new(SNAPSHOT_VERSION, bytes))
    }

    fn load(&mut self, snapshot: Snapshot) -> Result<(), SliceError> {
        if snapshot.schema_version != SNAPSHOT_VERSION {
            return Err(SliceError::new(format!(
                "unsupported slice-acid-rain snapshot version {}",
                snapshot.schema_version
            )));
        }

        let buf = snapshot.payload.as_slice();
        let mut cursor = 0usize;

        let read_slice = |cursor: &mut usize, len: usize| -> Result<&[u8], SliceError> {
            let end = cursor
                .checked_add(len)
                .ok_or_else(|| SliceError::new("snapshot cursor overflow"))?;
            if end > buf.len() {
                return Err(SliceError::new(
                    "truncated slice-acid-rain snapshot payload",
                ));
            }
            let slice = &buf[*cursor..end];
            *cursor = end;
            Ok(slice)
        };

        let rng_bytes = read_slice(&mut cursor, 8)?;
        let rng_state = u64::from_le_bytes(rng_bytes.try_into().expect("8 bytes")).max(1);

        let weather_bytes = read_slice(&mut cursor, WEATHER_STATE_ENCODED_LEN)?;
        let weather = WeatherState::decode(weather_bytes)
            .map_err(|err| SliceError::new(format!("corrupt weather state in snapshot: {err}")))?;

        let entity_count =
            u32::from_le_bytes(read_slice(&mut cursor, 4)?.try_into().expect("4 bytes")) as usize;
        let mut tracked_entities = BTreeMap::new();
        for _ in 0..entity_count {
            let raw_id =
                u64::from_le_bytes(read_slice(&mut cursor, 8)?.try_into().expect("8 bytes"));
            let kind_byte = read_slice(&mut cursor, 1)?[0];
            let kind = EntityExposureKind::from_u8(kind_byte)
                .ok_or_else(|| SliceError::new("invalid entity exposure kind in snapshot"))?;
            let x = f32::from_le_bytes(read_slice(&mut cursor, 4)?.try_into().expect("4 bytes"));
            let y = f32::from_le_bytes(read_slice(&mut cursor, 4)?.try_into().expect("4 bytes"));
            let z = f32::from_le_bytes(read_slice(&mut cursor, 4)?.try_into().expect("4 bytes"));
            tracked_entities.insert(
                EntityId::from_u64(raw_id),
                TrackedEntity {
                    kind,
                    position: Vec3::new(x, y, z),
                },
            );
        }

        let column_count =
            u32::from_le_bytes(read_slice(&mut cursor, 4)?.try_into().expect("4 bytes")) as usize;
        let mut solid_columns = BTreeMap::new();
        for _ in 0..column_count {
            let x = i32::from_le_bytes(read_slice(&mut cursor, 4)?.try_into().expect("4 bytes"));
            let z = i32::from_le_bytes(read_slice(&mut cursor, 4)?.try_into().expect("4 bytes"));
            let y_count =
                u32::from_le_bytes(read_slice(&mut cursor, 4)?.try_into().expect("4 bytes"))
                    as usize;
            let mut ys = BTreeSet::new();
            for _ in 0..y_count {
                let y =
                    i32::from_le_bytes(read_slice(&mut cursor, 4)?.try_into().expect("4 bytes"));
                ys.insert(y);
            }
            if !ys.is_empty() {
                solid_columns.insert((x, z), ys);
            }
        }

        if cursor != buf.len() {
            return Err(SliceError::new(
                "unexpected trailing bytes in slice-acid-rain snapshot payload",
            ));
        }

        self.rng_state = rng_state;
        self.weather = weather;
        self.tracked_entities = tracked_entities;
        self.solid_columns = solid_columns;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chromaturm_slice_sdk::{
        EntityMovedEvent, EntitySpawnedEvent, StoreError, Transform, TypedKeyHeader,
        VoxelChangedEvent, VoxelPos,
    };

    #[derive(Default)]
    struct LocalStore {
        entries: BTreeMap<(String, u64), (u64, Vec<u8>)>,
    }

    impl RawTypedStore for LocalStore {
        fn get_raw(&self, key: &TypedKeyHeader) -> Result<Option<Vec<u8>>, StoreError> {
            match self.entries.get(&(key.namespace.clone(), key.id)) {
                Some((hash, bytes)) if *hash == key.schema_hash => Ok(Some(bytes.clone())),
                Some((found, _)) => Err(StoreError::SchemaMismatch {
                    expected: key.schema_hash,
                    found: *found,
                }),
                None => Ok(None),
            }
        }

        fn set_raw(&mut self, key: &TypedKeyHeader, value: Vec<u8>) -> Result<(), StoreError> {
            if let Some((found, _)) = self.entries.get(&(key.namespace.clone(), key.id))
                && *found != key.schema_hash
            {
                return Err(StoreError::SchemaMismatch {
                    expected: key.schema_hash,
                    found: *found,
                });
            }
            self.entries
                .insert((key.namespace.clone(), key.id), (key.schema_hash, value));
            Ok(())
        }

        fn remove_raw(&mut self, key: &TypedKeyHeader) -> Result<bool, StoreError> {
            Ok(self
                .entries
                .remove(&(key.namespace.clone(), key.id))
                .is_some())
        }
    }

    #[test]
    fn weather_state_schema_typed_roundtrip_and_validation() {
        let state = WeatherState {
            phase: WeatherPhase::AcidDownpour,
            ticks_in_phase: 7,
            phase_duration: 20,
            cycle_count: 3,
            intensity: 0.92,
        };
        let encoded = state.encode();
        assert_eq!(encoded.len(), WEATHER_STATE_ENCODED_LEN);
        assert_eq!(WeatherState::decode(&encoded).unwrap(), state);

        // Truncated and trailing payloads fail deterministically.
        assert_eq!(
            WeatherState::decode(&encoded[..10]),
            Err(CodecError::UnexpectedEof)
        );
        let mut with_extra = encoded.clone();
        with_extra.push(0);
        assert_eq!(
            WeatherState::decode(&with_extra),
            Err(CodecError::TrailingBytes)
        );

        // Invalid phase discriminant rejected.
        let mut bad_phase = encoded.clone();
        bad_phase[0] = 9;
        assert!(matches!(
            WeatherState::decode(&bad_phase),
            Err(CodecError::InvalidValue(_))
        ));

        // Out-of-range intensity rejected.
        let mut bad_intensity = encoded;
        bad_intensity[17..21].copy_from_slice(&1.5_f32.to_le_bytes());
        assert!(matches!(
            WeatherState::decode(&bad_intensity),
            Err(CodecError::InvalidValue(_))
        ));
    }

    #[test]
    fn weather_cycle_transitions_deterministically_through_all_phases() {
        let cfg = AcidRainConfig {
            seed: 0xDEAD_BEEF_0001,
            clear_ticks: 2,
            drizzle_ticks: 2,
            downpour_ticks: 3,
            phase_jitter_ticks: 0,
            exposed_mood_penalty: 4.0,
            spark_interval_ticks: 2,
        };
        let mut slice_a = AcidRainSlice::new(cfg);
        let mut slice_b = AcidRainSlice::new(cfg);
        let mut store_a = LocalStore::default();
        let mut store_b = LocalStore::default();

        let expected_phases = [
            WeatherPhase::Clear,
            WeatherPhase::Clear,
            WeatherPhase::NeonDrizzle,
            WeatherPhase::NeonDrizzle,
            WeatherPhase::AcidDownpour,
            WeatherPhase::AcidDownpour,
            WeatherPhase::AcidDownpour,
            WeatherPhase::Clear,
        ];

        for (tick, &expected) in expected_phases.iter().enumerate() {
            slice_a.on_tick(
                tick as u64,
                &[CoreEvent::TickStarted(tick as u64)],
                &mut store_a,
            );
            slice_b.on_tick(
                tick as u64,
                &[CoreEvent::TickStarted(tick as u64)],
                &mut store_b,
            );

            let state_a = store_a.get(WEATHER_STATE_KEY).unwrap().unwrap();
            let state_b = store_b.get(WEATHER_STATE_KEY).unwrap().unwrap();
            assert_eq!(state_a, state_b, "identical seeds must be bit-identical");
            assert_eq!(state_a.phase, expected, "tick {tick}");
        }

        assert_eq!(slice_a.weather().cycle_count, 1);
    }

    #[test]
    fn shelter_tracking_handles_roof_placement_removal_and_movement() {
        let mut slice = AcidRainSlice::default();
        let mut store = LocalStore::default();
        let pawn = EntityId::new(0, 1);

        slice.on_tick(
            0,
            &[
                CoreEvent::TickStarted(0),
                CoreEvent::EntitySpawned(EntitySpawnedEvent {
                    entity: pawn,
                    element_id: "slice_movement:runner_pawn".into(),
                    transform: Transform::from_xyz(3.2, 0.0, -2.7),
                    mesh: None,
                }),
                // Floor at y = 0 does NOT shelter an entity at y = 0.
                CoreEvent::VoxelChanged(VoxelChangedEvent {
                    pos: VoxelPos::new(3, 0, -3),
                    old_material: 0,
                    new_material: 1,
                }),
            ],
            &mut store,
        );
        assert!(!slice.is_sheltered(Vec3::new(3.2, 0.0, -2.7)));

        // Place solid roof overhead at y = 3 -> sheltered.
        slice.on_tick(
            1,
            &[
                CoreEvent::TickStarted(1),
                CoreEvent::VoxelChanged(VoxelChangedEvent {
                    pos: VoxelPos::new(3, 3, -3),
                    old_material: 0,
                    new_material: 1,
                }),
            ],
            &mut store,
        );
        assert!(slice.is_sheltered(Vec3::new(3.2, 0.0, -2.7)));
        assert_eq!(slice.highest_solid_y(3, -3), Some(3));

        // Remove roof at y = 3 -> floor at y = 0 remains, so entity is exposed again.
        slice.on_tick(
            2,
            &[
                CoreEvent::TickStarted(2),
                CoreEvent::VoxelChanged(VoxelChangedEvent {
                    pos: VoxelPos::new(3, 3, -3),
                    old_material: 1,
                    new_material: 0,
                }),
            ],
            &mut store,
        );
        assert!(!slice.is_sheltered(Vec3::new(3.2, 0.0, -2.7)));
        assert_eq!(slice.highest_solid_y(3, -3), Some(0));

        // Move pawn and despawn.
        slice.on_tick(
            3,
            &[
                CoreEvent::TickStarted(3),
                CoreEvent::EntityMoved(EntityMovedEvent {
                    entity: pawn,
                    from: Transform::from_xyz(3.2, 0.0, -2.7),
                    to: Transform::from_xyz(10.0, 0.0, 10.0),
                }),
            ],
            &mut store,
        );
        assert_eq!(slice.tracked_entity_count(), 1);

        slice.on_tick(
            4,
            &[CoreEvent::TickStarted(4), CoreEvent::EntityDespawned(pawn)],
            &mut store,
        );
        assert_eq!(slice.tracked_entity_count(), 0);
    }

    #[test]
    fn acid_downpour_affects_exposed_entities_and_protects_sheltered_ones() {
        let cfg = AcidRainConfig {
            seed: 42,
            clear_ticks: 1,
            drizzle_ticks: 1,
            downpour_ticks: 4,
            phase_jitter_ticks: 0,
            exposed_mood_penalty: 5.0,
            spark_interval_ticks: 2,
        };
        let mut slice = AcidRainSlice::new(cfg);
        let mut store = LocalStore::default();

        let exposed_pawn = EntityId::new(1, 1);
        let sheltered_pawn = EntityId::new(2, 1);
        let exposed_vender = EntityId::new(3, 1);
        let sheltered_terminal = EntityId::new(4, 1);

        // Tick 0 (Clear): spawn entities and build overhead roofs for the two sheltered entities.
        let out0 = slice.on_tick(
            0,
            &[
                CoreEvent::TickStarted(0),
                CoreEvent::EntitySpawned(EntitySpawnedEvent {
                    entity: exposed_pawn,
                    element_id: "slice_movement:runner_pawn".into(),
                    transform: Transform::from_xyz(1.0, 0.0, 1.0),
                    mesh: None,
                }),
                CoreEvent::EntitySpawned(EntitySpawnedEvent {
                    entity: sheltered_pawn,
                    element_id: "slice_movement:runner_pawn".into(),
                    transform: Transform::from_xyz(5.0, 0.0, 5.0),
                    mesh: None,
                }),
                CoreEvent::EntitySpawned(EntitySpawnedEvent {
                    entity: exposed_vender,
                    element_id: "slice_faulty_vending:synth_noodle_vender".into(),
                    transform: Transform::from_xyz(2.0, 0.0, 1.0),
                    mesh: None,
                }),
                CoreEvent::EntitySpawned(EntitySpawnedEvent {
                    entity: sheltered_terminal,
                    element_id: "slice_cyber:electronic_terminal".into(),
                    transform: Transform::from_xyz(6.0, 0.0, 5.0),
                    mesh: None,
                }),
                CoreEvent::VoxelChanged(VoxelChangedEvent {
                    pos: VoxelPos::new(5, 3, 5),
                    old_material: 0,
                    new_material: 1,
                }),
                CoreEvent::VoxelChanged(VoxelChangedEvent {
                    pos: VoxelPos::new(6, 3, 5),
                    old_material: 0,
                    new_material: 1,
                }),
            ],
            &mut store,
        );
        assert!(out0.commands.is_empty());

        // Tick 1 (NeonDrizzle): no acid penalties yet.
        let out1 = slice.on_tick(1, &[CoreEvent::TickStarted(1)], &mut store);
        assert_eq!(slice.weather().phase, WeatherPhase::NeonDrizzle);
        assert!(out1.commands.is_empty());

        // Tick 2 (AcidDownpour tick 0): exposed pawn gets Mood -5 + Annoyed; exposed vender sparks.
        let out2 = slice.on_tick(2, &[CoreEvent::TickStarted(2)], &mut store);
        assert_eq!(slice.weather().phase, WeatherPhase::AcidDownpour);
        assert_eq!(out2.commands.len(), 3);
        assert!(matches!(
            out2.commands[0],
            CoreCommand::ModifyNeed(ModifyNeedCmd {
                entity,
                need: NeedKind::Mood,
                delta,
            }) if entity == exposed_pawn && (delta - (-5.0)).abs() < f32::EPSILON
        ));
        assert!(matches!(
            out2.commands[1],
            CoreCommand::SetExpression(ExpressionChangedEvent {
                entity,
                expression: ExpressionId::Annoyed,
            }) if entity == exposed_pawn
        ));
        assert!(matches!(
            out2.commands[2],
            CoreCommand::EmitSpark(SparkEffectEvent { position, intensity })
                if position == Vec3::new(2.0, 0.0, 1.0) && (0.65..=1.0).contains(&intensity)
        ));

        // Tick 3 (AcidDownpour tick 1): spark interval is 2, so pawn reacts but vender rests.
        let out3 = slice.on_tick(3, &[CoreEvent::TickStarted(3)], &mut store);
        assert_eq!(out3.commands.len(), 2);
        assert!(
            out3.commands
                .iter()
                .all(|cmd| !matches!(cmd, CoreCommand::EmitSpark(_)))
        );

        // Tick 4 (AcidDownpour tick 2): spark cadence triggers again.
        let out4 = slice.on_tick(4, &[CoreEvent::TickStarted(4)], &mut store);
        assert_eq!(out4.commands.len(), 3);
        assert!(matches!(out4.commands[2], CoreCommand::EmitSpark(_)));
    }

    #[test]
    fn save_and_load_roundtrip_preserves_state_and_rejects_bad_versions() {
        let cfg = AcidRainConfig {
            seed: 9001,
            clear_ticks: 2,
            drizzle_ticks: 2,
            downpour_ticks: 4,
            phase_jitter_ticks: 2,
            exposed_mood_penalty: 3.0,
            spark_interval_ticks: 2,
        };
        let mut original = AcidRainSlice::new(cfg);
        let mut store = LocalStore::default();

        original.on_tick(
            0,
            &[
                CoreEvent::TickStarted(0),
                CoreEvent::EntitySpawned(EntitySpawnedEvent {
                    entity: EntityId::new(7, 2),
                    element_id: "slice_movement:runner_pawn".into(),
                    transform: Transform::from_xyz(4.0, 1.0, 8.0),
                    mesh: None,
                }),
                CoreEvent::VoxelChanged(VoxelChangedEvent {
                    pos: VoxelPos::new(4, 5, 8),
                    old_material: 0,
                    new_material: 2,
                }),
            ],
            &mut store,
        );
        for tick in 1..5 {
            original.on_tick(tick, &[CoreEvent::TickStarted(tick)], &mut store);
        }

        let snap = original.save().expect("save succeeds");
        assert_eq!(snap.schema_version, SNAPSHOT_VERSION);

        let mut restored = AcidRainSlice::new(cfg);
        restored.load(snap.clone()).expect("load succeeds");

        assert_eq!(restored.weather(), original.weather());
        assert_eq!(
            restored.tracked_entity_count(),
            original.tracked_entity_count()
        );
        assert_eq!(
            restored.highest_solid_y(4, 8),
            original.highest_solid_y(4, 8)
        );
        assert!(restored.is_sheltered(Vec3::new(4.0, 1.0, 8.0)));

        // Stepping both slices forward produces identical outputs.
        let mut store_orig = LocalStore::default();
        let mut store_rest = LocalStore::default();
        for tick in 5..12 {
            let ev = [CoreEvent::TickStarted(tick)];
            let a = original.on_tick(tick, &ev, &mut store_orig);
            let b = restored.on_tick(tick, &ev, &mut store_rest);
            assert_eq!(a, b);
            assert_eq!(original.weather(), restored.weather());
        }

        // Unsupported version and truncated payloads fail cleanly.
        assert!(restored.load(Snapshot::new(99, vec![])).is_err());
        assert!(
            restored
                .load(Snapshot::new(SNAPSHOT_VERSION, snap.payload[..12].to_vec()))
                .is_err()
        );
    }
}
