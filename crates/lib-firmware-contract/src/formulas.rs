//! Pure deterministic probability, firewall, patching, and overclocking formulas.

use lib_stat_contract::StatTableSnapshot;
use lib_stat_contract::tags::BANDWIDTH;

/// Default baseline `Bandwidth` when a pawn has no stat snapshot yet.
pub const DEFAULT_BANDWIDTH: f32 = 15.0;

/// Minimum `Bandwidth` required to attempt live Netrunner firmware patching.
pub const MIN_PATCH_BANDWIDTH: f32 = 8.0;

/// Minimum `Bandwidth` required to safely apply a friendly chrome overclock.
pub const MIN_OVERCLOCK_BANDWIDTH: f32 = 12.0;

/// Maximum local wireless distance (in tiles) for live patching or overclocking.
pub const MAX_NETRUNNER_LINK_RANGE: f32 = 8.0;

/// Secondary wireless repeater radius (in tiles) for infected pawns carrying severe strains.
pub const REPEATER_RADIUS_TILES: f32 = 2.5;

/// Secondary wireless repeater signal strength (`0..=100`).
pub const REPEATER_SIGNAL_STRENGTH: u8 = 45;

/// Reads a pawn's effective `Bandwidth` from `snap`, falling back to [`DEFAULT_BANDWIDTH`].
pub fn effective_bandwidth(snap: Option<&StatTableSnapshot>) -> f32 {
    snap.and_then(|s| s.effective(BANDWIDTH))
        .unwrap_or(DEFAULT_BANDWIDTH)
        .max(0.0)
}

/// Computes a pawn's deterministic firewall resistance score (`0..=95`) from `Bandwidth`.
///
/// - `Bandwidth = 0` -> `0%`
/// - `Bandwidth = 15` (baseline) -> `45%`
/// - `Bandwidth = 25` (skilled Netrunner) -> `75%`
/// - `Bandwidth >= 32` -> `95%` cap
pub fn compute_firewall_resistance(bandwidth: f32) -> u8 {
    let raw = (bandwidth.max(0.0) * 3.0).round();
    raw.clamp(0.0, 95.0) as u8
}

/// Computes per-tick wireless contagion probability (`0..=100%`) given emitter signal strength,
/// distance, wireless radius, and target `Bandwidth`.
pub fn compute_infection_chance_pct(
    signal_strength: u8,
    distance: f32,
    radius_tiles: f32,
    target_bandwidth: f32,
) -> u8 {
    if signal_strength == 0 || radius_tiles <= f32::EPSILON || distance > radius_tiles {
        return 0;
    }
    let proximity = (1.0 - (distance.max(0.0) / radius_tiles) * 0.5).clamp(0.25, 1.0);
    let effective_signal = f32::from(signal_strength.min(100)) * proximity;
    let firewall = f32::from(compute_firewall_resistance(target_bandwidth));
    // Strong signals still retain a small tail risk unless firewall completely overwhelms them.
    let net = effective_signal - firewall * 0.85;
    if net <= 0.0 {
        0
    } else {
        net.round().clamp(1.0, 100.0) as u8
    }
}

/// Computes deterministic live patch success chance (`0..=100%`) scaled by Netrunner `Bandwidth`.
pub fn compute_patch_success_pct(netrunner_bandwidth: f32, severity: u8) -> u8 {
    if netrunner_bandwidth < MIN_PATCH_BANDWIDTH {
        return 0;
    }
    let base = 45.0 + (netrunner_bandwidth - MIN_PATCH_BANDWIDTH) * 5.0;
    let penalty = f32::from(severity.min(5)) * 4.0;
    (base - penalty).round().clamp(25.0, 100.0) as u8
}

/// Computes temporary post-patch strain immunity duration in ticks scaled by Netrunner `Bandwidth`.
pub fn compute_patch_immunity_ticks(netrunner_bandwidth: f32) -> u64 {
    let extra = (netrunner_bandwidth.max(0.0) * 4.0).round() as u64;
    60_u64.saturating_add(extra).min(240)
}

/// Computed friendly chrome overclock parameters (`+Tempo` boost at `-Stability` cost).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OverclockProfile {
    pub tempo_bonus: f32,
    pub stability_cost: f32,
    pub default_duration_ticks: u32,
}

/// Derives friendly chrome overclock output from the Netrunner's `Bandwidth`.
pub fn compute_overclock_profile(netrunner_bandwidth: f32) -> OverclockProfile {
    let bw = netrunner_bandwidth.max(MIN_OVERCLOCK_BANDWIDTH);
    let tier = ((bw - MIN_OVERCLOCK_BANDWIDTH) / 6.0).clamp(0.0, 3.0);
    let tempo_bonus = (4.0 + tier * 1.5).clamp(4.0, 8.5);
    let stability_cost = (2.5 + tier * 0.5).clamp(2.5, 4.0);
    let default_duration_ticks = (40.0 + tier * 15.0).round() as u32;
    OverclockProfile {
        tempo_bonus,
        stability_cost,
        default_duration_ticks,
    }
}
