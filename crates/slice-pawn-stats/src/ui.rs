//! Stateless vertical UI projection for `slice-pawn-stats`.
//!
//! Pure projection functions with zero cached stat state: projects authoritative
//! `StatDefinition`s + live per-pawn `StatInstance`s directly into `lib-ui-contract`'s
//! [`UiPanel`] and live [`UiPopover`] structures for `slice-ui-base` to dock and
//! `core-shell` to render.

use std::collections::BTreeMap;

use chromaturm_slice_sdk::EntityId;
use lib_stat_contract::tags::{BANDWIDTH, STABILITY, TEMPO};
use lib_stat_contract::{StatDefinition, StatId};
use lib_ui_contract::{
    RegisterUiPanelCmd, UiDock, UiModifierDoc, UiNode, UiPanel, UiPopover, UiTone,
};

use crate::StatInstance;

pub const PAWN_STATS_PANEL_ID: &str = "pawn-stats";
pub const PAWN_STATS_OWNER_SLICE: &str = "slice-pawn-stats";

/// Returns the deterministic `(?)` docs popover topic ID for `def`.
pub fn help_topic_for_stat(def: &StatDefinition) -> String {
    format!("stat:{}", def.canonical_name)
}

/// Pure stateless projection of a focused pawn's live stats & active modifiers into a
/// [`RegisterUiPanelCmd`] carrying the docked [`UiPanel`] and live [`UiPopover`] docs.
pub fn project_pawn_stats_panel(
    pawn: EntityId,
    definitions: &BTreeMap<StatId, StatDefinition>,
    table: &BTreeMap<StatId, StatInstance>,
) -> RegisterUiPanelCmd {
    let mut nodes = Vec::new();
    let mut popovers = Vec::new();

    let total_modifiers: usize = table.values().map(|inst| inst.modifiers.len()).sum();
    nodes.push(UiNode::KeyValue {
        key: "Focused Runner".into(),
        value: format!("Pawn #{}", pawn.index),
    });
    if total_modifiers > 0 {
        nodes.push(UiNode::Badge {
            text: format!(
                "{} ACTIVE MODIFIER{}",
                total_modifiers,
                if total_modifiers == 1 { "" } else { "S" }
            ),
            tone: UiTone::Cyan,
        });
    }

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
            nodes.push(UiNode::SectionHeader("CORE BASELINE (0-30+)".into()));
            baseline_present = true;
        }
        let eff_max = inst.effective_max(def);
        let eff_val = inst.effective_value(def);
        let tone = stat_accent_tone(def, eff_val, eff_max, default_tone);
        let topic = help_topic_for_stat(def);

        nodes.push(UiNode::StatRow {
            stat_id: def.stat_id.as_u64(),
            label: def.display_name.clone(),
            value: eff_val,
            min: def.min_value,
            base_max: def.max_value,
            effective_max: eff_max,
            help_topic_id: Some(topic.clone()),
            accent_tag: tone,
        });
        popovers.push(build_stat_popover(def, inst, topic));
    }

    // 2. All other mounted stats (Mood, Thirst, Health, Caffeinated, Nanomesh Active, etc.).
    let baseline_ids = [BANDWIDTH.id(), TEMPO.id(), STABILITY.id()];
    let mut extra_stats: Vec<(&StatDefinition, &StatInstance)> = definitions
        .iter()
        .filter(|(id, _)| !baseline_ids.contains(id))
        .filter_map(|(id, def)| table.get(id).map(|inst| (def, inst)))
        .collect();
    extra_stats.sort_by(|(a, _), (b, _)| {
        a.display_name
            .cmp(&b.display_name)
            .then_with(|| a.canonical_name.cmp(&b.canonical_name))
    });

    if !extra_stats.is_empty() {
        nodes.push(UiNode::SectionHeader("VITALS & MOUNTED STATS".into()));
        for (def, inst) in extra_stats {
            let eff_max = inst.effective_max(def);
            let eff_val = inst.effective_value(def);
            let default_tone = if def
                .tags
                .iter()
                .any(|t| t == "cyberware" || t == "stimulant")
            {
                UiTone::Magenta
            } else if def.tags.iter().any(|t| t == "vital") {
                UiTone::Green
            } else {
                UiTone::Cyan
            };
            let tone = stat_accent_tone(def, eff_val, eff_max, default_tone);
            let topic = help_topic_for_stat(def);

            nodes.push(UiNode::StatRow {
                stat_id: def.stat_id.as_u64(),
                label: def.display_name.clone(),
                value: eff_val,
                min: def.min_value,
                base_max: def.max_value,
                effective_max: eff_max,
                help_topic_id: Some(topic.clone()),
                accent_tag: tone,
            });
            popovers.push(build_stat_popover(def, inst, topic));
        }
    }

    // 3. Active Tradeoffs & Modifiers summary across all stats on this pawn.
    let mut mod_rows: Vec<(String, String, f32, f32, String)> = Vec::new();
    for (stat_id, inst) in table {
        let Some(def) = definitions.get(stat_id) else {
            continue;
        };
        for modifier in inst.modifiers.values() {
            mod_rows.push((
                modifier.owner_slice.clone(),
                def.display_name.clone(),
                modifier.flat_delta,
                modifier.max_delta,
                modifier.modifier_id.clone(),
            ));
        }
    }
    mod_rows.sort_by(|a, b| {
        a.0.cmp(&b.0)
            .then_with(|| a.1.cmp(&b.1))
            .then_with(|| a.4.cmp(&b.4))
    });

    if !mod_rows.is_empty() {
        nodes.push(UiNode::SectionHeader("ACTIVE TRADEOFFS".into()));
        for (source_slice, stat_name, delta, max_delta, mod_id) in mod_rows {
            let pretty_mod = format_modifier_label(&mod_id);
            nodes.push(UiNode::ModifierRow {
                label: format!("{stat_name} · {pretty_mod}"),
                delta,
                max_delta,
                source_slice,
            });
        }
    }

    let panel = UiPanel {
        panel_id: PAWN_STATS_PANEL_ID.into(),
        owner_slice: PAWN_STATS_OWNER_SLICE.into(),
        title: "PAWN STATS".into(),
        dock: UiDock::Right,
        order: 10,
        nodes,
    };

    RegisterUiPanelCmd::new(panel).with_popovers(popovers)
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

fn build_stat_popover(def: &StatDefinition, inst: &StatInstance, topic_id: String) -> UiPopover {
    let eff_val = inst.effective_value(def);
    let eff_max = inst.effective_max(def);
    let flat_sum: f32 = inst.modifiers.values().map(|m| m.flat_delta).sum();
    let max_sum: f32 = inst.modifiers.values().map(|m| m.max_delta).sum();

    let summary = if def.description.is_empty() {
        format!("Registered dynamically by {}.", def.owner_slice)
    } else {
        def.description.clone()
    };

    let value_line = if inst.modifiers.is_empty() {
        format!("Effective: {eff_val:.1}  (Base {:.1})", inst.base_value)
    } else {
        format!(
            "Effective: {eff_val:.1}  (Base {:.1}, Modifiers {flat_sum:+.1})",
            inst.base_value
        )
    };

    let ceiling_line = if eff_max > def.max_value + f32::EPSILON {
        format!(
            "Ceiling: {eff_max:.1}  (Base {:.0} + Overclock {max_sum:+.1} — 30+ ACTIVE)",
            def.max_value
        )
    } else if def.decay_per_tick != 0.0 {
        format!(
            "Range: {:.0}–{:.0}  |  Drift: {:+.1}/tick",
            def.min_value, def.max_value, -def.decay_per_tick
        )
    } else {
        format!(
            "Range: {:.0}–{:.0}  (Base Ceiling, Owner: {})",
            def.min_value, def.max_value, def.owner_slice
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

    UiPopover {
        topic_id,
        title: def.display_name.clone(),
        summary,
        value_line,
        ceiling_line,
        modifiers,
        influences,
    }
}

fn format_modifier_label(raw_id: &str) -> String {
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
