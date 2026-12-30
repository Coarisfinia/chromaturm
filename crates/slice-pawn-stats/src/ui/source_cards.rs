//! Unified `CONDITIONS & AUGMENTS` source-card projection for `slice-pawn-stats`.

use std::collections::{BTreeMap, BTreeSet};

use lib_stat_contract::{StatDefinition, StatId};
use lib_ui_contract::{UiAccordionDetail, UiChip, UiModifierDoc, UiNode, UiSourceCardKind, UiTone};

use super::{
    format_modifier_label, is_anatomy_stat, is_equipment_or_flag_stat, is_status_timer_stat,
    item_id_for_source_stat,
};
use crate::{StatInstance, StatModifier};

struct ActiveModRef<'a> {
    target_stat_name: &'a str,
    target_def: &'a StatDefinition,
    modifier: &'a StatModifier,
}

pub(super) fn build_source_cards(
    definitions: &BTreeMap<StatId, StatDefinition>,
    table: &BTreeMap<StatId, StatInstance>,
) -> Vec<UiNode> {
    let mut all_mods: Vec<ActiveModRef<'_>> = Vec::new();
    for (stat_id, inst) in table {
        let Some(def) = definitions.get(stat_id) else {
            continue;
        };
        for modifier in inst.modifiers.values() {
            all_mods.push(ActiveModRef {
                target_stat_name: &def.display_name,
                target_def: def,
                modifier,
            });
        }
    }
    all_mods.sort_by(|a, b| {
        a.modifier
            .owner_slice
            .cmp(&b.modifier.owner_slice)
            .then_with(|| a.target_stat_name.cmp(b.target_stat_name))
            .then_with(|| a.modifier.modifier_id.cmp(&b.modifier.modifier_id))
    });

    let mut claimed_slices: BTreeSet<&str> = BTreeSet::new();
    // Slices that own anatomy body-part stats project their own vertical ANATOMY panel,
    // so their aggregate body-integrity modifiers stay inside unfolded stat accordions rather
    // than duplicating as standalone CONDITIONS & AUGMENTS cards.
    for def in definitions.values() {
        if is_anatomy_stat(def) {
            claimed_slices.insert(def.owner_slice.as_str());
        }
    }
    let mut cards: Vec<UiNode> = Vec::new();

    // A. Active timed status/stimulant stats (e.g., Caffeinated from slice-coffee).
    let mut status_stats: Vec<(&StatDefinition, &StatInstance)> = definitions
        .iter()
        .filter(|(_, def)| is_status_timer_stat(def))
        .filter_map(|(id, def)| {
            let inst = table.get(id)?;
            (inst.effective_value(def) > def.min_value + f32::EPSILON).then_some((def, inst))
        })
        .collect();
    status_stats.sort_by(|(a, _), (b, _)| a.display_name.cmp(&b.display_name));

    for (def, inst) in status_stats {
        claimed_slices.insert(def.owner_slice.as_str());
        let owned_mods: Vec<&ActiveModRef<'_>> = all_mods
            .iter()
            .filter(|m| m.modifier.owner_slice == def.owner_slice)
            .collect();
        let eff_val = inst.effective_value(def);
        let remaining_ticks = owned_mods
            .iter()
            .filter_map(|m| m.modifier.remaining_ticks)
            .max()
            .unwrap_or_else(|| {
                if def.decay_per_tick > f32::EPSILON {
                    (eff_val / def.decay_per_tick).ceil() as u32
                } else {
                    0
                }
            });
        let max_ticks = remaining_ticks.max(20);
        let chips = build_modifier_chips(&owned_mods);
        let detail = UiAccordionDetail {
            summary: if def.description.is_empty() {
                format!("Active timed condition from {}.", def.owner_slice)
            } else {
                def.description.clone()
            },
            math_line: format!(
                "Remaining: {remaining_ticks}t  |  Level {:.0}/{:.0}",
                eff_val, def.max_value
            ),
            ceiling_line: format!(
                "Source: {}  |  Drift {:+.1}/t",
                def.owner_slice, -def.decay_per_tick
            ),
            modifiers: build_card_modifier_docs(&owned_mods),
            influences: if def.influences.is_empty() {
                vec![format!("Applied by `{}`", def.owner_slice)]
            } else {
                def.influences.clone()
            },
        };

        cards.push(UiNode::SourceCard {
            item_id: item_id_for_source_stat(def),
            title: def.display_name.clone(),
            source_slice: def.owner_slice.clone(),
            accent_tag: UiTone::Amber,
            kind: UiSourceCardKind::TimedCondition {
                remaining_ticks,
                max_ticks,
            },
            chips,
            detail: Some(detail),
        });
    }

    // B. Active physical equipment / augment stats (e.g., Nanomesh Active 0..=30 HP).
    let mut equip_stats: Vec<(&StatDefinition, &StatInstance)> = definitions
        .iter()
        .filter(|(_, def)| is_equipment_or_flag_stat(def))
        .filter_map(|(id, def)| {
            let inst = table.get(id)?;
            (inst.effective_value(def) > def.min_value + f32::EPSILON).then_some((def, inst))
        })
        .collect();
    equip_stats.sort_by(|(a, _), (b, _)| a.display_name.cmp(&b.display_name));

    for (def, inst) in equip_stats {
        claimed_slices.insert(def.owner_slice.as_str());
        let owned_mods: Vec<&ActiveModRef<'_>> = all_mods
            .iter()
            .filter(|m| m.modifier.owner_slice == def.owner_slice)
            .collect();
        let mut chips = build_modifier_chips(&owned_mods);
        chips.extend(extract_passive_rate_chips(def, definitions));

        let eff_val = inst.effective_value(def);
        let eff_max = inst.effective_max(def);
        let has_durability = eff_max > 1.0 + f32::EPSILON;
        let is_damaged = has_durability && eff_val < eff_max - f32::EPSILON;
        let damaged_hp = is_damaged.then_some((eff_val, eff_max));

        let math_line = if has_durability {
            if is_damaged {
                format!(
                    "Durability: {eff_val:.0} / {eff_max:.0} HP (DAMAGED)  |  {}",
                    def.owner_slice
                )
            } else {
                format!(
                    "Durability: {eff_val:.0} / {eff_max:.0} HP (INTACT)  |  {}",
                    def.owner_slice
                )
            }
        } else {
            format!("Passive Augment  |  Source: {}", def.owner_slice)
        };

        let detail = UiAccordionDetail {
            summary: if def.description.is_empty() {
                format!("Passive augment provided by {}.", def.owner_slice)
            } else {
                def.description.clone()
            },
            math_line,
            ceiling_line: if has_durability {
                "Online while durability HP > 0".into()
            } else {
                "Always-on while active (no duration decay)".into()
            },
            modifiers: build_card_modifier_docs(&owned_mods),
            influences: if def.influences.is_empty() {
                vec![format!("Registered by `{}`", def.owner_slice)]
            } else {
                def.influences.clone()
            },
        };

        cards.push(UiNode::SourceCard {
            item_id: item_id_for_source_stat(def),
            title: def.display_name.clone(),
            source_slice: def.owner_slice.clone(),
            accent_tag: if is_damaged {
                UiTone::Amber
            } else {
                UiTone::Cyan
            },
            kind: UiSourceCardKind::PassiveAugment {
                badge: "AUGMENT".into(),
                damaged_hp,
            },
            chips,
            detail: Some(detail),
        });
    }

    // C. Standalone modifier groups (e.g., Synaptic Overclock).
    let mut standalone: BTreeMap<(&str, &str), Vec<&ActiveModRef<'_>>> = BTreeMap::new();
    for m in &all_mods {
        if !claimed_slices.contains(m.modifier.owner_slice.as_str()) {
            standalone
                .entry((
                    m.modifier.owner_slice.as_str(),
                    m.modifier.modifier_id.as_str(),
                ))
                .or_default()
                .push(m);
        }
    }

    for ((owner_slice, modifier_id), group) in standalone {
        let title = format_modifier_label(modifier_id);
        let has_overclock = group.iter().any(|m| m.modifier.max_delta > f32::EPSILON);
        let max_rem = group
            .iter()
            .filter_map(|m| m.modifier.remaining_ticks)
            .max();
        let accent_tag = if has_overclock {
            UiTone::Magenta
        } else if max_rem.is_some() {
            UiTone::Amber
        } else {
            UiTone::Cyan
        };
        let kind = if let Some(remaining_ticks) = max_rem {
            UiSourceCardKind::TimedCondition {
                remaining_ticks,
                max_ticks: remaining_ticks.max(20),
            }
        } else if has_overclock {
            UiSourceCardKind::PassiveAugment {
                badge: "30+ OVERCLOCK".into(),
                damaged_hp: None,
            }
        } else {
            UiSourceCardKind::PassiveAugment {
                badge: "MODIFIER".into(),
                damaged_hp: None,
            }
        };

        let chips = build_modifier_chips(&group);
        let mut influences: Vec<String> = Vec::new();
        for m in &group {
            for line in &m.target_def.influences {
                if !influences.contains(line) {
                    influences.push(line.clone());
                }
            }
        }
        if influences.is_empty() {
            influences.push(format!("Applied by `{owner_slice}`"));
        }

        let ceiling_line = if has_overclock {
            let max_sum: f32 = group.iter().map(|m| m.modifier.max_delta).sum();
            format!("Raises stat ceiling by {max_sum:+.1} (30+ ACTIVE)")
        } else if let Some(rem) = max_rem {
            format!("Expires in {rem}t")
        } else {
            format!("Source: {owner_slice}")
        };

        let detail = UiAccordionDetail {
            summary: if has_overclock {
                format!("Late-game ceiling-raising overclock applied by {owner_slice}.")
            } else {
                format!("Active stat modifier applied by {owner_slice}.")
            },
            math_line: format!("Source: {owner_slice}"),
            ceiling_line,
            modifiers: build_card_modifier_docs(&group),
            influences,
        };

        cards.push(UiNode::SourceCard {
            item_id: format!("source:{owner_slice}:{modifier_id}"),
            title,
            source_slice: owner_slice.to_string(),
            accent_tag,
            kind,
            chips,
            detail: Some(detail),
        });
    }

    cards
}

fn build_modifier_chips(mods: &[&ActiveModRef<'_>]) -> Vec<UiChip> {
    let mut chips = Vec::new();
    for m in mods {
        if m.modifier.flat_delta.abs() > f32::EPSILON {
            let tone = if m.modifier.flat_delta > 0.0 {
                UiTone::Green
            } else {
                UiTone::Danger
            };
            chips.push(UiChip::new(
                format!(
                    "{} {}",
                    format_signed(m.modifier.flat_delta),
                    m.target_stat_name
                ),
                tone,
            ));
        }
        if m.modifier.max_delta.abs() > f32::EPSILON {
            chips.push(UiChip::new(
                format!("{} Ceiling", format_signed(m.modifier.max_delta)),
                UiTone::Magenta,
            ));
        }
    }
    chips
}

fn build_card_modifier_docs(mods: &[&ActiveModRef<'_>]) -> Vec<UiModifierDoc> {
    mods.iter()
        .map(|m| UiModifierDoc {
            label: format!(
                "{} · {}",
                m.target_stat_name,
                format_modifier_label(&m.modifier.modifier_id)
            ),
            flat_delta: m.modifier.flat_delta,
            max_delta: m.modifier.max_delta,
            remaining_ticks: m.modifier.remaining_ticks,
            source_slice: m.modifier.owner_slice.clone(),
        })
        .collect()
}

/// Extracts compact passive per-tick chips (e.g., `+2.5/t Health`) from sibling stats owned by the
/// same slice when declared in `def.influences`.
fn extract_passive_rate_chips(
    def: &StatDefinition,
    definitions: &BTreeMap<StatId, StatDefinition>,
) -> Vec<UiChip> {
    let mut chips = Vec::new();
    for sibling in definitions.values() {
        if sibling.stat_id == def.stat_id || sibling.owner_slice != def.owner_slice {
            continue;
        }
        let target_needle = format!("{}/tick", sibling.display_name);
        for line in &def.influences {
            if let Some(idx) = line.find(&target_needle) {
                let prefix = line[..idx].trim_end();
                if let Some(rate_token) = prefix.split_whitespace().last()
                    && (rate_token.starts_with('+') || rate_token.starts_with('-'))
                {
                    let tone = if rate_token.starts_with('+') {
                        UiTone::Cyan
                    } else {
                        UiTone::Danger
                    };
                    chips.push(UiChip::new(
                        format!("{rate_token}/t {}", sibling.display_name),
                        tone,
                    ));
                    break;
                }
            }
        }
    }
    chips
}

fn format_signed(val: f32) -> String {
    if (val - val.round()).abs() < 0.05 {
        format!("{val:+.0}")
    } else {
        format!("{val:+.1}")
    }
}
