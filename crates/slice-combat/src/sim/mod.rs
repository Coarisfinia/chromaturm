use crate::state::*;
use chromaturm_slice_sdk::*;
use lib_combat_contract::*;
use lib_door_contract::*;
use lib_factions_contract::*;
use lib_firmware_contract::*;
use lib_transport_contract::SetMoveTarget;
use lib_ui_contract::{SelectPawnCmd, UI_FOCUS_KEY, viewport::*};
use std::collections::{BTreeMap, BTreeSet};
mod strikes;
mod tactics;

pub(crate) fn pos(q: &dyn WorldQuery, id: EntityId) -> Option<Vec3> {
    q.entity_transform(id).map(|t| t.position)
}
pub(crate) fn player(q: &dyn WorldQuery, id: EntityId) -> bool {
    q.entity_has_tag(id, TAG_ACTOR_PAWN)
        && !q.entity_has_tag(id, "faction_npc")
        && !q.entity_has_tag(id, "foreground_transit")
}
pub(crate) fn center(v: VoxelPos) -> Vec3 {
    Vec3::new(v.x as f32 + 0.5, v.y as f32, v.z as f32 + 0.5)
}
fn cell(v: Vec3) -> VoxelPos {
    VoxelPos::new(v.x.floor() as i32, v.y.floor() as i32, v.z.floor() as i32)
}
fn offset(p: Vec3, x: f32, y: f32, z: f32) -> Vec3 {
    Vec3::new(p.x + x, p.y + y, p.z + z)
}
struct Frame<'a> {
    tick: u64,
    q: &'a dyn WorldQuery,
    s: &'a dyn RawTypedStore,
    doors: DoorsSummarySnapshot,
    factions: FactionsSummarySnapshot,
    out: TickOutput,
}
impl CombatSlice {
    fn assign(&mut self, squad: BTreeSet<EntityId>, target: Target, order: Order, raid: bool) {
        if squad.is_empty() {
            return;
        }
        for m in &mut self.missions {
            m.squad.retain(|p| !squad.contains(p))
        }
        self.missions.push(Mission {
            squad,
            target,
            order,
            raid,
            requested: None,
            posts: BTreeMap::new(),
            versions: BTreeMap::new(),
            next: 0,
        });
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
            doors: s.get(DOORS_SUMMARY_KEY).ok().flatten().unwrap_or_default(),
            factions: s
                .get(FACTIONS_SUMMARY_KEY)
                .ok()
                .flatten()
                .unwrap_or_default(),
            out: TickOutput::new(),
        };
        self.blind.retain(|_, until| *until > tick);
        self.signals.retain(|(until, _)| *until > tick);
        for ev in events {
            if let CoreEvent::EntityDespawned(id) = ev {
                self.selected.remove(id);
                self.stance.remove(id);
                self.disabled.remove(id);
                self.faction.remove(id);
                self.contacts.remove(id);
                if self.alert.as_ref().is_some_and(|a| a.0 == *id) {
                    self.alert = None
                }
            }
        }
        if !self.initialized
            && let Ok(Some(focus)) = s.get(UI_FOCUS_KEY)
            && let Some(id) = focus.selected_pawn.filter(|&p| player(q, p))
        {
            self.selected.insert(id);
            self.initialized = true;
        }
        for base in &f.factions.bases {
            for &id in &base.garrison_ids {
                self.faction.insert(id, base.faction_id.0);
            }
        }
        for cmd in decode_contract_commands::<ViewportCmd>(events)
            .into_iter()
            .flatten()
        {
            match cmd {
                ViewportCmd::Select { ids, toggle } => {
                    self.initialized = true;
                    self.context = None;
                    if !toggle {
                        self.selected.clear()
                    }
                    for id in ids {
                        if player(q, id) && !self.selected.insert(id) && toggle {
                            self.selected.remove(&id);
                        }
                    }
                    f.out.push_contract_command(&SelectPawnCmd {
                        pawn: self.selected.first().copied(),
                    });
                }
                ViewportCmd::Context { entity, position } => {
                    self.context = Some((
                        entity.map_or(Target::Room(position), Target::Entity),
                        position,
                    ))
                }
            }
        }
        for cmd in decode_contract_commands::<CombatCmd>(events)
            .into_iter()
            .flatten()
        {
            match cmd {
                CombatCmd::Stance { pawns, stance } => {
                    for p in pawns.into_iter().filter(|&p| player(q, p)) {
                        self.stance.insert(p, stance);
                        self.contacts.remove(&p);
                    }
                }
                CombatCmd::Order {
                    pawns,
                    target,
                    order,
                } => {
                    self.context = None;
                    self.assign(
                        pawns.into_iter().filter(|&p| player(q, p)).collect(),
                        target,
                        order,
                        false,
                    )
                }
            }
        }
        for raid in decode_contract_events::<RaidDispatchedEvent>(events)
            .into_iter()
            .flatten()
        {
            for &p in &raid.raider_entity_ids {
                self.faction.insert(p, raid.faction_id.0);
            }
            let order = if raid.doctrine == RaidDoctrine::NonLethalStunBonkLootCapture {
                Order::Subdue
            } else {
                Order::Lethal
            };
            self.assign(
                raid.raider_entity_ids.into_iter().collect(),
                Target::Room(center(raid.target_pos)),
                order,
                true,
            );
        }
        for e in decode_contract_events::<DoorStateChangedEvent>(events)
            .into_iter()
            .flatten()
        {
            if let Some(d) = f.doors.doors.iter_mut().find(|d| d.door_id == e.door_id) {
                d.state = e.new_state
            }
        }
        for e in decode_contract_events::<FirmwareInfectedEvent>(events)
            .into_iter()
            .flatten()
        {
            if e.strain == FirmwareStrain::CorpJammer {
                self.blind.insert(e.target, tick + 20);
            }
            if let Some(source) = e.source_emitter {
                self.signal(&f, source, e.target, [0, 235, 255]);
            }
        }
        for e in decode_contract_events::<FirmwarePatchedEvent>(events)
            .into_iter()
            .flatten()
        {
            self.blind.remove(&e.target);
            self.signal(&f, e.netrunner, e.target, [40, 255, 140]);
        }
        for e in decode_contract_events::<ChromeOverclockedEvent>(events)
            .into_iter()
            .flatten()
        {
            self.signal(&f, e.netrunner, e.target, [255, 175, 40]);
        }
        for e in decode_contract_events::<ChromeGlitchEvent>(events)
            .into_iter()
            .flatten()
        {
            self.signal(&f, e.entity, e.entity, [255, 55, 195]);
        }
        if events
            .iter()
            .any(|e| matches!(e, CoreEvent::TickStarted(_) | CoreEvent::EntitySpawned(_)))
        {
            self.scout(&mut f);
        }
        for mut m in std::mem::take(&mut self.missions) {
            m.squad
                .retain(|p| pos(q, *p).is_some() && !self.disabled.contains(p));
            if !m.squad.is_empty() && self.act(&mut f, &mut m) {
                self.missions.push(m)
            }
        }
        self.project(q, &f.doors, &mut f.out);
        f.out
    }
    fn signal(&mut self, f: &Frame<'_>, src: EntityId, dst: EntityId, rgb: [u8; 3]) {
        if let (Some(a), Some(b)) = (pos(f.q, src), pos(f.q, dst)) {
            self.signals.push((
                f.tick + 8,
                SignalArc {
                    from: offset(a, 0., 1.4, 0.),
                    to: offset(b, 0., 1., 0.),
                    rgb,
                },
            ));
        }
    }
}
