//! Simulation logic and [`Slice`] implementation for `slice-factions`.

mod bounty;
mod dispatch;
mod hydration;
mod megacorp;
mod raids;

pub use lib_factions_contract::async_pool::{AbstractBaseSnapshot, AsyncFactionPool};

use std::sync::Arc;

use chromaturm_slice_sdk::{
    ContractTopic, CoreEvent, ElementRegistration, EntityId, EventTopic, RawTypedStore, Slice,
    SliceError, Snapshot, TAG_ACTOR_PAWN, TickOutput, TypedStore, WorldQuery,
    decode_contract_commands, decode_contract_events,
};
use lib_factions_contract::{
    AmbushRescueInTransitCmd, AttemptVaultBruteHackCmd, BaseHydratedEvent, BaseHydrationState,
    BountyPostedEvent, BountyTargetCapturedEvent, BountyTransitAmbushRescuedEvent,
    BountyTurnInRejectedEvent, BountyTurnedInEvent, BreakoutCompletedEvent, BreakoutCutFreeCmd,
    BreakoutState, CameraIdEvaluatedEvent, CancelBountyCmd, CaptureBountyTargetCmd,
    CompleteRescueQuestCmd, DemoteNpcToAbstractSimCmd, EvaluateCameraIdCmd, FACTIONS_SUMMARY_KEY,
    FactionBountyPulseEvent, GenerateMegacorpWorldCmd, KeystickAcquiredEvent, LootBossKeystickCmd,
    NpcBoundaryCrossedEvent, NpcSimTier, PostBountyCmd, PromoteNpcToFullSimCmd,
    RaidDispatchedEvent, RaidDoctrine, RegisterBossArchetypeCmd, RegisterBountyKioskCmd,
    RegisterFactionBaseCmd, RegisterFactionCmd, ReportStarterThugCallInCmd,
    RequestBaseHydrationCmd, RescueQuestCompletedEvent, RescueQuestGeneratedEvent,
    SubmitBountyAtKioskCmd, TriggerRaidCheckCmd, UnlockVaultWithKeystickCmd, VaultUnsealedEvent,
};
use lib_provenance_contract::{ProvenanceEventKind, RecordProvenanceCmd};
use lib_render_desc::elbow_blade_attachment;
use lib_stat_contract::SetRigAttachmentCmd;
use lib_worldgen_contract::{FogRevealedEvent, HaloBufferUpdatedEvent};

use crate::SLICE_ID;
use crate::content;
use crate::state::{FactionBaseRecord, FactionRecord, FactionsState, NpcTierRecord};
use crate::ui::project_factions_panel;

/// Default palette material IDs for the starter low-tier `ElbowBlade` rig attachment.
const ELBOW_BLADE_MOUNT_MAT: u16 = 2;
const ELBOW_BLADE_EDGE_MAT: u16 = 5;

/// Uniform vertical slice implementing Issues #57 & #72 (Public Bounty Network, Two-Path
/// Megacorp Basement Breaches, Megaguards, 4+ Open Boss Archetypes, Breakout Starter,
/// Persistent Async Faction Bases, and Bidirectional NPC Boundary Crossing).
#[derive(Debug)]
pub struct FactionsSlice {
    state: FactionsState,
    async_pool: AsyncFactionPool,
}

impl Default for FactionsSlice {
    fn default() -> Self {
        Self::new()
    }
}

impl FactionsSlice {
    pub fn new() -> Self {
        Self {
            state: FactionsState::new(),
            async_pool: AsyncFactionPool::default(),
        }
    }

    /// Configures the 3 captive starter pawns and the starter `ElbowBlade` holder explicitly.
    pub fn configure_breakout_captives(&mut self, captives: Vec<EntityId>, blade_holder: EntityId) {
        self.state.captive_pawns = captives;
        self.state.elbow_blade_holder = Some(blade_holder);
        self.state.elbow_blade_mounted = false;
    }

    pub fn state(&self) -> &FactionsState {
        &self.state
    }

    pub fn async_worker_count(&self) -> usize {
        self.async_pool.worker_count()
    }

    fn handle_register_faction(&mut self, cmd: RegisterFactionCmd) {
        let active_raid_count = self
            .state
            .factions
            .get(&cmd.faction_id)
            .map_or(0, |f| f.active_raid_count);
        self.state.factions.insert(
            cmd.faction_id,
            FactionRecord {
                id: cmd.faction_id,
                name: cmd.name,
                kind: cmd.kind,
                active_raid_count,
                base_id: cmd.base_id,
            },
        );
    }

    fn handle_register_base(&mut self, cmd: RegisterFactionBaseCmd) {
        if !cmd.bounds.is_valid() {
            return;
        }
        let tier = match cmd.initial_hydration {
            BaseHydrationState::AbstractDormant => NpcSimTier::AbstractAsync,
            BaseHydrationState::HaloPreGenerated | BaseHydrationState::FullyHydrated => {
                NpcSimTier::FullFidelity
            }
        };
        let mut deduped_garrison = Vec::with_capacity(cmd.garrison_ids.len());
        for garrison_id in cmd.garrison_ids {
            if !deduped_garrison.contains(&garrison_id) {
                deduped_garrison.push(garrison_id);
            }
        }
        for &garrison_id in &deduped_garrison {
            self.state.npc_tiers.insert(
                garrison_id,
                NpcTierRecord {
                    entity_id: garrison_id,
                    tier,
                    faction_id: Some(cmd.faction_id),
                    home_base_id: Some(cmd.base_id),
                    last_known_pos: cmd.bounds.entry_point,
                },
            );
        }
        if let Some(faction) = self.state.factions.get_mut(&cmd.faction_id) {
            faction.base_id = Some(cmd.base_id);
        }
        self.state.bases.insert(
            cmd.base_id,
            FactionBaseRecord {
                id: cmd.base_id,
                faction_id: cmd.faction_id,
                bounds: cmd.bounds,
                hydration_state: cmd.initial_hydration,
                garrison_ids: deduped_garrison,
                supplies: cmd.supplies,
                morale: cmd.morale,
                raid_readiness: cmd.raid_readiness,
            },
        );
    }

    fn handle_breakout_cut_free(
        &mut self,
        cmd: BreakoutCutFreeCmd,
        query: &dyn WorldQuery,
        out: &mut TickOutput,
    ) {
        if self.state.breakout_state == BreakoutState::Free
            || self.state.elbow_blade_durability == 0
        {
            return;
        }
        if self.state.elbow_blade_holder.is_none() {
            self.state.elbow_blade_holder = Some(cmd.actor_id);
        }
        if self.state.captive_pawns.is_empty() {
            let mut pawns: Vec<EntityId> = query.entities_with_tag(TAG_ACTOR_PAWN);
            if !pawns.contains(&cmd.actor_id) {
                pawns.insert(0, cmd.actor_id);
            }
            pawns.truncate(3);
            self.state.captive_pawns = pawns;
        }

        self.state.elbow_blade_durability = self.state.elbow_blade_durability.saturating_sub(1);
        self.state.breakout_state = BreakoutState::Free;

        if !self.state.elbow_blade_mounted
            && let Some(holder) = self.state.elbow_blade_holder
        {
            out.push_contract_command(&SetRigAttachmentCmd::new(
                holder,
                elbow_blade_attachment(ELBOW_BLADE_MOUNT_MAT, ELBOW_BLADE_EDGE_MAT),
            ));
            self.state.elbow_blade_mounted = true;
        }

        out.push_contract_command(&RecordProvenanceCmd::new(
            cmd.actor_id,
            ProvenanceEventKind::Custom,
            "Cut captive restraints free using low-tier Elbow Blade",
        ));

        out.push_contract_event(&BreakoutCompletedEvent {
            actor_id: cmd.actor_id,
            freed_pawn_ids: self.state.captive_pawns.clone(),
            remaining_blade_durability: self.state.elbow_blade_durability,
        });
    }

    fn step_dormant_bases_async(&mut self, tick: u64) {
        let batch: Vec<AbstractBaseSnapshot> = self
            .state
            .bases
            .values()
            .filter(|b| b.hydration_state == BaseHydrationState::AbstractDormant)
            .map(|b| {
                let (doctrine, _cnt, highest) = self.state.faction_bounty_doctrine(b.faction_id);
                AbstractBaseSnapshot {
                    base_id: b.id,
                    faction_id: b.faction_id,
                    active_bounty_credits: highest,
                    doctrine: if self.state.factions.contains_key(&b.faction_id) {
                        doctrine
                    } else {
                        RaidDoctrine::Peaceful
                    },
                    garrison_count: b.garrison_ids.len() as u32,
                    supplies: b.supplies,
                    morale: b.morale,
                    raid_readiness: b.raid_readiness,
                }
            })
            .collect();

        if batch.is_empty() {
            return;
        }

        let req_id = self.state.allocate_async_request_id();
        self.async_pool.submit_batch(tick, req_id, Arc::new(batch));
        let results = self.async_pool.drain_all_blocking();
        for res in results {
            if let Some(base) = self.state.bases.get_mut(&res.base_id) {
                base.supplies = res.supplies;
                base.morale = res.morale;
                base.raid_readiness = res.raid_readiness;
            }
        }
        self.state.abstract_async_ticks = self.state.abstract_async_ticks.saturating_add(1);
    }

    fn publish_state_and_hud(&mut self, store: &mut dyn RawTypedStore, out: &mut TickOutput) {
        let snap = self.state.summary_snapshot();
        if self.state.last_published_summary.as_ref() != Some(&snap) {
            let _ = store.set(FACTIONS_SUMMARY_KEY, &snap);
            out.push_contract_command(&project_factions_panel(&snap));
            self.state.last_published_summary = Some(snap);
        }
    }
}

impl Slice for FactionsSlice {
    fn id(&self) -> &'static str {
        SLICE_ID
    }

    fn subscriptions(&self) -> &[EventTopic] {
        &[EventTopic::TickStarted, EventTopic::EntityLifecycle]
    }

    fn contract_subscriptions(&self) -> &[ContractTopic] {
        const SUBS: &[ContractTopic] = &[
            ContractTopic::of::<FogRevealedEvent>(),
            ContractTopic::of::<HaloBufferUpdatedEvent>(),
        ];
        SUBS
    }

    fn published_contracts(&self) -> &[ContractTopic] {
        const PUBLISHED: &[ContractTopic] = &[
            ContractTopic::of::<lib_intel_contract::GuardReserved>(),
            ContractTopic::of::<RaidDispatchedEvent>(),
            ContractTopic::of::<BreakoutCompletedEvent>(),
            ContractTopic::of::<BaseHydratedEvent>(),
            ContractTopic::of::<NpcBoundaryCrossedEvent>(),
            ContractTopic::of::<BountyPostedEvent>(),
            ContractTopic::of::<BountyTargetCapturedEvent>(),
            ContractTopic::of::<BountyTransitAmbushRescuedEvent>(),
            ContractTopic::of::<BountyTurnedInEvent>(),
            ContractTopic::of::<BountyTurnInRejectedEvent>(),
            ContractTopic::of::<RescueQuestGeneratedEvent>(),
            ContractTopic::of::<RescueQuestCompletedEvent>(),
            ContractTopic::of::<CameraIdEvaluatedEvent>(),
            ContractTopic::of::<FactionBountyPulseEvent>(),
            ContractTopic::of::<VaultUnsealedEvent>(),
            ContractTopic::of::<KeystickAcquiredEvent>(),
        ];
        PUBLISHED
    }

    fn handled_contract_commands(&self) -> &[ContractTopic] {
        const COMMANDS: &[ContractTopic] = &[
            ContractTopic::of_command::<RegisterFactionCmd>(),
            ContractTopic::of_command::<lib_intel_contract::ReserveGuard>(),
            ContractTopic::of_command::<RegisterFactionBaseCmd>(),
            ContractTopic::of_command::<TriggerRaidCheckCmd>(),
            ContractTopic::of_command::<BreakoutCutFreeCmd>(),
            ContractTopic::of_command::<RequestBaseHydrationCmd>(),
            ContractTopic::of_command::<PromoteNpcToFullSimCmd>(),
            ContractTopic::of_command::<DemoteNpcToAbstractSimCmd>(),
            ContractTopic::of_command::<PostBountyCmd>(),
            ContractTopic::of_command::<CancelBountyCmd>(),
            ContractTopic::of_command::<RegisterBountyKioskCmd>(),
            ContractTopic::of_command::<CaptureBountyTargetCmd>(),
            ContractTopic::of_command::<AmbushRescueInTransitCmd>(),
            ContractTopic::of_command::<SubmitBountyAtKioskCmd>(),
            ContractTopic::of_command::<CompleteRescueQuestCmd>(),
            ContractTopic::of_command::<ReportStarterThugCallInCmd>(),
            ContractTopic::of_command::<EvaluateCameraIdCmd>(),
            ContractTopic::of_command::<RegisterBossArchetypeCmd>(),
            ContractTopic::of_command::<GenerateMegacorpWorldCmd>(),
            ContractTopic::of_command::<AttemptVaultBruteHackCmd>(),
            ContractTopic::of_command::<LootBossKeystickCmd>(),
            ContractTopic::of_command::<UnlockVaultWithKeystickCmd>(),
        ];
        COMMANDS
    }

    fn registered_elements(&self) -> Vec<ElementRegistration> {
        content::registered_elements()
    }

    fn on_tick(
        &mut self,
        tick: u64,
        events: &[CoreEvent],
        query: &dyn WorldQuery,
        store: &mut dyn RawTypedStore,
    ) -> TickOutput {
        let mut out = TickOutput::new();

        for event in events {
            if let CoreEvent::EntityDespawned(dead) = event {
                hydration::handle_entity_despawned(&mut self.state, *dead);
            }
        }

        if !self.state.elbow_blade_mounted {
            if self.state.elbow_blade_holder.is_none() {
                let pawns = query.entities_with_tag(TAG_ACTOR_PAWN);
                if let Some(&first) = pawns.first() {
                    self.state.elbow_blade_holder = Some(first);
                    if self.state.captive_pawns.is_empty() {
                        self.state.captive_pawns = pawns.into_iter().take(3).collect();
                    }
                }
            }
            if let Some(holder) = self.state.elbow_blade_holder {
                out.push_contract_command(&SetRigAttachmentCmd::new(
                    holder,
                    elbow_blade_attachment(ELBOW_BLADE_MOUNT_MAT, ELBOW_BLADE_EDGE_MAT),
                ));
                self.state.elbow_blade_mounted = true;
            }
        }

        dispatch::dispatch_contract_commands(self, tick, events, query, store, &mut out);

        for request in decode_contract_commands::<lib_intel_contract::ReserveGuard>(events)
            .into_iter()
            .flatten()
        {
            if let Some(base) = self
                .state
                .bases
                .get_mut(&lib_factions_contract::FactionBaseId(request.base))
                && let Some(index) = base.garrison_ids.iter().position(|id| *id == request.pawn)
            {
                base.garrison_ids.remove(index);
                out.push_contract_event(&lib_intel_contract::GuardReserved(request));
            }
        }

        let saw_fog_or_halo = !decode_contract_events::<FogRevealedEvent>(events).is_empty()
            || !decode_contract_events::<HaloBufferUpdatedEvent>(events).is_empty();
        if saw_fog_or_halo || !self.state.bases.is_empty() {
            hydration::sync_bases_with_fog_and_halo(&mut self.state, store, &mut out);
        }

        if events
            .iter()
            .any(|e| matches!(e, CoreEvent::TickStarted(_)))
        {
            self.step_dormant_bases_async(tick);
        }

        for cmd in decode_contract_commands::<TriggerRaidCheckCmd>(events)
            .into_iter()
            .flatten()
        {
            raids::handle_trigger_raid_check(&mut self.state, cmd, &mut out);
        }

        self.publish_state_and_hud(store, &mut out);
        out
    }

    fn save(&self) -> Result<Snapshot, SliceError> {
        self.state.save_state()
    }

    fn load(&mut self, snapshot: Snapshot) -> Result<(), SliceError> {
        self.state.load_state(snapshot)
    }
}
