//! Pure stateless vertical UI projection for `slice-anatomy`.
//!
//! Follows Chromaturm's Approach B HUD + damaged-only durability rule:
//! - **Intact parts at full HP** stay hidden (zero `30/30` clutter).
//! - **Damaged parts (`0 < HP < max`, all ancestors intact)** render with an HP bar + readout
//!   and stat penalty chips.
//! - **Missing parts (`HP == 0`)** collapse cleanly up the parent-child tree:
//!   - If only `LeftIndexFinger` is missing -> lists ONLY `Left Index Finger (Missing)`.
//!   - If `LeftHand` is missing -> hides all 5 left fingers and lists ONLY `Left Hand (Missing)`.
//!   - Same cascading collapse for `LeftArm`, `RightArm`, `LeftFoot`, `RightFoot`, `LeftLeg`,
//!     `RightLeg`, `Head`, and `Torso`.

use chromaturm_slice_sdk::EntityId;
use lib_stat_contract::{BodyPartId, StatTableSnapshot};
use lib_ui_contract::{
    RegisterUiPanelCmd, UiAccordionDetail, UiChip, UiDock, UiModifierDoc, UiNode, UiPanel,
    UiSourceCardKind, UiTone,
};

use crate::SLICE_ID;
use crate::content::{
    BodyPartContribution, body_part_contribution, body_part_description, subtree_full_contribution,
};

pub const ANATOMY_PANEL_ID: &str = "anatomy";

/// Collapsed HUD entry projected from a pawn's live anatomy durability stats.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum AnatomyHudEntry {
    /// Highest missing ancestor in a severed/missing subtree (`HP == 0`, parent intact or root).
    MissingRoot {
        part: BodyPartId,
        collapsed_descendants: usize,
        lost: BodyPartContribution,
    },
    /// Damaged intact body part (`0 < HP < max_hp`, all ancestors intact).
    Damaged {
        part: BodyPartId,
        hp: f32,
        max_hp: f32,
        penalty: BodyPartContribution,
    },
}

/// Returns the deterministic click-to-unfold accordion item ID for a body part entry.
pub fn item_id_for_body_part(part: BodyPartId) -> String {
    format!("anatomy:{}", part.canonical_name())
}

/// Computes the smart-collapsed list of anatomy HUD entries from `snap`.
///
/// Intact parts at full HP are omitted. Missing descendants beneath a missing ancestor are
/// collapsed into their highest missing ancestor.
pub fn collect_collapsed_entries(snap: &StatTableSnapshot) -> Vec<AnatomyHudEntry> {
    let mut missing = [false; BodyPartId::COUNT];
    let mut missing_roots = Vec::new();
    let mut damaged = Vec::new();

    for part in BodyPartId::ALL {
        let idx = part.as_u8() as usize;
        let parent_missing = part
            .parent()
            .is_some_and(|parent| missing[parent.as_u8() as usize]);
        let max_hp = part.max_hp();
        let raw_hp = snap.effective_body_part(part).unwrap_or(max_hp);

        if parent_missing {
            missing[idx] = true;
            continue;
        }

        if raw_hp <= f32::EPSILON {
            missing[idx] = true;
            let collapsed_descendants = part.descendants().len();
            let lost = subtree_full_contribution(part);
            missing_roots.push(AnatomyHudEntry::MissingRoot {
                part,
                collapsed_descendants,
                lost,
            });
            continue;
        }

        if raw_hp < max_hp - f32::EPSILON {
            let lost_frac = (1.0 - (raw_hp / max_hp.max(f32::EPSILON))).clamp(0.0, 1.0);
            let penalty = body_part_contribution(part).scaled(lost_frac);
            damaged.push(AnatomyHudEntry::Damaged {
                part,
                hp: raw_hp,
                max_hp,
                penalty,
            });
        }
    }

    let mut entries = Vec::with_capacity(missing_roots.len() + damaged.len());
    entries.extend(missing_roots);
    entries.extend(damaged);
    entries
}

/// Pure stateless projection of a focused pawn's anatomy into a docked [`UiPanel`].
pub fn project_anatomy_panel(_pawn: EntityId, snap: &StatTableSnapshot) -> RegisterUiPanelCmd {
    let entries = collect_collapsed_entries(snap);
    let mut nodes = Vec::new();

    if entries.is_empty() {
        nodes.push(UiNode::Badge {
            text: "ALL 42 PARTS INTACT".into(),
            tone: UiTone::Green,
        });
    } else {
        for entry in entries {
            nodes.push(build_entry_card(entry));
        }
    }

    let panel = UiPanel {
        panel_id: ANATOMY_PANEL_ID.into(),
        owner_slice: SLICE_ID.into(),
        title: lib_i18n_contract::LocalizedText::key("anatomy.title").wire(),
        dock: UiDock::Left,
        order: 10,
        nodes,
    };

    RegisterUiPanelCmd::new(panel)
}

fn build_entry_card(entry: AnatomyHudEntry) -> UiNode {
    match entry {
        AnatomyHudEntry::MissingRoot {
            part,
            collapsed_descendants,
            lost,
        } => {
            let title = format!("{} (Missing)", part.display_name());
            let mut chips = build_loss_chips(lost);
            if collapsed_descendants > 0 {
                chips.push(UiChip::new(
                    format!("+{collapsed_descendants} parts"),
                    UiTone::Neutral,
                ));
            }
            let mut influences = Vec::new();
            if collapsed_descendants > 0 {
                let names: Vec<&str> = part
                    .descendants()
                    .into_iter()
                    .map(BodyPartId::display_name)
                    .collect();
                influences.push(format!("Collapsed subtree: {}", names.join(", ")));
            }
            if let Some(parent) = part.parent() {
                influences.push(format!("Parent segment: {}", parent.display_name()));
            }
            let detail = UiAccordionDetail {
                summary: body_part_description(part),
                math_line: format!("Durability: 0 / {:.0} HP (MISSING)", part.max_hp()),
                ceiling_line: if collapsed_descendants > 0 {
                    format!("Subtree inactive ({collapsed_descendants} child parts collapsed)")
                } else {
                    "Boost removed while missing (0 HP)".into()
                },
                modifiers: build_loss_modifier_docs(part, lost),
                influences,
            };
            UiNode::SourceCard {
                item_id: item_id_for_body_part(part),
                title,
                source_slice: SLICE_ID.into(),
                accent_tag: UiTone::Danger,
                kind: UiSourceCardKind::PassiveAugment {
                    badge: "MISSING".into(),
                    damaged_hp: None,
                },
                chips,
                detail: Some(detail),
            }
        }
        AnatomyHudEntry::Damaged {
            part,
            hp,
            max_hp,
            penalty,
        } => {
            let pct = ((hp / max_hp.max(f32::EPSILON)) * 100.0).round() as u32;
            let detail = UiAccordionDetail {
                summary: body_part_description(part),
                math_line: format!("Durability: {hp:.0} / {max_hp:.0} HP ({pct}% INTACT)"),
                ceiling_line: "Contribution scales linearly with durability HP".into(),
                modifiers: build_loss_modifier_docs(part, penalty),
                influences: vec![format!(
                    "At 0 HP, {} and any child parts become Missing",
                    part.display_name()
                )],
            };
            UiNode::SourceCard {
                item_id: item_id_for_body_part(part),
                title: part.display_name().into(),
                source_slice: SLICE_ID.into(),
                accent_tag: UiTone::Amber,
                kind: UiSourceCardKind::PassiveAugment {
                    badge: "DAMAGED".into(),
                    damaged_hp: Some((hp, max_hp)),
                },
                chips: build_loss_chips(penalty),
                detail: Some(detail),
            }
        }
    }
}

fn build_loss_chips(loss: BodyPartContribution) -> Vec<UiChip> {
    let mut chips = Vec::new();
    if loss.tempo > 1e-4 {
        chips.push(UiChip::new(
            format!("{} Tempo", format_loss(loss.tempo)),
            UiTone::Danger,
        ));
    }
    if loss.bandwidth > 1e-4 {
        chips.push(UiChip::new(
            format!("{} Bandwidth", format_loss(loss.bandwidth)),
            UiTone::Danger,
        ));
    }
    if loss.stability > 1e-4 {
        chips.push(UiChip::new(
            format!("{} Stability", format_loss(loss.stability)),
            UiTone::Danger,
        ));
    }
    chips
}

fn build_loss_modifier_docs(part: BodyPartId, loss: BodyPartContribution) -> Vec<UiModifierDoc> {
    let mut docs = Vec::new();
    if loss.tempo > 1e-4 {
        docs.push(UiModifierDoc {
            label: format!("Tempo · {}", part.display_name()),
            flat_delta: -loss.tempo,
            max_delta: 0.0,
            remaining_ticks: None,
            source_slice: SLICE_ID.into(),
        });
    }
    if loss.bandwidth > 1e-4 {
        docs.push(UiModifierDoc {
            label: format!("Bandwidth · {}", part.display_name()),
            flat_delta: -loss.bandwidth,
            max_delta: 0.0,
            remaining_ticks: None,
            source_slice: SLICE_ID.into(),
        });
    }
    if loss.stability > 1e-4 {
        docs.push(UiModifierDoc {
            label: format!("Stability · {}", part.display_name()),
            flat_delta: -loss.stability,
            max_delta: 0.0,
            remaining_ticks: None,
            source_slice: SLICE_ID.into(),
        });
    }
    docs
}

fn format_loss(val: f32) -> String {
    let neg = -val;
    if (neg - neg.round()).abs() < 0.005 {
        format!("{neg:+.0}")
    } else if ((neg * 10.0) - (neg * 10.0).round()).abs() < 0.05 {
        format!("{neg:+.1}")
    } else {
        format!("{neg:+.2}")
    }
}
