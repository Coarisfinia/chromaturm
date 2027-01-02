use super::*;
use IntelCmd::*;
use lib_stat_contract::{ModifyStatCmd, tags::STABILITY};

impl IntelSlice {
    fn enqueue(&mut self, f: &mut Frame<'_>, id: EntityId) {
        if !self.jobs.is_empty() || self.muted.contains(&id) {
            return;
        }
        let Some(p) = pos(f.q, id) else { return };
        let Some(pawn) = self.runner(f, p) else {
            return;
        };
        self.serial += 1;
        let job = 0x6640_0000_0000_0000 + self.serial;
        self.pending.remove(&id);
        self.jobs.insert(job, id);
        f.out.push_contract_command(&AssignPawnJobCmd {
            pawn,
            spec: JobSpec {
                job_id: JobId(job),
                kind: JobKind::Hack,
                title: LocalizedText::key("intel.scramble").wire(),
                target_entity: Some(id),
                target_voxel: Some(cell(p)),
                required_work_ticks: 8,
                priority: JobPriority::HIGH,
                pre_task_hook_tag: None,
            },
        });
    }
    fn intake(&mut self, f: &mut Frame<'_>, id: EntityId, p: Vec3) {
        let zone = room(f.q, p);
        self.captive.insert(id, zone);
        self.witnesses.remove(&id);
        self.calls.remove(&id);
        self.start(f, id, p, true);
        if self.zones.get(&zone).is_some_and(|z| z.policy) {
            self.pending.insert(id);
        }
    }
    fn hack(&mut self, f: &mut Frame<'_>, id: EntityId, r: EntityId, cmd: IntelCmd) {
        let Some(p) = pos(f.q, id) else { return };
        if !player(f.q, r)
            || !f.functional(r)
            || !pos(f.q, r).is_some_and(|a| a.distance(p) <= 10. && f.q.has_line_of_sight(a, p))
        {
            return;
        }
        self.arc(
            f,
            r,
            id,
            match cmd {
                Blind(_) => [255, 140, 20],
                Spoof(_) => [20, 255, 255],
                Scramble(_) => [255, 70, 130],
                _ => [175, 105, 255],
            },
        );
        if self.roll() >= self.odds(f, id, r) {
            match self.roll() {
                0..=32 => {
                    f.out.push_contract_command(&ModifyStatCmd::for_body_part(
                        id,
                        BodyPartId::HoloFaceplate,
                        -BodyPartId::HoloFaceplate.max_hp(),
                    ));
                    self.muted.insert(id);
                    self.tapped.remove(&id);
                    self.label(f, id, "intel.fried");
                }
                33..=65 => {
                    f.out
                        .push_contract_command(&ModifyStatCmd::new(id, STABILITY, -40.));
                    self.label(f, id, "intel.unstable");
                }
                _ => self.report(f, id, p, false),
            }
            return;
        }
        match cmd {
            Scramble(_) => {
                self.muted.insert(id);
                self.tapped.remove(&id);
                self.calls.remove(&id);
                self.label(f, id, "intel.muted");
            }
            AllClear(_) => {
                self.calls.remove(&id);
                if self.cleared.insert(id)
                    && let Some(&fid) = self.faction.get(&id)
                    && let Some(bounty) = f
                        .factions
                        .open_bounties()
                        .into_iter()
                        .find(|b| b.issuer_faction == FactionId(fid))
                {
                    f.out.push_contract_command(&CancelBountyCmd {
                        bounty_id: bounty.id,
                    });
                }
                self.label(f, id, "intel.clear");
            }
            Tap(_) => {
                self.tapped.insert(id);
                self.extract(f, id);
            }
            Extract(_) => self.extract(f, id),
            Lure(_) => {
                self.calls.remove(&id);
                self.report(f, id, p, true);
            }
            _ => {}
        }
    }
    fn retry(&mut self, f: &Frame<'_>, z: VoxelPos) {
        let ids: Vec<_> = self
            .captive
            .iter()
            .filter_map(|(&id, &v)| (v == z).then_some(id))
            .collect();
        for id in ids {
            if let Some(p) = pos(f.q, id) {
                self.start(f, id, p, true);
            }
        }
    }
    fn designate(&mut self, f: &mut Frame<'_>, cmd: IntelCmd) {
        let site = self
            .context
            .take()
            .map(|(id, p)| id.and_then(|id| pos(f.q, id)).unwrap_or(p));
        match cmd {
            Link(id, fid) => {
                self.faction.insert(id, fid);
            }
            TogglePolicy(z) => {
                let a = self.zones.entry(z).or_default();
                a.policy = !a.policy;
            }
            InstallMesh(z) => {
                let Some(p) = site.filter(|&p| room(f.q, p) == z) else {
                    return;
                };
                if z.x == i32::MIN || self.zones.get(&z).is_some_and(|v| v.mesh) {
                    return;
                }
                let Some(copper) =
                    f.q.entities_in_radius_with_tag(p, 24., "copper_mesh")
                        .into_iter()
                        .min()
                else {
                    return;
                };
                let gap = VoxelPos::new(z.x.saturating_sub(1), z.y.saturating_add(1), cell(p).z);
                if f.q.get_voxel(gap) != 0 {
                    return;
                }
                f.out.push_command(CoreCommand::DespawnEntity(copper));
                f.out.push_command(CoreCommand::SetVoxel(SetVoxelCmd {
                    pos: gap,
                    material: lib_render_desc::slots::MAT_CATWALK_GRATE,
                }));
                self.lining.insert(gap, z);
                self.zones.entry(z).or_default().mesh = true;
            }
            InstallJammer(z) => {
                if let Some(p) = site.filter(|&p| room(f.q, p) == z)
                    && !self.zones.get(&z).is_some_and(|a| a.jammer)
                {
                    f.out.push_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
                        element_id: "slice_intel:jammer".into(),
                        transform: Transform::from_xyz(p.x, z.y as f32, p.z),
                        mesh: None,
                    }));
                }
            }
            Power(z, on) => {
                let a = self.zones.entry(z).or_default();
                let blocked = a.blocked();
                a.blackout = !on;
                if blocked && !a.blocked() {
                    self.retry(f, z);
                }
            }
            Blind(id) | Spoof(id) if self.cameras.contains_key(&id) => {
                if let Some(p) = pos(f.q, id)
                    && let Some(r) = self.runner(f, p)
                {
                    let spoof = matches!(cmd, Spoof(_));
                    self.wake.insert((f.tick + 120, id));
                    self.cameras.insert(id, (f.tick + 120, spoof));
                    self.arc(
                        f,
                        r,
                        id,
                        if spoof {
                            [20, 255, 255]
                        } else {
                            [255, 140, 20]
                        },
                    );
                }
            }
            Extract(id) | Tap(id) | AllClear(id) | Lure(id) | Scramble(id) => {
                if self.muted.contains(&id)
                    || if matches!(cmd, Extract(_)) {
                        !self.contacts.contains(&id) && !f.q.entity_has_tag(id, "team_lead")
                    } else {
                        !self.captive.contains_key(&id)
                    }
                {
                    return;
                }
                if matches!(cmd, Scramble(_)) {
                    self.pending.insert(id);
                } else if let Some(p) = pos(f.q, id)
                    && let Some(r) = self.runner(f, p)
                {
                    self.hack(f, id, r, cmd);
                }
            }
            _ => {}
        }
    }
    pub(super) fn custody(&mut self, f: &mut Frame<'_>, events: &[CoreEvent]) {
        for ev in events {
            match ev {
                CoreEvent::VoxelChanged(e)
                    if e.new_material != lib_render_desc::slots::MAT_CATWALK_GRATE =>
                {
                    if let Some(z) = self.lining.remove(&e.pos) {
                        self.zones.entry(z).or_default().mesh = false;
                        self.retry(f, z);
                    }
                }
                CoreEvent::EntityDespawned(id) => {
                    if let Some(z) = self.devices.remove(id)
                        && !self.devices.values().any(|&v| v == z)
                    {
                        self.zones.entry(z).or_default().jammer = false;
                        self.retry(f, z);
                    }
                }
                _ => {}
            }
        }
        for cmd in decode_contract_commands::<ViewportCmd>(events)
            .into_iter()
            .flatten()
        {
            self.context = match cmd {
                ViewportCmd::Context { entity, position } => Some((entity, position)),
                _ => None,
            };
        }
        for cmd in decode_contract_commands::<IntelCmd>(events)
            .into_iter()
            .flatten()
        {
            self.designate(f, cmd);
        }
        for e in decode_contract_events::<Incapacitated>(events)
            .into_iter()
            .flatten()
        {
            self.calls.remove(&e.pawn);
            self.witnesses.remove(&e.pawn);
            if !e.lethal
                && f.q.entity_has_tag(e.pawn, "faction_npc")
                && let Some(p) = pos(f.q, e.pawn)
            {
                if let Some(fid) = e.faction {
                    self.faction.insert(e.pawn, fid);
                }
                self.intake(f, e.pawn, p);
            }
        }
        for e in events {
            if let CoreEvent::EntityMoved(m) = e
                && let Some(&z) = self.captive.get(&m.entity)
                && room(f.q, m.to.position) != z
            {
                self.intake(f, m.entity, m.to.position);
            }
        }
        for e in decode_contract_events::<JobCancelledEvent>(events)
            .into_iter()
            .flatten()
        {
            if let Some(id) = self.jobs.remove(&e.job_id.0) {
                self.pending.insert(id);
            }
        }
        for e in decode_contract_events::<JobCompletedEvent>(events)
            .into_iter()
            .flatten()
        {
            if let Some(id) = self.jobs.remove(&e.job_id.0)
                && self.captive.contains_key(&id)
            {
                if self.runner(f, pos(f.q, id).unwrap_or_default()) == Some(e.pawn) {
                    self.hack(f, id, e.pawn, Scramble(id));
                } else {
                    self.pending.insert(id);
                }
            }
        }

        if self.jobs.is_empty() {
            for id in self.pending.clone() {
                self.enqueue(f, id);
                if !self.jobs.is_empty() {
                    break;
                }
            }
        }
    }
}
