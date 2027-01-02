//! Simulation tick loop, Tier 4 command/event handlers, and `Slice` impl for `slice-pawn-identity`.

use chromaturm_slice_sdk::{
    ContractTopic, CoreEvent, CorePrimitive, ElementRegistration, EntityId, EventTopic,
    FallbackChain, RawTypedStore, SchemaTyped, Slice, SliceError, Snapshot, TAG_ACTOR_PAWN,
    TickOutput, TypedStore, WorldQuery, decode_contract_commands, decode_contract_events, fnv1a_64,
};
use lib_identity_contract::{
    CraftWorkshopFaceplateCmd, PAWN_IDENTITY_SUMMARY_KEY, PawnIdentityChangedEvent,
    RegisterRolePipCmd, SetPawnCallsignCmd, SetPawnFaceplateCmd, SetPawnPaletteCmd,
    SetPawnSilhouetteCmd, TAG_FACEPLATE_BACKDOOR_FREE, TAG_FACEPLATE_CONSUMER_STREET,
    TAG_FACEPLATE_FACTORY_BACKDOOR, TAG_FACEPLATE_MEGACORP_VAT, TAG_FACEPLATE_WORKSHOP_DIY,
    ToggleCallsignOverlayCmd, WorkshopFaceplateCraftedEvent, entity_pawn_identity_key,
};
use lib_provenance_contract::{
    JuryRigCompletedEvent, ProvenanceEventKind, RecordProvenanceCmd, entity_provenance_key,
};
use lib_render_desc::{FaceplateLineage, SILHOUETTE_GEAR_JURY_RIG_PROSTHETIC};
use lib_ui_contract::{UI_FOCUS_KEY, UiTreeUpdatedEvent};

use crate::content::{TagBatch, generate_initial_identity, workshop_faceplate_recipe_cmd};
use crate::state::PawnIdentitySlice;
use crate::ui;
use crate::{ELEMENT_MEGACORP_VAT_GRUNT, ELEMENT_WORKSHOP_FACEPLATE, SLICE_ID};

impl Slice for PawnIdentitySlice {
    fn id(&self) -> &'static str {
        SLICE_ID
    }

    fn registered_elements(&self) -> Vec<ElementRegistration> {
        vec![
            ElementRegistration::new(
                ELEMENT_WORKSHOP_FACEPLATE,
                FallbackChain::builder().floor(CorePrimitive::ItemGeneric),
            )
            .with_tag(TAG_FACEPLATE_WORKSHOP_DIY)
            .with_tag(TAG_FACEPLATE_BACKDOOR_FREE)
            .with_tag("salvage_craft"),
            ElementRegistration::new(
                ELEMENT_MEGACORP_VAT_GRUNT,
                FallbackChain::builder()
                    .prefer_tag("faction_npc")
                    .floor(CorePrimitive::ActorPawn),
            )
            .with_tag(TAG_ACTOR_PAWN)
            .with_tag("faction_npc")
            .with_tag("megacorp_vat")
            .with_tag("ranged"),
        ]
    }

    fn subscriptions(&self) -> &[EventTopic] {
        &[
            EventTopic::TickStarted,
            EventTopic::EntityLifecycle,
            EventTopic::SliceLifecycle,
        ]
    }

    fn published_contracts(&self) -> &[ContractTopic] {
        const PUBLISHED: &[ContractTopic] = &[
            ContractTopic::of::<PawnIdentityChangedEvent>(),
            ContractTopic::of::<WorkshopFaceplateCraftedEvent>(),
        ];
        PUBLISHED
    }

    fn contract_subscriptions(&self) -> &[ContractTopic] {
        const SUBS: &[ContractTopic] = &[
            ContractTopic::of::<JuryRigCompletedEvent>(),
            ContractTopic::of::<UiTreeUpdatedEvent>(),
        ];
        SUBS
    }

    fn handled_contract_commands(&self) -> &[ContractTopic] {
        const CMDS: &[ContractTopic] = &[
            ContractTopic::of_command::<SetPawnPaletteCmd>(),
            ContractTopic::of_command::<SetPawnFaceplateCmd>(),
            ContractTopic::of_command::<SetPawnSilhouetteCmd>(),
            ContractTopic::of_command::<SetPawnCallsignCmd>(),
            ContractTopic::of_command::<CraftWorkshopFaceplateCmd>(),
            ContractTopic::of_command::<ToggleCallsignOverlayCmd>(),
            ContractTopic::of_command::<RegisterRolePipCmd>(),
        ];
        CMDS
    }

    fn on_tick(
        &mut self,
        tick: u64,
        events: &[CoreEvent],
        query: &dyn WorldQuery,
        store: &mut dyn RawTypedStore,
    ) -> TickOutput {
        self.run_tick(tick, events, query, store)
    }

    fn save(&self) -> Result<Snapshot, SliceError> {
        self.save_snapshot()
    }

    fn load(&mut self, snapshot: Snapshot) -> Result<(), SliceError> {
        self.load_snapshot(snapshot)
    }
}

impl PawnIdentitySlice {
    fn ensure_identities_batch(
        &mut self,
        candidates: &[EntityId],
        query: &dyn WorldQuery,
        store: &dyn RawTypedStore,
    ) {
        let missing: Vec<EntityId> = candidates
            .iter()
            .copied()
            .filter(|id| !self.identities.contains_key(id))
            .collect();
        if missing.is_empty() {
            return;
        }
        let tags = TagBatch::fetch(query, &self.role_pips);
        let eligible: Vec<EntityId> = missing
            .into_iter()
            .filter(|id| !tags.excluded.contains(id))
            .collect();
        if eligible.is_empty() {
            return;
        }
        let provs = store.read_projections(eligible.iter().copied().map(entity_provenance_key));
        for (entity, prov) in eligible.into_iter().zip(provs) {
            if self.identities.contains_key(&entity) {
                continue;
            }
            let prov_name = prov
                .map(|p| p.display_name)
                .filter(|n| !n.trim().is_empty());
            let (snap, consumed_crew_slot) = generate_initial_identity(
                self.seed,
                entity,
                self.next_crew_slot,
                prov_name,
                &tags,
                &self.role_pips,
            );
            if consumed_crew_slot {
                self.next_crew_slot = self.next_crew_slot.saturating_add(1);
            }
            self.identities.insert(entity, snap);
            // Initial spawn: write snapshot to TypedStore without emitting a redundant
            // `PawnIdentityChangedEvent` (subscribers like `slice-anatomy` already react
            // to `EntitySpawned` and read `entity_pawn_identity_key(entity)` in the same tick).
            self.initial_flush.insert(entity);
        }
    }

    fn run_tick(
        &mut self,
        tick: u64,
        events: &[CoreEvent],
        query: &dyn WorldQuery,
        store: &mut dyn RawTypedStore,
    ) -> TickOutput {
        let mut out = TickOutput::new();
        let mut saw_tick_started = false;
        let mut ui_dirty = false;
        let mut has_jury_rig = false;
        let mut has_ui_updated = false;

        let jury_rig_id = ContractTopic::of::<JuryRigCompletedEvent>().interface_id;
        let ui_upd_id = ContractTopic::of::<UiTreeUpdatedEvent>().interface_id;

        let mut spawned_candidates: Vec<EntityId> = Vec::new();
        for ev in events {
            match ev {
                CoreEvent::TickStarted(_) => saw_tick_started = true,
                CoreEvent::EntitySpawned(spawned) => {
                    spawned_candidates.push(spawned.entity);
                }
                CoreEvent::EntityDespawned(id) => {
                    if self.identities.remove(id).is_some() {
                        self.dirty_entities.remove(id);
                        self.initial_flush.remove(id);
                        ui_dirty = true;
                    }
                }
                CoreEvent::SliceMounted(mounted_id) => {
                    if mounted_id == SLICE_ID {
                        self.recipe_registered = false;
                        self.bootstrapped = false;
                    }
                    self.last_panel_hash = 0;
                    self.last_callout_hash = 0;
                    ui_dirty = true;
                }
                CoreEvent::Contract(ev) if ev.interface_id == jury_rig_id => has_jury_rig = true,
                CoreEvent::Contract(ev) if ev.interface_id == ui_upd_id => has_ui_updated = true,
                _ => {}
            }
        }

        if !spawned_candidates.is_empty() {
            let live_pawns: std::collections::BTreeSet<EntityId> = query
                .entities_with_tag(TAG_ACTOR_PAWN)
                .into_iter()
                .collect();
            spawned_candidates.retain(|id| live_pawns.contains(id));
            if !spawned_candidates.is_empty() {
                let prev_count = self.identities.len();
                self.ensure_identities_batch(&spawned_candidates, query, store);
                if prev_count < 16 || self.last_focused_pawn.is_none() {
                    ui_dirty = true;
                }
            }
        }

        if saw_tick_started && !self.recipe_registered {
            out.push_contract_command(&workshop_faceplate_recipe_cmd());
            self.recipe_registered = true;
        }

        if saw_tick_started && !self.bootstrapped {
            let live_pawns = query.entities_with_tag(TAG_ACTOR_PAWN);
            self.ensure_identities_batch(&live_pawns, query, store);
            self.bootstrapped = true;
            ui_dirty = true;
        }

        // Process Tier 4 commands.
        for cmd in decode_contract_commands::<RegisterRolePipCmd>(events)
            .into_iter()
            .flatten()
        {
            if let Some(existing) = self.role_pips.iter_mut().find(|r| r.tag == cmd.def.tag) {
                *existing = cmd.def;
            } else {
                self.role_pips.insert(0, cmd.def);
            }
            let tags = TagBatch::fetch(query, &self.role_pips);
            for (&entity, id) in &mut self.identities {
                let updated = tags.resolve_role_pip(entity, &self.role_pips);
                if id.role_pip != updated {
                    id.role_pip = updated;
                    self.dirty_entities.insert(entity);
                }
            }
            ui_dirty = true;
        }

        for cmd in decode_contract_commands::<SetPawnPaletteCmd>(events)
            .into_iter()
            .flatten()
        {
            self.ensure_identities_batch(&[cmd.entity], query, store);
            if let Some(id) = self.identities.get_mut(&cmd.entity) {
                id.palette = cmd.palette;
                self.dirty_entities.insert(cmd.entity);
                ui_dirty = true;
            }
        }

        for cmd in decode_contract_commands::<SetPawnFaceplateCmd>(events)
            .into_iter()
            .flatten()
        {
            self.ensure_identities_batch(&[cmd.entity], query, store);
            if let Some(id) = self.identities.get_mut(&cmd.entity) {
                id.lineage = cmd.lineage;
                id.consumer_chassis = cmd.consumer_chassis;
                id.glyph = cmd.glyph;
                id.mod_flags = cmd.mod_flags;
                id.crafted_by = cmd.crafted_by;
                if !cmd.metadata_tags.is_empty() {
                    id.metadata_tags = cmd.metadata_tags;
                } else {
                    for stale in [
                        TAG_FACEPLATE_MEGACORP_VAT,
                        TAG_FACEPLATE_CONSUMER_STREET,
                        TAG_FACEPLATE_WORKSHOP_DIY,
                        TAG_FACEPLATE_BACKDOOR_FREE,
                        TAG_FACEPLATE_FACTORY_BACKDOOR,
                    ] {
                        id.metadata_tags.remove(stale);
                    }
                    match cmd.lineage {
                        FaceplateLineage::MegacorpVat => {
                            id.metadata_tags.insert(TAG_FACEPLATE_MEGACORP_VAT.into());
                            id.metadata_tags
                                .insert(TAG_FACEPLATE_FACTORY_BACKDOOR.into());
                        }
                        FaceplateLineage::ConsumerStreet => {
                            id.metadata_tags
                                .insert(TAG_FACEPLATE_CONSUMER_STREET.into());
                        }
                        FaceplateLineage::WorkshopDiy => {
                            id.metadata_tags.insert(TAG_FACEPLATE_WORKSHOP_DIY.into());
                            id.metadata_tags.insert(TAG_FACEPLATE_BACKDOOR_FREE.into());
                        }
                    }
                }
                self.dirty_entities.insert(cmd.entity);
                ui_dirty = true;
            }
        }

        for cmd in decode_contract_commands::<SetPawnSilhouetteCmd>(events)
            .into_iter()
            .flatten()
        {
            self.ensure_identities_batch(&[cmd.entity], query, store);
            if let Some(id) = self.identities.get_mut(&cmd.entity) {
                id.silhouette = cmd.silhouette.clamped();
                self.dirty_entities.insert(cmd.entity);
                ui_dirty = true;
            }
        }

        for cmd in decode_contract_commands::<SetPawnCallsignCmd>(events)
            .into_iter()
            .flatten()
        {
            self.ensure_identities_batch(&[cmd.entity], query, store);
            if let Some(id) = self.identities.get_mut(&cmd.entity) {
                id.callsign = cmd.callsign.trim().to_string();
                self.dirty_entities.insert(cmd.entity);
                ui_dirty = true;
            }
        }

        for cmd in decode_contract_commands::<CraftWorkshopFaceplateCmd>(events)
            .into_iter()
            .flatten()
        {
            self.ensure_identities_batch(&[cmd.crafter, cmd.target], query, store);
            let crafter_name = self
                .identities
                .get(&cmd.crafter)
                .map(|c| c.callsign.clone())
                .unwrap_or_else(|| format!("Pawn #{}", cmd.crafter.to_u64()));
            if let Some(target_id) = self.identities.get_mut(&cmd.target) {
                target_id.lineage = FaceplateLineage::WorkshopDiy;
                target_id.glyph = cmd.glyph;
                target_id.mod_flags = cmd.mod_flags;
                target_id.crafted_by = Some(crafter_name.clone());
                target_id
                    .metadata_tags
                    .remove(TAG_FACEPLATE_FACTORY_BACKDOOR);
                target_id
                    .metadata_tags
                    .insert(TAG_FACEPLATE_WORKSHOP_DIY.into());
                target_id
                    .metadata_tags
                    .insert(TAG_FACEPLATE_BACKDOOR_FREE.into());
                self.dirty_entities.insert(cmd.target);
                ui_dirty = true;

                // Record `#31` provenance ("Crafted by [Pawn]").
                out.push_contract_command(&RecordProvenanceCmd::new(
                    cmd.target,
                    ProvenanceEventKind::Custom,
                    format!("Workshop DIY Faceplate crafted by {crafter_name}"),
                ));
                out.push_contract_event(&WorkshopFaceplateCraftedEvent {
                    crafter: cmd.crafter,
                    target: cmd.target,
                    crafter_name,
                    glyph: cmd.glyph,
                });
            }
        }

        for cmd in decode_contract_commands::<ToggleCallsignOverlayCmd>(events)
            .into_iter()
            .flatten()
        {
            if self.callout_mode != cmd.mode {
                self.callout_mode = cmd.mode;
                self.last_callout_hash = 0;
                ui_dirty = true;
            }
        }

        // React to `#31` jury-rigged prosthetics by enabling visible industrial prosthetic silhouette.
        if has_jury_rig {
            for ev in decode_contract_events::<JuryRigCompletedEvent>(events)
                .into_iter()
                .flatten()
            {
                if let Some(id) = self.identities.get_mut(&ev.pawn) {
                    id.silhouette.gear_flags |= SILHOUETTE_GEAR_JURY_RIG_PROSTHETIC;
                    self.dirty_entities.insert(ev.pawn);
                    ui_dirty = true;
                }
            }
        }

        // Flush initial spawn snapshots in deterministic staggered cohorts (up to 16/tick).
        // Normal spawns (<= 16 pawns) flush immediately on the same tick without redundant
        // change events; mass-spawn waves (> 16 pawns in one tick) defer their first cohort
        // by one tick so they do not stack KV write bytes onto the spawn-wave peak tick.
        const INITIAL_FLUSH_COHORT: usize = 16;
        let mass_spawn_tick = spawned_candidates.len() > INITIAL_FLUSH_COHORT;
        let just_spawned_set: std::collections::BTreeSet<EntityId> =
            spawned_candidates.into_iter().collect();
        let mut flushed_initial = 0usize;
        while !mass_spawn_tick && flushed_initial < INITIAL_FLUSH_COHORT {
            let Some(entity) = self.initial_flush.pop_first() else {
                break;
            };
            if self.dirty_entities.contains(&entity) {
                continue;
            }
            if let Some(snap) = self.identities.get(&entity)
                && store.set(entity_pawn_identity_key(entity), snap).is_ok()
            {
                flushed_initial += 1;
                // Entities deferred from an earlier mass-spawn tick notify subscribers now;
                // entities flushed on their spawn tick are already read by `slice-anatomy`
                // during `EntitySpawned`.
                if !just_spawned_set.contains(&entity) {
                    out.push_contract_event(&PawnIdentityChangedEvent {
                        entity,
                        lineage: snap.lineage,
                        backdoor_free: snap.is_backdoor_free(),
                    });
                }
            }
        }

        // Flush mutated per-pawn snapshots to `TypedStore` and notify subscribers (e.g. `slice-anatomy`).
        let dirty = core::mem::take(&mut self.dirty_entities);
        for entity in dirty {
            if let Some(snap) = self.identities.get(&entity)
                && store.set(entity_pawn_identity_key(entity), snap).is_ok()
            {
                out.push_contract_event(&PawnIdentityChangedEvent {
                    entity,
                    lineage: snap.lineage,
                    backdoor_free: snap.is_backdoor_free(),
                });
            }
        }

        // Publish summary snapshot on change (skipped on mass-spawn burst tick to avoid
        // stacking KV bytes onto the spawn-wave peak; published on the next tick).
        if !mass_spawn_tick {
            let summary = self.build_summary();
            let summary_hash = fnv1a_64(&summary.encode());
            if self.last_summary_hash != summary_hash
                && store.set(PAWN_IDENTITY_SUMMARY_KEY, &summary).is_ok()
            {
                self.last_summary_hash = summary_hash;
            }
        }

        // Sync vertical `IDENTITY` HUD panel + world-space callouts.
        let focus_from_event = if has_ui_updated {
            decode_contract_events::<UiTreeUpdatedEvent>(events)
                .into_iter()
                .flatten()
                .last()
                .and_then(|e| e.selected_pawn)
        } else {
            None
        };
        let focused = focus_from_event
            .or_else(|| {
                store
                    .get(UI_FOCUS_KEY)
                    .ok()
                    .flatten()
                    .and_then(|f| f.selected_pawn)
            })
            .or_else(|| self.identities.keys().next().copied());

        if focused != self.last_focused_pawn {
            self.last_focused_pawn = focused;
            ui_dirty = true;
        }
        if ui_dirty {
            ui::sync_identity_panel(self, focused, &mut out);
        }
        if !mass_spawn_tick && (ui_dirty || (saw_tick_started && tick % 4 == 1)) {
            ui::sync_identity_callouts(self, focused, query, store, &mut out);
        }

        out
    }
}
