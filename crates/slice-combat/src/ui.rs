use crate::{CombatSlice, SLICE_ID, sim::center};
use chromaturm_slice_sdk::*;
use lib_combat_contract::*;
use lib_door_contract::DoorsSummarySnapshot;
use lib_i18n_contract::LocalizedText;
use lib_ui_contract::{viewport::*, *};
fn text(key: &str) -> String {
    LocalizedText::key(key).wire()
}
struct UiPanelProjection;
impl UiPanelProjection {
    fn button(label: String, cmd: CombatCmd) -> UiNode {
        UiNode::Button {
            label,
            action: UiAction::Dispatch(cmd.to_envelope()),
        }
    }
}
impl CombatSlice {
    pub(crate) fn project(
        &mut self,
        q: &dyn WorldQuery,
        doors: &DoorsSummarySnapshot,
        out: &mut TickOutput,
    ) {
        let pawns: Vec<_> = self.selected.iter().copied().collect();
        let mut points = vec![];
        let ids = q.entities_with_tag(TAG_ACTOR_PAWN);
        let excluded: std::collections::BTreeSet<_> = q
            .entities_with_tag("foreground_transit")
            .into_iter()
            .collect();
        let npcs: std::collections::BTreeSet<_> =
            q.entities_with_tag("faction_npc").into_iter().collect();
        for (id, mut position) in q.positions(&ids, false) {
            if excluded.contains(&id) {
                continue;
            }
            position.y += 0.8;
            points.push(PickPoint {
                id,
                position,
                selectable: !npcs.contains(&id),
                selected: self.selected.contains(&id),
            })
        }
        for d in &doors.doors {
            let mut p = center(d.pos);
            p.y += 1.;
            points.push(PickPoint {
                id: d.door_id,
                position: p,
                selectable: false,
                selected: false,
            })
        }
        let mut menu = vec![UiNode::Viewport(Viewport {
            points,
            signals: self.signals.iter().map(|(_, a)| a.clone()).collect(),
            context: self.context.map(|c| c.1),
            ..Viewport::default()
        })];
        let mut bar = vec![];
        if !pawns.is_empty() {
            for (stance, key) in [
                (Stance::Assist, "combat.assist"),
                (Stance::Hold, "combat.hold"),
                (Stance::Flee, "combat.flee"),
            ] {
                let label = if pawns.iter().all(|&id| self.stance(id) == stance) {
                    LocalizedText::key(match stance {
                        Stance::Assist => "combat.active_assist",
                        Stance::Hold => "combat.active_hold",
                        Stance::Flee => "combat.active_flee",
                    })
                    .wire()
                } else {
                    text(key)
                };
                bar.push(UiPanelProjection::button(
                    label,
                    CombatCmd::Stance {
                        pawns: pawns.clone(),
                        stance,
                    },
                ));
            }
            if let Some((target, _)) = self.context {
                for (order, key) in [
                    (Order::TakePosition, "combat.position"),
                    (Order::Lethal, "combat.lethal"),
                    (Order::Subdue, "combat.subdue"),
                ] {
                    menu.push(UiPanelProjection::button(
                        text(key),
                        CombatCmd::Order {
                            pawns: pawns.clone(),
                            target,
                            order,
                        },
                    ));
                }
            }
        }
        if let Some((enemy, count, name)) = &self.alert {
            bar.push(UiNode::Button {
                label: LocalizedText::key("combat.alert")
                    .arg("count", count)
                    .arg("faction", name)
                    .wire(),
                action: UiAction::Focus(*enemy),
            });
        }
        for (i, (dock, nodes)) in [(UiDock::TopBar, bar), (UiDock::Context, menu)]
            .into_iter()
            .enumerate()
        {
            let cmd = RegisterUiPanelCmd::new(UiPanel {
                panel_id: format!("combat_{i}"),
                owner_slice: SLICE_ID.into(),
                title: text("combat.title"),
                dock,
                order: 1,
                nodes,
            });
            let hash = fnv1a_64(&cmd.encode_contract());
            if self.hashes[i] != hash {
                out.push_contract_command(&cmd);
                self.hashes[i] = hash
            }
        }
    }
}
