use super::*;

impl IntelSlice {
    /// Lifecycle events carry transforms. Keep these for projections and query
    /// the host only for spatial candidates, line of sight, or unknown entities.
    pub(crate) fn position(&self, q: &dyn WorldQuery, id: EntityId) -> Option<Vec3> {
        self.positions.get(&id).copied().or_else(|| pos(q, id))
    }
    pub(super) fn spatial(&mut self, f: &Frame<'_>, events: &[CoreEvent]) -> BTreeSet<EntityId> {
        let q = f.q;
        let mut dirty = BTreeSet::new();
        let mut metadata = std::collections::BTreeMap::new();
        let mut locations = Vec::new();
        for e in events {
            match e {
                CoreEvent::EntitySpawned(e) => {
                    let id = e.entity;
                    let p = e.transform.position;
                    let tags = metadata
                        .entry(&e.element_id)
                        .or_insert_with(|| q.entity_metadata(id).tags);
                    let tag = |key: &str| {
                        if tags.is_empty() {
                            q.entity_has_tag(id, key)
                        } else {
                            tags.iter().any(|t| t == key)
                        }
                    };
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
                    if tag("signal_jammer") {
                        let z = room(q, p);
                        self.devices.insert(id, z);
                        self.zones.entry(z).or_default().jammer = true;
                    }
                    if tag("security_camera")
                        || (corp || tag("megacorp"))
                            && (tag("door")
                                || tag("corridor")
                                || tag("lobby")
                                || tag("vending_machine"))
                        || tag("door")
                            && (tag("syndicate") || tag("mercenary"))
                            && id.index.is_multiple_of(3)
                    {
                        self.positions.insert(id, p);
                        self.cameras.entry(id).or_default();
                        dirty.insert(id);
                    } else if tag("faction_npc") {
                        self.positions.insert(id, p);
                        self.observers.insert(id);
                        dirty.insert(id);
                    } else if tag(TAG_ACTOR_PAWN) && !tag("foreground_transit") {
                        self.positions.insert(id, p);
                        if tag("cyberdeck") || tag("netrunner") {
                            self.decks.insert(id);
                        }
                        self.players.insert(id);
                        locations.push((p, 10.));
                    }
                }
                CoreEvent::EntityMoved(e) => {
                    if let Some(p) = self.positions.get_mut(&e.entity) {
                        *p = e.to.position;
                    }
                    if self.players.contains(&e.entity) {
                        // One bounded host query covers both ends of a local move.
                        let from = e.from.position;
                        let to = e.to.position;
                        let step = from.distance(to);
                        if step < 2. {
                            locations.push((to, 10. + step));
                        } else {
                            locations.extend([(from, 10.), (to, 10.)]);
                        }
                    }
                    if self.observers.contains(&e.entity) || self.cameras.contains_key(&e.entity) {
                        self.witnesses.remove(&e.entity);
                        dirty.insert(e.entity);
                    }
                }
                CoreEvent::EntityDespawned(id) => {
                    self.positions.remove(id);
                    self.decks.remove(id);
                    self.observers.remove(id);
                    self.players.remove(id);
                    self.calls.remove(id);
                    self.cameras.remove(id);
                    self.unpowered.remove(id);
                    self.captive.remove(id);
                    self.contacts.remove(id);
                    self.muted.remove(id);
                    self.pending.remove(id);
                    self.tapped.remove(id);
                    self.cleared.remove(id);
                    self.reserved.remove(id);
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
        if !self.observers.is_empty() || !self.cameras.is_empty() {
            for (p, radius) in locations {
                dirty.extend(
                    q.entities_in_radius(p, radius)
                        .into_iter()
                        .filter(|id| self.observers.contains(id) || self.cameras.contains_key(id)),
                );
            }
        }
        if !self.observers.is_empty() {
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
                for id in q.entities_in_radius_with_tag(
                    Vec3::new(
                        e.0 as f32 * 8. + 4.,
                        e.1 as f32 * 8. + 4.,
                        e.2 as f32 * 8. + 4.,
                    ),
                    17.,
                    "faction_npc",
                ) {
                    self.witnesses.remove(&id);
                    dirty.insert(id);
                }
            }
        }
        dirty
    }
    pub(super) fn link_changed(&self, events: &[CoreEvent]) -> bool {
        events.iter().any(|e| match e {
            CoreEvent::EntityMoved(m) => {
                self.calls.contains_key(&m.entity)
                    || self.players.contains(&m.entity)
                        && (self.context.is_some()
                            || self
                                .calls
                                .values()
                                .any(|c| !c.captive && c.runner.is_none_or(|r| r == m.entity)))
            }
            CoreEvent::EntitySpawned(e) => self.players.contains(&e.entity),
            CoreEvent::EntityDespawned(_) | CoreEvent::VoxelChanged(_) => true,
            _ => false,
        }) || !decode_contract_events::<FirmwareInfectedEvent>(events).is_empty()
            || !decode_contract_events::<FirmwarePatchedEvent>(events).is_empty()
            || !decode_contract_events::<lib_inventory_contract::EntityLocationChangedEvent>(events)
                .is_empty()
    }
}
