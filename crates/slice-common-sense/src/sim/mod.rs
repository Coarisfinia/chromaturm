//! Simulation tick loop & `Slice` implementation for `slice-common-sense`.

mod opportunistic;

use chromaturm_slice_sdk::{
    ContractTopic, CoreEvent, EntityId, EventTopic, RawTypedStore, Slice, SliceContractCommand,
    SliceError, Snapshot, TickOutput, TypedStore, VoxelPos, WorldQuery, decode_contract_commands,
    decode_contract_events, fnv1a_64,
};
use lib_common_sense_contract::{
    COMMON_SENSE_SUMMARY_KEY, ConfigureCommonSenseCmd, HazardKind, OpportunisticPocketFillEvent,
    OpportunityRuleTriggeredEvent, RegisterOpportunityRuleCmd, RegisterPrepToolCmd,
    SetHazardTileCmd, ToolPrepExecutedEvent, UnregisterOpportunityRuleCmd,
};
use lib_inventory_contract::{ApplyShrinkCmd, StoreInContainerCmd};
use lib_jobs_contract::{
    CancelJobCmd, JobCancelledEvent, JobCompletedEvent, JobId, PreTaskOpportunityEvent,
};

use crate::SLICE_ID;
use crate::content::{ELEMENT_ACID_PUDDLE, ELEMENT_SHRINK_RAY, emit_hook_registration};
use crate::state::CommonSenseSlice;
use crate::ui::project_common_sense_panel;

impl Slice for CommonSenseSlice {
    fn id(&self) -> &'static str {
        SLICE_ID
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
            ContractTopic::of::<OpportunisticPocketFillEvent>(),
            ContractTopic::of::<ToolPrepExecutedEvent>(),
            ContractTopic::of::<OpportunityRuleTriggeredEvent>(),
        ];
        PUBLISHED
    }

    fn contract_subscriptions(&self) -> &[ContractTopic] {
        const SUBS: &[ContractTopic] = &[
            ContractTopic::of::<PreTaskOpportunityEvent>(),
            ContractTopic::of::<JobCompletedEvent>(),
            ContractTopic::of::<JobCancelledEvent>(),
        ];
        SUBS
    }

    fn handled_contract_commands(&self) -> &[ContractTopic] {
        const CMDS: &[ContractTopic] = &[
            ContractTopic::of_command::<ConfigureCommonSenseCmd>(),
            ContractTopic::of_command::<SetHazardTileCmd>(),
            ContractTopic::of_command::<RegisterPrepToolCmd>(),
            ContractTopic::of_command::<RegisterOpportunityRuleCmd>(),
            ContractTopic::of_command::<UnregisterOpportunityRuleCmd>(),
        ];
        CMDS
    }

    fn on_tick(
        &mut self,
        _tick: u64,
        events: &[CoreEvent],
        query: &dyn WorldQuery,
        store: &mut dyn RawTypedStore,
    ) -> TickOutput {
        let mut out = TickOutput::new();
        let mut saw_tick_started = false;

        for event in events {
            match event {
                CoreEvent::TickStarted(_) => saw_tick_started = true,
                CoreEvent::SliceMounted(mounted)
                    if mounted == SLICE_ID
                        || mounted == "slice-jobs"
                        || mounted == "slice-ui-base" =>
                {
                    if mounted == SLICE_ID || mounted == "slice-jobs" {
                        self.hook_registered = false;
                    }
                    self.last_emitted_ui_hash = None;
                }
                CoreEvent::SliceUnmounted(unmounted) => {
                    self.rules.retain(|_, r| r.owner_slice != *unmounted);
                }
                CoreEvent::EntitySpawned(ev) => {
                    if ev.element_id == ELEMENT_ACID_PUDDLE {
                        let pos = VoxelPos::new(
                            ev.transform.position.x.floor() as i32,
                            ev.transform.position.y.floor() as i32,
                            ev.transform.position.z.floor() as i32,
                        );
                        self.hazard_entities.insert(ev.entity, pos);
                    } else if ev.element_id == ELEMENT_SHRINK_RAY {
                        self.prep_tools
                            .insert(ev.entity, self.config.shrink_ray_target_scale);
                    }
                }
                CoreEvent::EntityDespawned(dead) => {
                    self.handle_entity_despawned(*dead, &mut out);
                }
                _ => {}
            }
        }

        if saw_tick_started && !self.hook_registered {
            emit_hook_registration(&mut out);
            self.hook_registered = true;
        }

        self.process_contract_commands(events);
        self.process_job_events(events, query, store, &mut out);
        self.publish_summary_and_hud(store, saw_tick_started, &mut out);
        out
    }

    fn save(&self) -> Result<Snapshot, SliceError> {
        self.save_state()
    }

    fn load(&mut self, snapshot: Snapshot) -> Result<(), SliceError> {
        self.load_state(snapshot)
    }
}

impl CommonSenseSlice {
    fn handle_entity_despawned(&mut self, dead: EntityId, out: &mut TickOutput) {
        self.hazard_entities.remove(&dead);
        self.prep_tools.remove(&dead);
        self.shrunk_entities.remove(&dead);

        let dead_pockets: Vec<JobId> = self
            .pending_pocket_fills
            .iter()
            .filter(|(_, p)| p.item == dead || p.pawn == dead || p.container == dead)
            .map(|(&id, _)| id)
            .collect();
        for job_id in dead_pockets {
            self.pending_pocket_fills.remove(&job_id);
            out.push_contract_command(&CancelJobCmd { job_id });
        }

        let dead_shrinks: Vec<JobId> = self
            .pending_shrinks
            .iter()
            .filter(|(_, p)| p.target_entity == dead || p.pawn == dead || p.tool_entity == dead)
            .map(|(&id, _)| id)
            .collect();
        for job_id in dead_shrinks {
            self.pending_shrinks.remove(&job_id);
            out.push_contract_command(&CancelJobCmd { job_id });
        }

        let dead_rules: Vec<JobId> = self
            .pending_custom_rules
            .iter()
            .filter(|(_, p)| p.target_entity == Some(dead) || p.pawn == dead)
            .map(|(&id, _)| id)
            .collect();
        for job_id in dead_rules {
            self.pending_custom_rules.remove(&job_id);
            out.push_contract_command(&CancelJobCmd { job_id });
        }
    }

    fn process_contract_commands(&mut self, events: &[CoreEvent]) {
        for cmd in decode_contract_commands::<ConfigureCommonSenseCmd>(events)
            .into_iter()
            .flatten()
        {
            self.config = cmd.config.sanitized();
        }
        for cmd in decode_contract_commands::<SetHazardTileCmd>(events)
            .into_iter()
            .flatten()
        {
            if cmd.active && cmd.kind != HazardKind::None {
                self.hazard_tiles.insert(cmd.pos, cmd.kind);
            } else {
                self.hazard_tiles.remove(&cmd.pos);
            }
        }
        for cmd in decode_contract_commands::<RegisterPrepToolCmd>(events)
            .into_iter()
            .flatten()
        {
            self.prep_tools
                .insert(cmd.item_entity, cmd.shrink_scale.clamp(0.05, 0.95));
        }
        for cmd in decode_contract_commands::<RegisterOpportunityRuleCmd>(events)
            .into_iter()
            .flatten()
        {
            if !cmd.spec.rule_id.is_empty() {
                self.rules.insert(cmd.spec.rule_id.clone(), cmd.spec);
            }
        }
        for cmd in decode_contract_commands::<UnregisterOpportunityRuleCmd>(events)
            .into_iter()
            .flatten()
        {
            self.rules.remove(&cmd.rule_id);
        }
    }

    fn process_job_events(
        &mut self,
        events: &[CoreEvent],
        query: &dyn WorldQuery,
        store: &dyn RawTypedStore,
        out: &mut TickOutput,
    ) {
        for ev in decode_contract_events::<PreTaskOpportunityEvent>(events)
            .into_iter()
            .flatten()
        {
            self.evaluate_pre_task_opportunity(&ev, query, store, out);
        }

        for ev in decode_contract_events::<JobCompletedEvent>(events)
            .into_iter()
            .flatten()
        {
            if let Some(pending) = self.pending_pocket_fills.remove(&ev.job_id) {
                if query.entity_transform(pending.item).is_some()
                    && query.entity_transform(pending.pawn).is_some()
                {
                    out.push_contract_command(&StoreInContainerCmd {
                        actor: pending.pawn,
                        item: pending.item,
                        container: pending.container,
                    });
                    self.pocket_fills_completed = self.pocket_fills_completed.saturating_add(1);
                    out.push_contract_event(&OpportunisticPocketFillEvent {
                        pawn: pending.pawn,
                        parent_job_id: pending.parent_job_id,
                        sub_job_id: pending.sub_job_id,
                        item: pending.item,
                        container: pending.container,
                        weight_kg: pending.weight_kg,
                        volume_l: pending.volume_l,
                    });
                }
            } else if let Some(pending) = self.pending_shrinks.remove(&ev.job_id) {
                if query.entity_transform(pending.target_entity).is_some()
                    && query.entity_transform(pending.pawn).is_some()
                    && self.shrunk_entities.insert(pending.target_entity)
                {
                    out.push_contract_command(&ApplyShrinkCmd {
                        item: pending.target_entity,
                        shrink_scale: pending.target_shrink_scale,
                    });
                    self.shrink_preps_completed = self.shrink_preps_completed.saturating_add(1);
                    out.push_contract_event(&ToolPrepExecutedEvent {
                        pawn: pending.pawn,
                        parent_job_id: pending.parent_job_id,
                        sub_job_id: pending.sub_job_id,
                        target_entity: pending.target_entity,
                        tool_entity: pending.tool_entity,
                        applied_shrink_scale: pending.target_shrink_scale,
                    });
                }
            } else {
                self.pending_custom_rules.remove(&ev.job_id);
            }
        }

        for ev in decode_contract_events::<JobCancelledEvent>(events)
            .into_iter()
            .flatten()
        {
            self.pending_pocket_fills.remove(&ev.job_id);
            self.pending_shrinks.remove(&ev.job_id);
            self.pending_custom_rules.remove(&ev.job_id);
        }
    }

    fn publish_summary_and_hud(
        &mut self,
        store: &mut dyn RawTypedStore,
        allow_ui: bool,
        out: &mut TickOutput,
    ) {
        let summary = self.summary_snapshot();
        let changed = self.last_published_summary.as_ref() != Some(&summary);
        if changed {
            let _ = store.set(COMMON_SENSE_SUMMARY_KEY, &summary);
            self.last_published_summary = Some(summary);
        }
        if allow_ui || changed {
            let cmd = project_common_sense_panel(&summary);
            let hash = fnv1a_64(&cmd.encode_contract());
            if self.last_emitted_ui_hash != Some(hash) {
                self.last_emitted_ui_hash = Some(hash);
                out.push_contract_command(&cmd);
            }
        }
    }
}
