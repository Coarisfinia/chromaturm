//! Stateless vertical UI projection (`IDENTITY` right-dock panel + world-space callsign &
//! role-pip `Viewport` callouts) for `slice-pawn-identity`.

use chromaturm_slice_sdk::{
    EntityId, RawTypedStore, SliceContractCommand, TickOutput, TypedStore, WorldQuery, fnv1a_64,
};
use lib_combat_contract::ACTIVE_COMBATANTS_KEY;
use lib_i18n_contract::LocalizedText;
use lib_identity_contract::{
    CalloutDisplayMode, CraftWorkshopFaceplateCmd, PLAYER_CREW_PALETTES, SetPawnFaceplateCmd,
    SetPawnPaletteCmd, TAG_FACEPLATE_FACTORY_BACKDOOR, ToggleCallsignOverlayCmd,
};
use lib_render_desc::{
    FACEPLATE_MOD_ANTENNA_STUB, FACEPLATE_MOD_FARADAY_MESH, FACEPLATE_MOD_STATUS_LED_STRIP,
    FaceplateLineage, OledGlyph,
};
use lib_ui_contract::{
    RegisterUiPanelCmd, RemoveUiPanelCmd, UiAccordionDetail, UiAction, UiChip, UiDock, UiNode,
    UiPanel, UiSourceCardKind, UiTone,
    viewport::{PawnCallout, Viewport, ViewportCalloutMode},
};

use crate::SLICE_ID;
use crate::state::PawnIdentitySlice;

pub(crate) const IDENTITY_PANEL_ID: &str = "slice_pawn_identity:panel";
pub(crate) const IDENTITY_CALLOUTS_PANEL_ID: &str = "slice_pawn_identity:callouts";

fn text(key: &str) -> String {
    LocalizedText::key(key).wire()
}

fn glyph_label_key(glyph: OledGlyph) -> &'static str {
    match glyph {
        OledGlyph::HorizontalVisorBar => "identity.glyph.visor_bar",
        OledGlyph::TwinDots => "identity.glyph.twin_dots",
        OledGlyph::GlitchWave => "identity.glyph.glitch_wave",
        OledGlyph::Chevron => "identity.glyph.chevron",
        OledGlyph::ScrollingTicker => "identity.glyph.ticker",
        OledGlyph::CorpBarcode => "identity.glyph.corp_barcode",
        OledGlyph::ColonyCrest => "identity.glyph.colony_crest",
    }
}

pub(crate) fn sync_identity_panel(
    slice: &mut PawnIdentitySlice,
    focused: Option<EntityId>,
    out: &mut TickOutput,
) {
    // 1. Right-dock vertical IDENTITY inspector panel for the focused pawn.
    let Some(pawn) = focused else {
        if slice.last_panel_hash != 0 {
            out.push_contract_command(&RemoveUiPanelCmd::new(IDENTITY_PANEL_ID, SLICE_ID));
            slice.last_panel_hash = 0;
        }
        return;
    };
    let Some(id) = slice.identities.get(&pawn) else {
        if slice.last_panel_hash != 0 {
            out.push_contract_command(&RemoveUiPanelCmd::new(IDENTITY_PANEL_ID, SLICE_ID));
            slice.last_panel_hash = 0;
        }
        return;
    };
    {
        let (lineage_key, detail_key, tone) = match id.lineage {
            FaceplateLineage::MegacorpVat => (
                "identity.lineage.megacorp_vat",
                "identity.detail.megacorp_vat",
                UiTone::Cyan,
            ),
            FaceplateLineage::ConsumerStreet => (
                "identity.lineage.consumer_street",
                "identity.detail.consumer_street",
                UiTone::Amber,
            ),
            FaceplateLineage::WorkshopDiy => (
                "identity.lineage.workshop_diy",
                "identity.detail.workshop_diy",
                UiTone::Green,
            ),
        };

        let (sec_key, sec_tone) = if id.is_backdoor_free() {
            ("identity.backdoor_free", UiTone::Green)
        } else if id.metadata_tags.contains(TAG_FACEPLATE_FACTORY_BACKDOOR) {
            ("identity.factory_backdoor", UiTone::Danger)
        } else {
            ("identity.consumer_unverified", UiTone::Amber)
        };
        let mut chips = vec![UiChip {
            text: text(sec_key),
            tone: sec_tone,
        }];
        if let Some(role) = &id.role_pip {
            chips.push(UiChip {
                text: text(&role.label_key),
                tone: UiTone::Cyan,
            });
        }

        let mut influences = Vec::new();
        if let Some(crafter) = &id.crafted_by {
            influences.push(
                LocalizedText::key("identity.crafted_by")
                    .arg("crafter", crafter)
                    .wire(),
            );
        }

        let next_palette_idx = PLAYER_CREW_PALETTES
            .iter()
            .position(|p| *p == id.palette)
            .map_or(0, |i| (i + 1) % PLAYER_CREW_PALETTES.len());
        let next_palette = PLAYER_CREW_PALETTES[next_palette_idx];
        let next_glyph = id.glyph.next();
        let next_callout_mode = slice.callout_mode.next();
        let callout_btn_key = match slice.callout_mode {
            CalloutDisplayMode::Auto => "identity.btn.callouts_auto",
            CalloutDisplayMode::Always => "identity.btn.callouts_always",
            CalloutDisplayMode::Off => "identity.btn.callouts_off",
        };

        let mut nodes = vec![
            UiNode::SectionHeader(text("identity.section.faceplate")),
            UiNode::KeyValue {
                key: text("identity.callsign"),
                value: id.callsign.clone(),
            },
            UiNode::SourceCard {
                item_id: format!("identity_faceplate_{}", pawn.to_u64()),
                title: text(lineage_key),
                source_slice: SLICE_ID.into(),
                accent_tag: tone,
                kind: UiSourceCardKind::PassiveAugment {
                    badge: text(glyph_label_key(id.glyph)),
                    damaged_hp: None,
                },
                chips,
                detail: Some(UiAccordionDetail {
                    summary: text(detail_key),
                    math_line: format!(
                        "P#{:02X}{:02X}{:02X} · S#{:02X}{:02X}{:02X} · A#{:02X}{:02X}{:02X}",
                        id.palette.primary[0],
                        id.palette.primary[1],
                        id.palette.primary[2],
                        id.palette.secondary[0],
                        id.palette.secondary[1],
                        id.palette.secondary[2],
                        id.palette.accent[0],
                        id.palette.accent[1],
                        id.palette.accent[2],
                    ),
                    ceiling_line: String::new(),
                    modifiers: Vec::new(),
                    influences,
                }),
            },
            UiNode::Button {
                label: text("identity.btn.next_palette"),
                action: UiAction::Dispatch(
                    SetPawnPaletteCmd {
                        entity: pawn,
                        palette: next_palette,
                    }
                    .to_envelope(),
                ),
            },
            UiNode::Button {
                label: text("identity.btn.next_glyph"),
                action: UiAction::Dispatch(
                    SetPawnFaceplateCmd {
                        entity: pawn,
                        lineage: id.lineage,
                        consumer_chassis: id.consumer_chassis,
                        glyph: next_glyph,
                        mod_flags: id.mod_flags,
                        crafted_by: id.crafted_by.clone(),
                        metadata_tags: std::collections::BTreeSet::new(),
                    }
                    .to_envelope(),
                ),
            },
        ];

        if id.lineage != FaceplateLineage::WorkshopDiy && id.is_player_controlled {
            nodes.push(UiNode::Button {
                label: text("identity.btn.craft_diy"),
                action: UiAction::Dispatch(
                    CraftWorkshopFaceplateCmd {
                        crafter: pawn,
                        target: pawn,
                        glyph: OledGlyph::ColonyCrest,
                        mod_flags: FACEPLATE_MOD_ANTENNA_STUB
                            | FACEPLATE_MOD_STATUS_LED_STRIP
                            | FACEPLATE_MOD_FARADAY_MESH,
                    }
                    .to_envelope(),
                ),
            });
        }

        nodes.push(UiNode::Button {
            label: text(callout_btn_key),
            action: UiAction::Dispatch(
                ToggleCallsignOverlayCmd {
                    mode: next_callout_mode,
                }
                .to_envelope(),
            ),
        });

        let panel_cmd = RegisterUiPanelCmd::new(UiPanel {
            panel_id: IDENTITY_PANEL_ID.into(),
            owner_slice: SLICE_ID.into(),
            title: text("identity.title"),
            dock: UiDock::Right,
            order: 25,
            nodes,
        });
        let panel_hash = fnv1a_64(&panel_cmd.encode_contract());
        if slice.last_panel_hash != panel_hash {
            out.push_contract_command(&panel_cmd);
            slice.last_panel_hash = panel_hash;
        }
    }
}

pub(crate) fn sync_identity_callouts(
    slice: &mut PawnIdentitySlice,
    focused: Option<EntityId>,
    query: &dyn WorldQuery,
    store: &dyn RawTypedStore,
    out: &mut TickOutput,
) {
    // 2. World-space subtle callsign + role pip overlay in `UiDock::Context`.
    let callouts = if slice.callout_mode == CalloutDisplayMode::Off {
        Vec::new()
    } else {
        let ids: Vec<EntityId> = slice.identities.keys().copied().collect();
        let mut in_combat_set: std::collections::BTreeSet<EntityId> =
            query.entities_with_tag("in_combat").into_iter().collect();
        if let Ok(Some(combatants)) = store.get(ACTIVE_COMBATANTS_KEY) {
            in_combat_set.extend(combatants.entities);
        }
        let mut list = Vec::with_capacity(ids.len().min(64));
        for (entity, mut pos) in query.positions(&ids, false) {
            let Some(id) = slice.identities.get(&entity) else {
                continue;
            };
            let is_selected = focused == Some(entity);
            let is_combat = in_combat_set.contains(&entity);
            // In large enclaves, cap unengaged background callouts so `UiTree` stays compact.
            if list.len() >= 8 && !is_selected && !is_combat {
                continue;
            }
            // Quantize callout anchors to 0.5-tile increments so minor sub-tile movement
            // does not trigger redundant `UiTree` re-serialization every tick.
            pos.x = (pos.x * 2.0).round() * 0.5;
            pos.y = ((pos.y + 1.95 * id.silhouette.height_scale) * 2.0).round() * 0.5;
            pos.z = (pos.z * 2.0).round() * 0.5;
            let (role_glyph, role_label, role_rgb) = match &id.role_pip {
                Some(r) => (r.glyph.clone(), text(&r.label_key), r.rgb),
                None => ("·".into(), text("identity.role.melee"), id.palette.accent),
            };
            list.push(PawnCallout {
                id: entity,
                position: pos,
                callsign: id.callsign.clone(),
                role_glyph,
                role_label,
                role_rgb,
                accent_rgb: id.palette.accent,
                selected: is_selected,
                in_combat: is_combat,
            });
        }
        list
    };

    let callout_mode = match slice.callout_mode {
        CalloutDisplayMode::Auto => ViewportCalloutMode::Auto,
        CalloutDisplayMode::Always => ViewportCalloutMode::Always,
        CalloutDisplayMode::Off => ViewportCalloutMode::Off,
    };
    let callout_cmd = RegisterUiPanelCmd::new(UiPanel {
        panel_id: IDENTITY_CALLOUTS_PANEL_ID.into(),
        owner_slice: SLICE_ID.into(),
        title: text("identity.title"),
        dock: UiDock::Context,
        order: 2,
        nodes: vec![UiNode::Viewport(Viewport {
            callouts,
            callout_mode,
            ..Viewport::default()
        })],
    });
    let callout_hash = fnv1a_64(&callout_cmd.encode_contract());
    if slice.last_callout_hash != callout_hash {
        out.push_contract_command(&callout_cmd);
        slice.last_callout_hash = callout_hash;
    }
}
