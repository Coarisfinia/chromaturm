use super::*;
use lib_i18n_contract::LocalizedText;
use lib_inventory_contract::entity_inventory_snapshot_key;
use lib_provenance_contract::{ProvenanceEventKind, RecordProvenanceCmd};
use lib_stat_contract::{BodyPartId as Part, ModifyStatCmd, entity_stat_snapshot_key, tags::*};
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Role {
    Melee,
    Gun,
    Deck,
    Retreat,
}
pub(super) fn role(f: &Frame<'_>, id: EntityId) -> Role {
    let stats = f.s.get(entity_stat_snapshot_key(id)).ok().flatten();
    if stats.as_ref().is_some_and(|s| {
        [Part::RightHand, Part::RightArm, Part::Torso]
            .iter()
            .any(|&p| {
                s.effective_body_part(p)
                    .is_some_and(|v| v <= p.max_hp() * 0.2)
            })
            || s.effective(HEALTH).is_some_and(|v| v <= 15.)
    }) || f.q.entity_has_tag(id, "critical_pain")
        || f.q.entity_has_tag(id, "critical_bleed")
    {
        return Role::Retreat;
    }
    let tags = f.q.entity_metadata(id).tags;
    let inv = f.s.get(entity_inventory_snapshot_key(id)).ok().flatten();
    let has = |tag: &str| {
        (if tags.is_empty() {
            f.q.entity_has_tag(id, tag)
        } else {
            tags.iter().any(|t| t == tag)
        }) || inv.as_ref().is_some_and(|i| {
            i.equipped
                .iter()
                .chain(&i.carried_in_hands)
                .any(|item| f.q.entity_has_tag(item.entity, tag))
        })
    };
    if has("cyberdeck") || has("netrunner") || effective_bandwidth(stats.as_ref()) >= 35. {
        Role::Deck
    } else if has("ranged") && !has("strong_melee") {
        Role::Gun
    } else {
        Role::Melee
    }
}
impl CombatSlice {
    pub(super) fn strike(
        &mut self,
        f: &mut Frame<'_>,
        id: EntityId,
        target: EntityId,
        role: Role,
        order: Order,
    ) {
        if role == Role::Deck {
            f.out.push_contract_command(&BlindCmd {
                netrunner: id,
                target,
            });
            self.signal(f, id, target, [255, 180, 35]);
            return;
        }
        if role == Role::Gun
            && let Some(p) = pos(f.q, target)
        {
            let hard = f
                .doors
                .doors
                .iter()
                .any(|d| center(d.pos).distance(p) < 1.5);
            let partial = [(1., 0.), (-1., 0.), (0., 1.), (0., -1.)]
                .iter()
                .any(|&(x, z)| {
                    lib_render_desc::slots::permeable(f.q.get_voxel(cell(offset(p, x, 0., z))))
                });
            if hard || partial {
                self.seed = self.seed.wrapping_mul(6364136223846793005).wrapping_add(1);
                if (self.seed >> 32) % 100 < if hard { 60 } else { 30 } {
                    return;
                }
            }
        }
        // Highest-bounty doctrine wins: if an NPC hunter strikes a player pawn whose highest
        // open bounty requires `Alive`, force less-lethal aim (legs/bonk) to preserve payout.
        let highest_alive = !player(f.q, id)
            && player(f.q, target)
            && f.factions
                .highest_bounty_for_pawn(target)
                .is_some_and(|b| b.condition == BountyCondition::Alive);
        let lethal = order == Order::Lethal && !highest_alive;
        self.seed = self
            .seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        let skill =
            f.s.get(entity_stat_snapshot_key(id))
                .ok()
                .flatten()
                .and_then(|s| s.effective(STABILITY))
                .unwrap_or(20.);
        let accident = !lethal
            && !highest_alive
            && !f.q.entity_has_tag(id, "skilled")
            && (self.seed >> 32) % 100 < (40. - skill).max(0.) as u64;
        let part = if lethal {
            Part::Torso
        } else if highest_alive {
            if self.seed.is_multiple_of(2) {
                Part::LeftLeg
            } else {
                Part::RightLeg
            }
        } else if accident {
            [Part::Mouth, Part::HoloFaceplate, Part::LeftArm][(self.seed % 3) as usize]
        } else {
            Part::Head
        };
        let key = if lethal {
            "combat.kill"
        } else if accident {
            "combat.maim"
        } else {
            "combat.stun"
        };
        let detail = LocalizedText::key(key).wire();
        if lethal || accident {
            f.out.push_contract_command(&ModifyStatCmd::for_body_part(
                target,
                part,
                -part.max_hp(),
            ));
        }
        let mut record = RecordProvenanceCmd::new(
            target,
            if lethal {
                ProvenanceEventKind::Shot
            } else {
                ProvenanceEventKind::Damaged
            },
            detail,
        );
        record.actor_id = Some(id);
        record.target_part = Some(part);
        f.out.push_contract_command(&record);
        self.disabled.insert(target);
        f.out
            .push_contract_event(&lib_intel_contract::Incapacitated {
                pawn: target,
                lethal,
                faction: self.faction.get(&target).copied(),
            });
        if lethal {
            f.out.push_command(CoreCommand::DespawnEntity(target))
        } else if let Some(p) = pos(f.q, target) {
            f.out.push_contract_command(&SetMoveTarget {
                entity: target,
                target: p,
            });
        }
    }
}
