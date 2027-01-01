//! Stateless vertical UI projection for `slice-pawn-stats`.
//!
//! Pure projection functions with zero cached stat state: projects authoritative
//! `StatDefinition`s + live per-pawn `StatInstance`s directly into `lib-ui-contract`'s
//! Approach B [`UiPanel`] with inline click-to-unfold [`UiAccordionDetail`] payloads and
//! unified `CONDITIONS & AUGMENTS` [`UiNode::SourceCard`]s for `slice-ui-base` to dock
//! and `core-shell` to render.

mod source_cards;

use std::collections::BTreeMap;

use chromaturm_slice_sdk::EntityId;
use lib_stat_contract::tags::{BANDWIDTH, STABILITY, TEMPO};
use lib_stat_contract::{StatDefinition, StatId};
use lib_ui_contract::{
    RegisterUiPanelCmd, UiAccordionDetail, UiDock, UiModifierDoc, UiNode, UiPanel, UiTone,
};

use crate::StatInstance;

pub const PAWN_STATS_PANEL_ID: &str = "pawn-stats";
pub const PAWN_STATS_OWNER_SLICE: &str = "slice-pawn-stats";

/// Returns the deterministic click-to-unfold accordion item ID for a stat row.
pub fn item_id_for_stat(def: &StatDefinition) -> String {
    format!("stat:{}", def.canonical_name)
}

/// Returns the deterministic click-to-unfold accordion item ID for a condition/augment source card.
pub fn item_id_for_source_stat(def: &StatDefinition) -> String {
    format!("source:{}", def.canonical_name)
}

/// Returns `true` when `def` is a physical equipment/augment durability stat (e.g., `Nanomesh Active`
/// with `0..=30` HP) or binary `0..=1` flag stat. Equipment/augment stats render as unified
/// `CONDITIONS & AUGMENTS` cards (hiding the HP bar at full HP and showing it when damaged).
pub fn is_equipment_or_flag_stat(def: &StatDefinition) -> bool {
    let is_flag =
        (def.min_value - 0.0).abs() <= f32::EPSILON && (def.max_value - 1.0).abs() <= f32::EPSILON;
    let is_equipment = def
        .tags
        .iter()
        .any(|t| t == "cyberware" || t == "equipment" || t == "augment");
    is_flag || is_equipment
}

/// Returns `true` when `def` is a decaying status/stimulant timer stat (e.g., `Caffeinated`).
/// Status-timer stats render as unified timed condition cards rather than duplicate vital bars.
pub fn is_status_timer_stat(def: &StatDefinition) -> bool {
    def.tags
        .iter()
        .any(|t| t == "stimulant" || t == "condition" || t == "status")
}

/// Returns `true` when `def` is a hierarchical anatomy body-part/organ durability stat owned
/// vertically by `slice-anatomy` (which projects its own collapsed `ANATOMY` panel).
pub fn is_anatomy_stat(def: &StatDefinition) -> bool {
    def.tags.iter().any(|t| t == "anatomy")
}

/// Pure stateless projection of a focused pawn's live stats & active conditions/augments into a
/// [`RegisterUiPanelCmd`] carrying the docked [`UiPanel`] and inline [`UiAccordionDetail`]s.
pub fn project_pawn_stats_panel(
    _pawn: EntityId,
    definitions: &BTreeMap<StatId, StatDefinition>,
    table: &BTreeMap<StatId, StatInstance>,
) -> RegisterUiPanelCmd {
    let mut nodes = Vec::new();

    // 1. Core 3-Stat Baseline Triangle (Bandwidth, Tempo, Stability on 0-30, highlighting 30+).
    let baseline_order = [
        (BANDWIDTH.id(), UiTone::Cyan),
        (TEMPO.id(), UiTone::Amber),
        (STABILITY.id(), UiTone::Green),
    ];
    let mut baseline_present = false;
    for &(stat_id, default_tone) in &baseline_order {
        let Some(def) = definitions.get(&stat_id) else {
            continue;
        };
        let Some(inst) = table.get(&stat_id) else {
            continue;
        };
        if !baseline_present {
            nodes.push(UiNode::SectionHeader(
                lib_i18n_contract::LocalizedText::key("pawn-stats.core").wire(),
            ));
            baseline_present = true;
        }
        nodes.push(build_stat_row(def, inst, default_tone));
    }

    // 2. Vitals & Needs (excludes baseline, equipment/flag, status-timer, and anatomy stats).
    let baseline_ids = [BANDWIDTH.id(), TEMPO.id(), STABILITY.id()];
    let mut vital_stats: Vec<(&StatDefinition, &StatInstance)> = definitions
        .iter()
        .filter(|(id, def)| {
            !baseline_ids.contains(id)
                && !is_equipment_or_flag_stat(def)
                && !is_status_timer_stat(def)
                && !is_anatomy_stat(def)
        })
        .filter_map(|(id, def)| table.get(id).map(|inst| (def, inst)))
        .collect();
    vital_stats.sort_by(|(a, _), (b, _)| {
        a.display_name
            .cmp(&b.display_name)
            .then_with(|| a.canonical_name.cmp(&b.canonical_name))
    });

    if !vital_stats.is_empty() {
        nodes.push(UiNode::SectionHeader(
            lib_i18n_contract::LocalizedText::key("pawn-stats.vitals").wire(),
        ));
        for (def, inst) in vital_stats {
            let default_tone = if def.tags.iter().any(|t| t == "vital") {
                UiTone::Green
            } else {
                UiTone::Cyan
            };
            nodes.push(build_stat_row(def, inst, default_tone));
        }
    }

    // 3. Unified `CONDITIONS & AUGMENTS` Source Cards.
    let cards = source_cards::build_source_cards(definitions, table);
    if !cards.is_empty() {
        nodes.push(UiNode::SectionHeader(
            lib_i18n_contract::LocalizedText::key("pawn-stats.conditions").wire(),
        ));
        nodes.extend(cards);
    }

    let panel = UiPanel {
        panel_id: PAWN_STATS_PANEL_ID.into(),
        owner_slice: PAWN_STATS_OWNER_SLICE.into(),
        title: lib_i18n_contract::LocalizedText::key("pawn-stats.title").wire(),
        dock: UiDock::Right,
        order: 10,
        nodes,
    };

    RegisterUiPanelCmd::new(panel)
}

fn build_stat_row(def: &StatDefinition, inst: &StatInstance, default_tone: UiTone) -> UiNode {
    let eff_max = inst.effective_max(def);
    let eff_val = inst.effective_value(def);
    let net_delta: f32 = inst.modifiers.values().map(|m| m.flat_delta).sum();
    let tone = stat_accent_tone(def, eff_val, eff_max, default_tone);

    UiNode::StatRow {
        item_id: item_id_for_stat(def),
        stat_id: def.stat_id.as_u64(),
        label: def.display_name.clone(),
        value: eff_val,
        net_delta,
        min: def.min_value,
        base_max: def.max_value,
        effective_max: eff_max,
        accent_tag: tone,
        detail: Some(build_stat_detail(def, inst)),
    }
}

fn stat_accent_tone(def: &StatDefinition, eff_val: f32, eff_max: f32, default: UiTone) -> UiTone {
    if eff_max > def.max_value + f32::EPSILON {
        UiTone::Magenta
    } else if def
        .critical_threshold
        .is_some_and(|crit| eff_val <= crit + f32::EPSILON)
        || def
            .low_threshold
            .is_some_and(|low| eff_val <= low + f32::EPSILON)
    {
        UiTone::Danger
    } else {
        default
    }
}

fn build_stat_detail(def: &StatDefinition, inst: &StatInstance) -> UiAccordionDetail {
    let eff_val = inst.effective_value(def);
    let eff_max = inst.effective_max(def);
    let flat_sum: f32 = inst.modifiers.values().map(|m| m.flat_delta).sum();
    let max_sum: f32 = inst.modifiers.values().map(|m| m.max_delta).sum();

    let summary = if def.description.is_empty() {
        format!("Registered dynamically by {}.", def.owner_slice)
    } else {
        def.description.clone()
    };

    let math_line = if inst.modifiers.is_empty() {
        format!("Base {:.1} = {eff_val:.1}", inst.base_value)
    } else {
        format!(
            "Base {:.1} + Modifiers {flat_sum:+.1} = {eff_val:.1}",
            inst.base_value
        )
    };

    let ceiling_line = if eff_max > def.max_value + f32::EPSILON {
        format!(
            "Ceiling {eff_max:.1} = Base {:.0} + Overclock {max_sum:+.1} — 30+ ACTIVE",
            def.max_value
        )
    } else if def.decay_per_tick != 0.0 {
        format!(
            "Range {:.0}–{:.0}  |  Drift {:+.1}/t",
            def.min_value, def.max_value, -def.decay_per_tick
        )
    } else {
        format!(
            "Ceiling {:.0} (Base {:.0}–{:.0} · {})",
            def.max_value, def.min_value, def.max_value, def.owner_slice
        )
    };

    let modifiers: Vec<UiModifierDoc> = inst
        .modifiers
        .values()
        .map(|m| UiModifierDoc {
            label: format_modifier_label(&m.modifier_id),
            flat_delta: m.flat_delta,
            max_delta: m.max_delta,
            remaining_ticks: m.remaining_ticks,
            source_slice: m.owner_slice.clone(),
        })
        .collect();

    let influences = if def.influences.is_empty() {
        vec![format!("Registered by slice `{}`", def.owner_slice)]
    } else {
        def.influences.clone()
    };

    UiAccordionDetail {
        summary,
        math_line,
        ceiling_line,
        modifiers,
        influences,
    }
}

pub(super) fn format_modifier_label(raw_id: &str) -> String {
    raw_id
        .split('_')
        .filter(|part| !part.is_empty())
        .map(|part| {
            let mut chars = part.chars();
            match chars.next() {
                Some(first) => format!("{}{}", first.to_ascii_uppercase(), chars.as_str()),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}
