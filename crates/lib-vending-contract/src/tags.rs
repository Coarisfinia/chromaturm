//! Compile-time typed [`lib_stat_contract::StatKey`] tags for hacking chrome.

use lib_stat_contract::{StatKey, StatTag};

/// Bonus hacking throughput granted by cyberdecks or neural-interface chrome implants.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct HackingChromeBonus;

impl StatTag for HackingChromeBonus {
    const CANONICAL_NAME: &'static str = "slice_vending:hacking_chrome_bonus";
}

/// Compile-time typed key for hacking chrome bonus (`0.0..=30.0`).
pub const HACKING_CHROME_BONUS: StatKey<HackingChromeBonus> = StatKey::new();
