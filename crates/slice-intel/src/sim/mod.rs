use crate::{state::*, *};
use lib_firmware_contract::*;
use lib_i18n_contract::LocalizedText;
use lib_stat_contract::{BodyPartId, entity_stat_snapshot_key};
use lib_ui_contract::viewport::SignalArc;
use std::collections::BTreeSet;
mod custody;
mod response;
mod spatial;
pub(crate) const CAMERA_RANGE: f32 = 5.;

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
                (self.players.contains(&id)
                    || (!self.positions.contains_key(&id) && player(f.q, id)))
                    && !self.captive.contains_key(&id)
                    && (self.decks.contains(&id)
                        || (!self.positions.contains_key(&id)
                            && (f.q.entity_has_tag(id, "cyberdeck")
                                || f.q.entity_has_tag(id, "netrunner")))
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
                    && self
                        .position(f.q, id)
                        .is_some_and(|a| f.q.has_line_of_sight(a, p))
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
        if let (Some(from), Some(to)) = (self.position(f.q, a), self.position(f.q, b)) {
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
        self.revision = self.revision.wrapping_add(1);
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
            let Some(p) = self.position(q, id) else {
                continue;
            };
            let camera = self.cameras.get(&id);
            if self.captive.contains_key(&id) || self.travelling.contains_key(&id) {
                continue;
            }
            if let Some(&(until, _)) = camera
                && (until > f.tick || self.unpowered.contains(&id))
            {
                continue;
            }
            let (dir, cos) = if camera.is_some() {
                (Vec3::new(-1., -0.65, 0.), 0.8)
            } else {
                (Vec3::ONE, -1.)
            };
            let seen = q
                .entities_in_fov(
                    p,
                    dir,
                    if camera.is_some() { CAMERA_RANGE } else { 10. },
                    cos,
                )
                .into_iter()
                .any(|e| {
                    (self.players.contains(&e) || (self.players.is_empty() && player(q, e)))
                        && !self.captive.contains_key(&e)
                });
            if camera.is_some() {
                if seen && self.faction.contains_key(&id) && self.recorded.insert(id) {
                    self.report(f, id, p, false)
                }
                if !seen {
                    self.recorded.remove(&id);
                }
            } else if seen {
                let zone = self
                    .witnesses
                    .get(&id)
                    .copied()
                    .unwrap_or_else(|| room(q, p));
                self.witnesses.insert(id, zone);
                if !self.encounters.contains_key(&zone)
                    && !self.muted.contains(&id)
                    && f.functional(id)
                    && self.encounters.insert(zone, f.tick).is_none()
                {
                    self.start(f, id, p, false)
                }
            } else {
                self.witnesses.remove(&id);
            }
        }
        self.age_encounters(f.tick);
    }
    fn age_encounters(&mut self, tick: u64) {
        self.memory.retain(|_, until| *until > tick);
        for (&id, &zone) in &self.witnesses {
            self.memory.insert(id, tick + 120);
            if let Some(last) = self.encounters.get_mut(&zone) {
                *last = tick;
            }
        }
        self.encounters
            .retain(|_, last| tick.saturating_sub(*last) < 40);
    }
    fn advance(&mut self, f: &mut Frame<'_>, changed: bool) {
        for (id, mut c) in std::mem::take(&mut self.calls) {
            let Some(p) = self.position(f.q, id) else {
                continue;
            };
            let validate = f.tick >= c.started + 20 || changed && c.started != f.tick;
            if self.muted.contains(&id) || validate && !f.functional(id) {
                continue;
            }
            if c.captive
                && self
                    .captive
                    .get(&id)
                    .and_then(|z| self.zones.get(z))
                    .is_some_and(Zone::blocked)
            {
                self.label(f, id, "intel.blocked");
                continue;
            }
            if !c.captive && validate {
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
    fn display_state(&self) -> (usize, usize, usize, u64) {
        (
            self.calls.len(),
            self.arcs.len(),
            self.labels.len(),
            self.revision,
        )
    }
    pub(crate) fn run(
        &mut self,
        tick: u64,
        events: &[CoreEvent],
        q: &dyn WorldQuery,
        s: &dyn RawTypedStore,
    ) -> TickOutput {
        // Idle ticks need no host queries or projection. Visible witnesses
        // still refresh encounter memory until they lose sight of the target.
        if self.hash != 0
            && self.calls.is_empty()
            && self.pending.is_empty()
            && self.responses.is_empty()
            && self.travelling.is_empty()
            && self.wake.first().is_none_or(|(t, _)| *t > tick)
            && self.labels.values().all(|(end, _)| *end > tick)
            && self.arcs.first().is_none_or(|(end, _)| *end > tick)
            && events
                .iter()
                .all(|e| matches!(e, CoreEvent::TickStarted(_)))
        {
            self.age_encounters(tick);
            return TickOutput::new();
        }
        // The store crosses the component boundary. Read faction state only
        // when a consumer can make a decision, never to animate a signal.
        let need_factions = !self.pending.is_empty()
            || !self.jobs.is_empty()
            || self.context.is_some()
            || self.calls.values().any(|c| tick >= c.started + 20)
            || self.wake.first().is_some_and(|(t, _)| *t <= tick)
            || events.iter().any(|e| match e {
                CoreEvent::EntitySpawned(_)
                | CoreEvent::VoxelChanged(_)
                | CoreEvent::EntityDespawned(_) => true,
                CoreEvent::EntityMoved(m) => {
                    self.observers.contains(&m.entity)
                        || self.cameras.contains_key(&m.entity)
                        || self.players.contains(&m.entity)
                            && (!self.cameras.is_empty() || !self.observers.is_empty())
                }
                _ => {
                    e.as_contract_command::<IntelCmd>().is_some()
                        || e.as_contract_command::<ViewportCmd>().is_some()
                        || e.as_contract::<RaidDispatchedEvent>().is_some()
                        || e.as_contract::<Incapacitated>().is_some()
                }
            });
        let mut f = Frame {
            tick,
            q,
            s,
            factions: if need_factions {
                s.get(FACTIONS_SUMMARY_KEY)
                    .ok()
                    .flatten()
                    .unwrap_or_default()
            } else {
                Default::default()
            },
            out: TickOutput::new(),
        };
        let before = self.display_state();
        let context = self.context;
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
            let taps: Vec<_> = self
                .tapped
                .iter()
                .copied()
                .filter(|id| self.faction.get(id) == Some(&e.faction_id.0))
                .collect();
            for id in taps {
                self.extract(&mut f, id);
                self.label(&f, id, "intel.raid");
            }
            for id in e.raider_entity_ids {
                self.faction.insert(id, e.faction_id.0);
            }
        }
        let mut dirty = self.spatial(&f, events);
        for e in decode_contract_events::<lib_door_contract::DoorStateChangedEvent>(events)
            .into_iter()
            .flatten()
        {
            if let Some(id) = e.pawn_id
                && let Some(p) = self.position(q, id)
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
        let mut redraw = refresh || self.hash == 0;
        if refresh {
            dirty.extend(self.cameras.keys().copied());
        }
        while let Some(&(when, id)) = self.wake.first() {
            if when > tick {
                break;
            }
            self.wake.pop_first();
            if self.cameras.get(&id).is_some_and(|c| c.0 == when) {
                dirty.insert(id);
                redraw = true;
            }
        }
        for e in events {
            match e {
                CoreEvent::EntityMoved(m)
                    if self.cameras.contains_key(&m.entity)
                        || self.labels.contains_key(&m.entity) =>
                {
                    redraw = true
                }
                CoreEvent::EntitySpawned(e) if self.cameras.contains_key(&e.entity) => {
                    redraw = true
                }
                _ if e.as_contract_command::<IntelCmd>().is_some() => redraw = true,
                _ => {}
            }
        }
        let power_dirty = refresh
            || events.iter().any(|e| match e {
                CoreEvent::EntityMoved(m) => self.cameras.contains_key(&m.entity),
                CoreEvent::EntitySpawned(e) => self.cameras.contains_key(&e.entity),
                _ => false,
            });
        if power_dirty && self.zones.values().any(|z| z.blackout) {
            for id in dirty.iter().filter(|id| self.cameras.contains_key(id)) {
                if self
                    .position(q, *id)
                    .and_then(|p| self.zones.get(&room(q, p)))
                    .is_some_and(|z| z.blackout)
                {
                    self.unpowered.insert(*id);
                } else {
                    self.unpowered.remove(id);
                }
            }
        } else if power_dirty {
            self.unpowered.clear();
        }
        self.watch(&mut f, dirty);
        self.advance(&mut f, !self.calls.is_empty() && self.link_changed(events));
        if redraw
            || before != self.display_state()
            || !self.calls.is_empty()
            || context != self.context
            || self.context.is_some() && self.link_changed(events)
        {
            self.project(&mut f);
        }
        f.out
    }
}
