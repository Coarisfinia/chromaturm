use crate::{state::*, *};
use lib_firmware_contract::*;
use lib_i18n_contract::LocalizedText;
use lib_stat_contract::{BodyPartId, entity_stat_snapshot_key};
use lib_ui_contract::viewport::SignalArc;
use std::collections::BTreeSet;
mod custody;
mod response;

pub(crate) struct Frame<'a> {
    pub tick: u64,
    pub q: &'a dyn WorldQuery,
    pub s: &'a dyn RawTypedStore,
    pub factions: FactionsSummarySnapshot,
    pub out: TickOutput,
}
pub(crate) fn pos(q: &dyn WorldQuery, id: EntityId) -> Option<Vec3> {
    q.entity_transform(id).map(|t| t.position)
}
pub(crate) fn cell(p: Vec3) -> VoxelPos {
    VoxelPos::new(p.x.floor() as i32, p.y.floor() as i32, p.z.floor() as i32)
}
pub(crate) fn head(mut p: Vec3) -> Vec3 {
    p.y += 1.4;
    p
}
fn player(q: &dyn WorldQuery, id: EntityId) -> bool {
    q.entity_has_tag(id, TAG_ACTOR_PAWN)
        && !q.entity_has_tag(id, "faction_npc")
        && !q.entity_has_tag(id, "foreground_transit")
}
/// Find the left jamb of the contiguous walkable span on this floor.
pub(crate) fn room(q: &dyn WorldQuery, p: Vec3) -> VoxelPos {
    let mut c = cell(p);
    // Ceiling-mounted devices share the walkable floor below them.
    for dy in 1..=4 {
        let y = c.y.saturating_sub(dy);
        if q.get_voxel(VoxelPos::new(c.x, y, c.z)) != 0 {
            c.y = y + 1;
            break;
        }
    }
    for _ in 0..64 {
        let x = c.x.saturating_sub(1);
        if q.get_voxel(VoxelPos::new(x, c.y.saturating_add(1), c.z)) != 0 {
            return VoxelPos::new(x, c.y, 0);
        }
        c.x = x;
    }
    VoxelPos::new(i32::MIN, c.y, 0)
}
impl Frame<'_> {
    fn bandwidth(&self, id: EntityId) -> f32 {
        effective_bandwidth(
            self.s
                .get(entity_stat_snapshot_key(id))
                .ok()
                .flatten()
                .as_ref(),
        )
    }
    fn functional(&self, id: EntityId) -> bool {
        if self
            .s
            .get(entity_firmware_state_key(id))
            .ok()
            .flatten()
            .is_some_and(|s| s.faceplate_corrupted)
        {
            return false;
        }
        let stats = self.s.get(entity_stat_snapshot_key(id)).ok().flatten();
        [
            BodyPartId::HoloFaceplate,
            BodyPartId::Head,
            BodyPartId::Torso,
        ]
        .into_iter()
        .all(|part| {
            stats
                .as_ref()
                .and_then(|s| s.effective_body_part(part))
                .is_none_or(|v| v > 0.)
        })
    }
}
impl IntelSlice {
    pub(crate) fn tier(&self, f: &Frame<'_>, id: EntityId) -> u8 {
        if f.q.entity_has_tag(id, "megacorp")
            || self
                .faction
                .get(&id)
                .and_then(|&v| f.factions.faction(FactionId(v)))
                .is_some_and(|r| r.kind == FactionKind::Megacorp)
        {
            2
        } else if f.q.entity_has_tag(id, "syndicate") || f.q.entity_has_tag(id, "mercenary") {
            1
        } else {
            0
        }
    }
    pub(crate) fn runner(&self, f: &Frame<'_>, p: Vec3) -> Option<EntityId> {
        f.q.entities_in_radius_with_tag(p, 10., TAG_ACTOR_PAWN)
            .into_iter()
            .filter(|&id| {
                player(f.q, id)
                    && !self.captive.contains_key(&id)
                    && (f.q.entity_has_tag(id, "cyberdeck")
                        || f.q.entity_has_tag(id, "netrunner")
                        || f.s
                            .get(lib_inventory_contract::entity_inventory_snapshot_key(id))
                            .ok()
                            .flatten()
                            .is_some_and(|i| {
                                i.equipped
                                    .iter()
                                    .chain(&i.carried_in_hands)
                                    .any(|item| f.q.entity_has_tag(item.entity, "cyberdeck"))
                            })
                        || f.bandwidth(id) >= 35.)
                    && f.functional(id)
                    && pos(f.q, id).is_some_and(|a| f.q.has_line_of_sight(a, p))
            })
            .max_by_key(|&id| (f.bandwidth(id) as u32, std::cmp::Reverse(id)))
    }
    pub(crate) fn odds(&self, f: &Frame<'_>, id: EntityId, runner: EntityId) -> u8 {
        (65. + f.bandwidth(runner) * 2.5 - f32::from(self.tier(f, id)) * 36.).clamp(5., 100.) as u8
    }
    fn roll(&mut self) -> u8 {
        self.seed = self
            .seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((self.seed >> 32) % 100) as u8
    }
    fn arc(&mut self, f: &Frame<'_>, a: EntityId, b: EntityId, rgb: [u8; 3]) {
        if let (Some(from), Some(to)) = (pos(f.q, a), pos(f.q, b)) {
            self.arcs.push((
                f.tick + 16,
                SignalArc {
                    from: head(from),
                    to: if self.cameras.contains_key(&b) {
                        to
                    } else {
                        head(to)
                    },
                    rgb,
                },
            ));
        }
    }
    fn label(&mut self, f: &Frame<'_>, id: EntityId, key: &str) {
        self.labels.insert(id, (f.tick + 40, key.into()));
    }
    fn start(&mut self, f: &Frame<'_>, id: EntityId, p: Vec3, captive: bool) {
        if self.muted.contains(&id) || !f.functional(id) {
            return;
        }
        let runner = (!captive).then(|| self.runner(f, p)).flatten();
        let jam = runner.is_some_and(|r| self.roll() < self.odds(f, id, r));
        self.calls.insert(
            id,
            Call {
                started: f.tick,
                runner,
                jam,
                captive,
            },
        );
    }
    fn watch(&mut self, f: &mut Frame<'_>, dirty: BTreeSet<EntityId>) {
        let q = f.q;
        for id in dirty {
            let Some(p) = pos(q, id) else { continue };
            let camera = self.cameras.get(&id);
            if self.captive.contains_key(&id) || self.travelling.contains_key(&id) {
                continue;
            }
            let zone = room(q, p);
            if let Some(&(until, _)) = camera
                && (until > f.tick || self.zones.get(&zone).is_some_and(|z| z.blackout))
            {
                continue;
            }
            let (dir, cos) = if camera.is_some() {
                (Vec3::new(-1., -0.65, 0.), 0.8)
            } else {
                (Vec3::ONE, -1.)
            };
            let seen = q
                .entities_in_fov(p, dir, 10., cos)
                .into_iter()
                .any(|e| player(q, e) && !self.captive.contains_key(&e));
            if camera.is_some() {
                if seen && self.recorded.insert(id) {
                    self.report(f, id, p, false)
                }
                if !seen {
                    self.recorded.remove(&id);
                }
            } else if seen {
                self.witnesses.insert(id, zone);
                if self.encounters.insert(zone, f.tick).is_none() {
                    self.start(f, id, p, false)
                }
            } else {
                self.witnesses.remove(&id);
            }
        }
        self.memory.retain(|_, until| *until > f.tick);
        for (&id, &zone) in &self.witnesses {
            self.memory.insert(id, f.tick + 120);
            self.encounters.insert(zone, f.tick);
        }
        self.encounters
            .retain(|_, last| f.tick.saturating_sub(*last) < 40);
    }
    fn advance(&mut self, f: &mut Frame<'_>) {
        for (id, mut c) in std::mem::take(&mut self.calls) {
            let Some(p) = pos(f.q, id) else { continue };
            if self.muted.contains(&id) || !f.functional(id) {
                continue;
            }
            if c.captive && self.zones.get(&room(f.q, p)).is_some_and(Zone::blocked) {
                self.label(f, id, "intel.blocked");
                continue;
            }
            if !c.captive {
                let next = self.runner(f, p);
                if next != c.runner {
                    c.runner = next;
                    c.jam = next.is_some_and(|r| self.roll() < self.odds(f, id, r));
                }
            }
            if f.tick < c.started + 20 {
                self.calls.insert(id, c);
            } else if c.jam {
                self.label(f, id, "intel.jammed");
            } else {
                self.report(f, id, p, false);
            }
        }
        self.transport(f);
    }
    pub(crate) fn run(
        &mut self,
        tick: u64,
        events: &[CoreEvent],
        q: &dyn WorldQuery,
        s: &dyn RawTypedStore,
    ) -> TickOutput {
        let mut f = Frame {
            tick,
            q,
            s,
            factions: s
                .get(FACTIONS_SUMMARY_KEY)
                .ok()
                .flatten()
                .unwrap_or_default(),
            out: TickOutput::new(),
        };
        self.labels.retain(|_, (end, _)| *end > tick);
        self.arcs.retain(|(end, _)| *end > tick);
        for b in &f.factions.bases {
            for &id in &b.garrison_ids {
                self.faction.insert(id, b.faction_id.0);
            }
        }
        for e in decode_contract_events::<RaidDispatchedEvent>(events)
            .into_iter()
            .flatten()
        {
            for id in e.raider_entity_ids {
                self.faction.insert(id, e.faction_id.0);
            }
        }
        let mut dirty = BTreeSet::new();
        let mut changed = BTreeSet::new();
        for e in events {
            match e {
                CoreEvent::EntitySpawned(e) => {
                    changed.insert(e.entity);
                }
                CoreEvent::EntityMoved(e) => {
                    changed.insert(e.entity);
                    if player(q, e.entity) {
                        dirty.extend(
                            q.entities_in_radius(e.from.position, 10.)
                                .into_iter()
                                .filter(|id| self.cameras.contains_key(id)),
                        );
                        dirty.extend(q.entities_in_radius_with_tag(
                            e.from.position,
                            10.,
                            "faction_npc",
                        ));
                    }
                }
                CoreEvent::EntityDespawned(id) => {
                    self.calls.remove(id);
                    self.cameras.remove(id);
                    self.captive.remove(id);
                    self.contacts.remove(id);
                    self.muted.remove(id);
                    self.recorded.remove(id);
                    self.witnesses.remove(id);
                    self.memory.remove(id);
                    self.faction.remove(id);
                    self.travelling.remove(id);
                    self.labels.remove(id);
                    self.jobs.retain(|_, p| p != id);
                    for r in &mut self.responses {
                        r.squad.retain(|p| p != id);
                    }
                    dirty.extend(self.witnesses.keys().copied());
                }
                _ => {}
            }
        }
        for id in changed {
            let Some(p) = pos(q, id) else { continue };
            let base = f
                .factions
                .bases
                .iter()
                .find(|b| b.bounds.contains_voxel(cell(p)));
            if let Some(b) = base {
                self.faction.entry(id).or_insert(b.faction_id.0);
            }
            let corp = base.is_some_and(|b| {
                f.factions
                    .faction(b.faction_id)
                    .is_some_and(|r| r.kind == FactionKind::Megacorp)
            });
            let doorway = q.entity_has_tag(id, "door");
            let sensor = corp
                && (doorway
                    || q.entity_has_tag(id, "corridor")
                    || q.entity_has_tag(id, "lobby")
                    || q.entity_has_tag(id, "vending_machine"))
                || doorway
                    && (q.entity_has_tag(id, "syndicate") || q.entity_has_tag(id, "mercenary"))
                    && id.index.is_multiple_of(3);
            if sensor
                || q.entity_has_tag(id, "security_camera")
                || q.entity_has_tag(id, "vending_machine")
                    && q.entity_has_tag(id, "powered_electronic")
            {
                self.cameras.entry(id).or_default();
                dirty.insert(id);
            } else if q.entity_has_tag(id, "faction_npc") {
                dirty.insert(id);
            } else if player(q, id) {
                dirty.extend(q.entities_in_radius(p, 10.).into_iter().filter(|id| {
                    self.cameras.contains_key(id) || q.entity_has_tag(*id, "faction_npc")
                }));
            }
        }
        if events
            .iter()
            .any(|e| matches!(e, CoreEvent::VoxelChanged(_)))
        {
            for e in events
                .iter()
                .filter_map(|e| {
                    if let CoreEvent::VoxelChanged(v) = e {
                        Some(v.pos)
                    } else {
                        None
                    }
                })
                .map(|v| (v.x.div_euclid(8), v.y.div_euclid(8), v.z.div_euclid(8)))
                .collect::<BTreeSet<_>>()
            {
                dirty.extend(q.entities_in_radius_with_tag(
                    Vec3::new(
                        e.0 as f32 * 8. + 4.,
                        e.1 as f32 * 8. + 4.,
                        e.2 as f32 * 8. + 4.,
                    ),
                    17.,
                    "faction_npc",
                ));
            }
        }
        for e in decode_contract_events::<lib_door_contract::DoorStateChangedEvent>(events)
            .into_iter()
            .flatten()
        {
            if let Some(id) = e.pawn_id
                && let Some(p) = pos(q, id)
                && self.runner(&f, p) == Some(id)
            {
                self.arc(&f, id, e.door_id, [80, 200, 255]);
            }
        }
        self.receive(&mut f, events);
        self.custody(&mut f, events);
        for e in decode_contract_events::<FirmwareInfectedEvent>(events)
            .into_iter()
            .flatten()
        {
            if e.strain == FirmwareStrain::CorpJammer {
                self.calls.remove(&e.target);
                dirty.remove(&e.target);
            }
        }
        for e in decode_contract_events::<lib_vending_contract::VendingHackCompletedEvent>(events)
            .into_iter()
            .flatten()
        {
            self.arc(&f, e.hacker, e.machine_id, [255, 70, 200]);
        }
        let refresh = events.iter().any(|e| {
            matches!(
                e,
                CoreEvent::VoxelChanged(_) | CoreEvent::EntityDespawned(_)
            ) || matches!(
                e.as_contract_command::<IntelCmd>(),
                Some(Ok(IntelCmd::Power(..) | IntelCmd::Link(..)))
            )
        });
        dirty.extend(
            self.cameras
                .iter()
                .filter_map(|(&id, &(until, _))| (refresh || until == tick).then_some(id)),
        );
        self.watch(&mut f, dirty);
        self.advance(&mut f);
        self.project(&mut f);
        f.out
    }
}
