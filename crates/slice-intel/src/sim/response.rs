use super::*;
use lib_transit_contract::{DispatchTransitVehicleCmd, TransitMission, VehicleKind};
use lib_transport_contract::SetMoveTarget;
use lib_worldgen_contract::RevealFogCmd;

fn center(p: VoxelPos) -> Vec3 {
    Vec3::new(p.x as f32 + 0.5, p.y as f32, p.z as f32 + 0.5)
}
impl IntelSlice {
    pub(super) fn post_bounty(&self, f: &mut Frame<'_>, id: EntityId, amount_credits: u32) {
        if let Some(&fid) = self.faction.get(&id) {
            f.out.push_contract_command(&PostBountyCmd {
                issuer_faction: FactionId(fid),
                target_pawn: id,
                target_faceplate_id: None,
                amount_credits,
                condition: BountyCondition::Alive,
                reason: LocalizedText::key("intel.alert").wire(),
            });
        }
    }
    pub(super) fn extract(&mut self, f: &mut Frame<'_>, id: EntityId) {
        let mut found = false;
        for b in &f.factions.bases {
            if self.faction.get(&id) == Some(&b.faction_id.0) {
                f.out
                    .push_contract_command(&RevealFogCmd::new(b.bounds.entry_point, 2));
                found = true;
            }
        }
        self.label(
            f,
            id,
            if found {
                "intel.revealed"
            } else {
                "intel.empty"
            },
        );
    }
    pub(super) fn report(&mut self, f: &mut Frame<'_>, id: EntityId, p: Vec3, lure: bool) {
        if !lure {
            self.post_bounty(f, id, DEFAULT_STARTER_CALLIN_BOUNTY_CREDITS);
        }
        self.contacts.insert(id);
        self.label(f, id, "intel.alert");
        let Some(&fid) = self.faction.get(&id) else {
            return;
        };
        let available = |e: &EntityId| {
            *e != id
                && !self.captive.contains_key(e)
                && !self.travelling.contains_key(e)
                && !self.responses.iter().any(|r| r.squad.contains(e))
                && self.faction.get(e) == Some(&fid)
                && f.q.entity_has_tag(*e, "faction_npc")
                && f.functional(*e)
        };
        let mut squad = Vec::new();
        if !lure {
            // Hydration alone does not release a guard from the garrison.
            // Every base member must still pass through the reservation handshake.
            let local = |e: &EntityId| {
                !f.factions.bases.iter().any(|b| b.garrison_ids.contains(e)) && available(e)
            };
            let near = f.q.entities_in_radius_with_tag(p, 18., "faction_npc");
            if let Some(receiver) = near
                .into_iter()
                .filter(local)
                .filter_map(|e| Some((e, pos(f.q, e)?)))
                .filter(|(_, a)| {
                    !f.factions.bases.iter().any(|b| {
                        b.hydration_state == BaseHydrationState::AbstractDormant
                            && b.bounds.contains_voxel(cell(*a))
                    }) && room(f.q, *a) != room(f.q, p)
                })
                .min_by(|a, b| a.1.distance(p).total_cmp(&b.1.distance(p)))
            {
                squad.push(receiver.0);
                squad.extend(
                    f.q.entities_in_radius_with_tag(receiver.1, 5., "faction_npc")
                        .into_iter()
                        .filter(local)
                        .filter(|e| *e != receiver.0)
                        .take(2),
                );
            }
        }
        let mut origin = None;
        if squad.is_empty() {
            for base in f.factions.bases.iter().filter(|b| {
                b.faction_id.0 == fid && center(b.bounds.entry_point).distance(p) < 256.
            }) {
                squad.extend(
                    base.garrison_ids
                        .iter()
                        .copied()
                        .filter(available)
                        .filter(|&e| pos(f.q, e).is_some())
                        .take(if lure { 2 } else { 4 }),
                );
                if !squad.is_empty() {
                    origin = Some(base.id.0);
                    break;
                }
            }
        }
        if squad.is_empty() {
            return;
        }
        self.serial += 1;
        if let Some(base) = origin {
            for &pawn in &squad {
                f.out.push_contract_command(&ReserveGuard {
                    pawn,
                    base,
                    ticket: self.serial,
                });
            }
        }
        self.contacts.extend(&squad);
        self.label(f, id, "intel.incoming");
        self.responses.push(Response {
            ready: f.tick + 30,
            squad,
            faction: fid,
            goal: p,
            base: origin,
            ticket: self.serial,
            air: self.tier(f, id) == 2,
        });
    }
    pub(super) fn transport(&mut self, f: &mut Frame<'_>) {
        self.travelling.retain(|&entity_id, j| {
            if j.expires > f.tick {
                return true;
            }
            f.out.push_contract_command(&DemoteNpcToAbstractSimCmd {
                entity_id,
                base_id: FactionBaseId(j.base),
            });
            false
        });
        for mut r in std::mem::take(&mut self.responses) {
            if r.ready > f.tick {
                self.responses.push(r);
                continue;
            }
            r.squad.retain(|&id| {
                if r.base.is_some() && self.reserved.remove(&id) != Some(r.ticket) {
                    return false;
                }
                !self.captive.contains_key(&id) && pos(f.q, id).is_some() && f.functional(id)
            });
            if r.squad.is_empty() {
                continue;
            }
            if let Some(base) = r.base {
                for &id in &r.squad {
                    self.travelling.insert(
                        id,
                        Journey {
                            faction: r.faction,
                            target: r.goal,
                            base,
                            vehicle: None,
                            expires: f.tick + 8,
                        },
                    );
                }
                f.out.push_contract_command(&DispatchTransitVehicleCmd {
                    vehicle_id: None,
                    kind: if r.air {
                        VehicleKind::RaiderHoverVan
                    } else {
                        VehicleKind::GangTruck
                    },
                    lane_id: None,
                    mission: TransitMission::RaiderArrival,
                    target_drop_x: Some(r.goal.x),
                    passenger_ids: r.squad,
                });
            } else {
                for entity in r.squad {
                    f.out.push_contract_command(&SetMoveTarget {
                        entity,
                        target: r.goal,
                    });
                }
            }
        }
    }
    pub(super) fn receive(&mut self, f: &mut Frame<'_>, events: &[CoreEvent]) {
        for GuardReserved(req) in decode_contract_events::<GuardReserved>(events)
            .into_iter()
            .flatten()
        {
            if self
                .responses
                .iter()
                .any(|r| r.ticket == req.ticket && r.squad.contains(&req.pawn))
            {
                self.reserved.insert(req.pawn, req.ticket);
            }
        }
        for e in
            decode_contract_events::<lib_transit_contract::TransitVehicleDispatchedEvent>(events)
                .into_iter()
                .flatten()
        {
            if e.mission == TransitMission::RaiderArrival {
                for id in e.passenger_ids {
                    if let Some(j) = self.travelling.get_mut(&id)
                        && j.vehicle.is_none()
                    {
                        j.vehicle = Some(e.vehicle_id.0);
                        j.expires = f.tick + 2000;
                    }
                }
            }
        }
        for e in decode_contract_events::<NpcBoundaryCrossedEvent>(events)
            .into_iter()
            .flatten()
        {
            if e.direction == BoundaryDirection::DemoteToAbstract
                && self.memory.remove(&e.entity_id).is_some()
                && !self.captive.contains_key(&e.entity_id)
            {
                self.calls.remove(&e.entity_id);
                self.witnesses.remove(&e.entity_id);
                self.post_bounty(f, e.entity_id, DEFAULT_STARTER_CALLIN_BOUNTY_CREDITS);
            }
        }
        for e in decode_contract_events::<TransitPassengersDisembarkedEvent>(events)
            .into_iter()
            .flatten()
        {
            for entity in e.passenger_ids {
                if self
                    .travelling
                    .get(&entity)
                    .is_some_and(|j| j.vehicle == Some(e.vehicle_id.0))
                    && let Some(Journey {
                        faction: fid,
                        target,
                        ..
                    }) = self.travelling.remove(&entity)
                    && !self.captive.contains_key(&entity)
                    && pos(f.q, entity).is_some()
                {
                    let p = center(e.disembark_pos);
                    f.out.push_contract_command(&PromoteNpcToFullSimCmd {
                        entity_id: entity,
                        faction_id: Some(FactionId(fid)),
                        world_pos: e.disembark_pos,
                    });
                    f.out.push_command(CoreCommand::MoveEntity(MoveEntityCmd {
                        entity,
                        transform: Transform::from_xyz(p.x, p.y, p.z),
                    }));
                    f.out
                        .push_contract_command(&SetMoveTarget { entity, target });
                }
            }
        }
    }
}
