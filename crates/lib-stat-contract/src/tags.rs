//! Shared zero-sized stat tag types and [`StatKey`] constants for cross-slice interop.
//!
//! Note: `lib-stat-contract` attaches zero simulation semantics or categories to these tags;
//! slices remain free to register, ignore, or define their own tags via [`define_stat_tag!`].

use crate::define_stat_tag;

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
