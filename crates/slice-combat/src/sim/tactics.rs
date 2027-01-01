use super::strikes::{Role, role};
use super::*;
use lib_render_desc::slots::permeable;
use lib_worldgen_contract::WORLDGEN_FOG_VISIBILITY_KEY;
fn crack(q: &dyn WorldQuery, d: &DoorRecordSnapshot, p: Vec3) -> bool {
    d.state.is_closed()
        && p.distance(center(d.pos)) <= 1.55
        && !q.entity_has_tag(d.door_id, "locked")
        && !q.entity_has_tag(d.door_id, "barred")
}
fn visible(f: &Frame<'_>, p: Vec3, t: Vec3, peek: bool) -> bool {
    f.q.has_line_of_sight(p, t)
        || peek
            && f.doors
                .doors
                .iter()
                .any(|d| crack(f.q, d, p) && f.q.has_line_of_sight(center(d.pos), t))
}
fn move_to(m: &mut Mission, f: &mut Frame<'_>, id: EntityId, goal: Vec3) {
    let c = cell(goal);
    let version = f.q.chunk_version(ChunkCoord::new(
        c.x.div_euclid(32),
        c.y.div_euclid(32),
        c.z.div_euclid(32),
    ));
    let changed = m.versions.insert(id, version) != Some(version);
    if m.posts.insert(id, goal) != Some(goal) || changed {
        f.out.push_contract_command(&SetMoveTarget {
            entity: id,
            target: goal,
        });
    }
}
fn cover(
    f: &Frame<'_>,
    base: Vec3,
    sign: f32,
    role: Role,
    used: &BTreeSet<VoxelPos>,
    aim: Vec3,
) -> Option<Vec3> {
    let q = f.q;
    let mut options = vec![];
    for id in [
        "window",
        "ruin_gap",
        "shattered_slat",
        "broken_grate",
        "open_duct",
    ]
    .into_iter()
    .flat_map(|tag| q.entities_in_radius_with_tag(base, 9., tag))
    .collect::<BTreeSet<_>>()
    {
        let tags = q.entity_metadata(id).tags;
        let has = |s: &str| tags.iter().any(|t| t == s);
        let Some(p) = pos(q, id) else { continue };
        if has("broken_grate") || has("open_duct") {
            let safe = has("player_owned")
                || has("explored")
                || f.s
                    .get(WORLDGEN_FOG_VISIBILITY_KEY)
                    .ok()
                    .flatten()
                    .is_some_and(|fog| fog.is_voxel_revealed(cell(p)));
            if p.y > base.y
                && safe
                && q.entities_in_radius_with_tag(p, 3., "faction_npc")
                    .is_empty()
            {
                options.push(offset(p, 0., 1., 0.));
            }
        } else if has("window") || has("ruin_gap") || has("shattered_slat") {
            options.push(offset(p, sign, 0., 0.));
        }
    }
    // Adjacent service lane and window jambs. Only candidate cells are sampled here.
    for dz in [1., -1., 0.] {
        let p = offset(base, sign, 0., dz);
        if permeable(q.get_voxel(cell(offset(base, 0., 0., dz)))) || role == Role::Deck && dz != 0.
        {
            options.push(p)
        }
    }
    options.into_iter().find(|&p| {
        !used.contains(&cell(p)) && q.get_voxel(cell(p)) == 0 && visible(f, p, aim, true)
    })
}
impl CombatSlice {
    fn hostile(&self, f: &Frame<'_>, id: EntityId) -> bool {
        self.faction
            .get(&id)
            .and_then(|&fid| f.factions.faction(FactionId(fid)))
            .map_or_else(
                || {
                    f.q.entity_has_tag(id, "hostile")
                        || self
                            .missions
                            .iter()
                            .any(|m| m.raid && m.squad.contains(&id))
                },
                |r| r.doctrine.is_hostile(),
            )
    }
    pub(super) fn scout(&mut self, f: &mut Frame<'_>) {
        let q = f.q;
        let mut active = BTreeSet::new();
        for enemy in q.entities_with_tag("faction_npc") {
            if self.disabled.contains(&enemy) || !self.hostile(f, enemy) {
                continue;
            }
            let Some(t) = pos(q, enemy) else { continue };
            for id in q.entities_in_radius_with_tag(t, 10., TAG_ACTOR_PAWN) {
                if !player(q, id)
                    || self.blind.contains_key(&id)
                    || self.disabled.contains(&id)
                    || self.missions.iter().any(|m| m.squad.contains(&id))
                {
                    continue;
                }
                let Some(p) = pos(q, id) else { continue };
                let mut seen = q.entities_in_fov(p, Vec3::ONE, 10., -1.);
                if !seen.contains(&enemy) && !visible(f, p, t, true) {
                    let corner = [
                        offset(p, 0.6, 0., 0.),
                        offset(p, -0.6, 0., 0.),
                        offset(p, 0., 0., 0.6),
                        offset(p, 0., 0., -0.6),
                    ];
                    if !corner.iter().any(|&a| {
                        q.get_voxel(cell(a)) == 0
                            && q.has_line_of_sight(p, a)
                            && q.has_line_of_sight(a, t)
                    }) {
                        continue;
                    }
                }
                active.insert(id);
                if self.contacts.contains(&id) {
                    continue;
                }
                seen.retain(|&e| self.hostile(f, e) && !self.disabled.contains(&e));
                let name = self
                    .faction
                    .get(&enemy)
                    .and_then(|&fid| f.factions.faction(FactionId(fid)))
                    .map(|r| r.name.clone())
                    .unwrap_or_default();
                self.alert = Some((enemy, seen.len().max(1), name));
                let away = if p.x < t.x { -1. } else { 1. };
                match self.stance(id) {
                    Stance::Assist => self.assign(
                        [id].into(),
                        Target::Entity(enemy),
                        Order::TakePosition,
                        false,
                    ),
                    stance => f.out.push_contract_command(&SetMoveTarget {
                        entity: id,
                        target: if stance == Stance::Flee {
                            offset(p, away * 5., 0., 0.)
                        } else {
                            p
                        },
                    }),
                }
            }
        }
        self.contacts = active;
    }
    pub(super) fn act(&mut self, f: &mut Frame<'_>, m: &mut Mission) -> bool {
        let q = f.q;
        let (aim, explicit) = match m.target {
            Target::Room(p) => (p, None),
            Target::Entity(id) => {
                let Some(p) = pos(q, id) else { return false };
                (p, Some(id))
            }
        };
        let door = f
            .doors
            .doors
            .iter()
            .filter(|d| {
                Some(d.door_id) == explicit
                    || explicit.is_none() && center(d.pos).distance(aim) < 8.
            })
            .min_by(|a, b| {
                center(a.pos)
                    .distance(aim)
                    .total_cmp(&center(b.pos).distance(aim))
            })
            .cloned();
        let closed = door.as_ref().filter(|d| d.state.is_closed());
        let base = door.as_ref().map_or(aim, |d| center(d.pos));
        let enemies: Vec<_> = q
            .entities_in_radius_with_tag(aim, 10., TAG_ACTOR_PAWN)
            .into_iter()
            .filter(|&e| {
                !self.disabled.contains(&e)
                    && if m.raid {
                        player(q, e)
                    } else {
                        q.entity_has_tag(e, "faction_npc")
                            && (explicit == Some(e) || self.hostile(f, e))
                    }
            })
            .filter(|&e| explicit.is_none() || door.is_some() || explicit == Some(e))
            .collect();
        if explicit.is_some() && door.is_none() && enemies.is_empty() {
            return false;
        }

        let mut team: Vec<_> = m.squad.iter().map(|&id| (role(f, id), id)).collect();
        team.sort();
        let mixed = team.iter().any(|(r, _)| *r == Role::Melee);
        let mut used = BTreeSet::new();
        let mut opener = None;
        let mut ready = true;
        let mut volley = vec![];
        for (r, id) in team {
            if self.blind.contains_key(&id) {
                continue;
            }
            let Some(p) = pos(q, id) else { continue };
            let sign = if p.x <= base.x { -1. } else { 1. };
            let mut goal = offset(base, sign, 0., 0.);
            if r == Role::Retreat {
                move_to(m, f, id, offset(base, sign * 4., 0., 0.));
                continue;
            }
            if r == Role::Melee && opener.is_none() {
                opener = Some(id)
            }
            let enemy = enemies
                .iter()
                .filter_map(|&e| Some((e, pos(q, e)?)))
                .find(|&(_, t)| p.distance(t) <= 16. && visible(f, p, t, r != Role::Melee));
            if m.order == Order::TakePosition
                && (m.raid || enemy.is_some_and(|(e, _)| self.hostile(f, e)))
                && enemy.is_some_and(|(e, t)| {
                    !q.entity_has_tag(e, "sleeping")
                        && !self.blind.contains_key(&e)
                        && q.has_line_of_sight(t, p)
                })
            {
                m.order = Order::Lethal;
            }
            if let Some((e, t)) = enemy
                && m.order != Order::TakePosition
                && (closed.is_none() || (!mixed && r != Role::Melee))
            {
                if r != Role::Melee || p.distance(t) <= 1.8 {
                    volley.push((id, e, r));
                    if r != Role::Melee
                        && let Some(post) = cover(f, base, sign, r, &used, t)
                    {
                        used.insert(cell(post));
                        move_to(m, f, id, post);
                    }
                    continue;
                }
                goal = offset(t, if p.x < t.x { -1. } else { 1. }, 0., 0.);
            } else if r == Role::Melee
                && door.is_some()
                && closed.is_none()
                && m.order != Order::TakePosition
            {
                goal = if let Some(near) = enemies.first().and_then(|&e| pos(q, e)) {
                    offset(near, if p.x < near.x { -1. } else { 1. }, 0., 0.)
                } else {
                    aim
                };
            } else if r != Role::Melee {
                let target = enemies.first().and_then(|&e| pos(q, e)).unwrap_or(aim);
                goal = cover(f, base, sign, r, &used, target).unwrap_or_else(|| {
                    offset(base, sign * 2., 0., if r == Role::Deck { 1. } else { 0. })
                });
            }
            for _ in 0..=m.squad.len() + 2 {
                if !used.contains(&cell(goal)) && q.get_voxel(cell(goal)) == 0 {
                    break;
                }
                if goal.x + sign == goal.x {
                    return false;
                }
                goal.x += sign
            }
            if used.contains(&cell(goal)) || q.get_voxel(cell(goal)) != 0 {
                continue;
            }
            used.insert(cell(goal));
            ready &= p.distance(goal) < 1.1;
            move_to(m, f, id, goal);
        }
        if m.order == Order::TakePosition {
            return true;
        }
        if let Some(d) = closed.filter(|_| volley.is_empty()) {
            if ready
                && let Some(pawn) = opener.or_else(|| {
                    m.squad
                        .iter()
                        .copied()
                        .find(|id| !self.blind.contains_key(id) && role(f, *id) != Role::Retreat)
                })
                && m.requested != Some(pawn)
            {
                f.out
                    .push_contract_command(&OrderDoorToggleCmd::open(pawn, d.door_id));
                m.requested = Some(pawn);
            }
            return true;
        }
        if f.tick >= m.next && !volley.is_empty() {
            for (id, e, r) in volley.into_iter().rev() {
                if !self.disabled.contains(&e) {
                    self.strike(f, id, e, r, m.order)
                }
            }
            m.next = f.tick + 6;
        }
        !enemies.is_empty() || !ready
    }
}
