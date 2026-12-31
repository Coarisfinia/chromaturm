//! Simulation logic for `slice-doors`: door registration, passability updates,
//! pawn-ordered toggle jobs via `slice-jobs`, and fog-of-war reveal via `slice-worldgen`.

use chromaturm_slice_sdk::{
    ContractTopic, CoreCommand, CoreEvent, CorePrimitive, ElementRegistration, EntityId,
    EventTopic, FallbackChain, RawTypedStore, SetVoxelCmd, Slice, SliceError, Snapshot, TickOutput,
    TypedStore, VoxelPos, WorldQuery, decode_contract_commands, decode_contract_events,
};
use lib_door_contract::{
    DOOR_TOGGLE_JOB_CODE, DOORS_SUMMARY_KEY, DoorState, DoorStateChangedEvent, OrderDoorToggleCmd,
    RegisterDoorCmd,
};
use lib_jobs_contract::{
    AssignPawnJobCmd, CancelJobCmd, JobCancelledEvent, JobCompletedEvent, JobId, JobKind,
    JobPriority, JobSpec,
};
use lib_worldgen_contract::{RevealZoneCmd, WORLDGEN_FOG_VISIBILITY_KEY, WORLDGEN_HALO_BUFFER_KEY};

use crate::state::{DoorRecord, DoorsSlice, PendingDoorOrder};
use crate::ui::project_doors_panel;
use crate::{ELEMENT_EXTERIOR_DOOR, MAT_DOOR_BULKHEAD, SLICE_ID};

/// Number of work ticks a pawn spends actuating a door once in reach.
const DOOR_TOGGLE_WORK_TICKS: u32 = 2;

impl DoorsSlice {
    fn emit_passability_voxels(record: &DoorRecord, out: &mut TickOutput) {
        let material = if record.state.is_closed() {
            record.closed_material
        } else {
            0
        };
        for dy in 0..i32::from(record.height_voxels) {
            out.push_command(CoreCommand::SetVoxel(SetVoxelCmd {
                pos: VoxelPos::new(record.pos.x, record.pos.y + dy, record.pos.z),
                material,
            }));
        }
    }

    fn compute_approach_voxel(door_pos: VoxelPos, pawn_x: f32) -> VoxelPos {
        let door_center_x = door_pos.x as f32 + 0.5;
        let approach_x = if pawn_x <= door_center_x {
            door_pos.x - 1
        } else {
            door_pos.x + 1
        };
        VoxelPos::new(approach_x, door_pos.y, door_pos.z)
    }

    fn handle_register_door(&mut self, cmd: RegisterDoorCmd, out: &mut TickOutput) {
        let closed_material = if cmd.closed_material == 0 {
            MAT_DOOR_BULKHEAD
        } else {
            cmd.closed_material
        };
        let already_revealed = self
            .doors
            .get(&cmd.door_id)
            .is_some_and(|d| d.exterior_revealed);
        let exterior_revealed =
            already_revealed || (cmd.initial_state.is_open() && cmd.linked_reveal_zone.is_some());
        let record = DoorRecord {
            door_id: cmd.door_id,
            label: cmd.label,
            pos: cmd.pos,
            height_voxels: cmd.height_voxels.clamp(1, 4),
            state: cmd.initial_state,
            occludes_fog: cmd.occludes_fog,
            linked_reveal_zone: cmd.linked_reveal_zone,
            exterior_revealed,
            closed_material,
        };
        Self::emit_passability_voxels(&record, out);
        if exterior_revealed
            && !already_revealed
            && let Some(zone) = record.linked_reveal_zone
        {
            self.zones_revealed = self.zones_revealed.saturating_add(1);
            out.push_contract_command(&RevealZoneCmd::new(zone.min_pos, zone.max_pos));
        }
        self.doors.insert(cmd.door_id, record);
    }

    fn handle_order_toggle(
        &mut self,
        cmd: OrderDoorToggleCmd,
        query: &dyn WorldQuery,
        store: &dyn RawTypedStore,
        out: &mut TickOutput,
    ) {
        // Guard against invalid/despawned pawn or unregistered/despawned door.
        let Some(pawn_tf) = query.entity_transform(cmd.pawn_id) else {
            return;
        };
        let Some(door) = self.doors.get(&cmd.door_id) else {
            return;
        };
        if query.entity_transform(cmd.door_id).is_none() {
            return;
        }

        // Accept door toggle orders from pawns in revealed cells OR inside the 1-room
        // pre-generated fogged halo buffer (so neighboring-room NPCs can open doors from
        // the unexplored side), while rejecting deep dormant off-map actors.
        if let Ok(Some(fog)) = store.get(WORLDGEN_FOG_VISIBILITY_KEY)
            && !fog.revealed_cells.is_empty()
        {
            let pawn_voxel = VoxelPos::new(
                pawn_tf.position.x.floor() as i32,
                pawn_tf.position.y.floor() as i32,
                pawn_tf.position.z.floor() as i32,
            );
            let in_halo = store
                .get(WORLDGEN_HALO_BUFFER_KEY)
                .ok()
                .flatten()
                .is_some_and(|halo| halo.is_voxel_in_halo(pawn_voxel));
            if !fog.is_voxel_revealed(pawn_voxel) && !in_halo {
                return;
            }
        }

        let desired_state = cmd.desired_state.unwrap_or_else(|| door.state.toggled());

        // Deduplicate double-toggle spam: if an order already targets this exact state, keep it.
        if let Some(&existing_job_id) = self.active_job_by_door.get(&cmd.door_id)
            && let Some(existing) = self.orders_by_job.get(&existing_job_id)
        {
            if existing.desired_state == desired_state && existing.pawn_id == cmd.pawn_id {
                return;
            }
            // Cancel superseded order before issuing a replacement (or returning if already satisfied).
            self.orders_by_job.remove(&existing_job_id);
            self.active_job_by_door.remove(&cmd.door_id);
            out.push_contract_command(&CancelJobCmd {
                job_id: existing_job_id,
            });
        }
        if door.state == desired_state {
            // Door is already in the requested state; do not queue a redundant toggle job.
            return;
        }

        let approach = Self::compute_approach_voxel(door.pos, pawn_tf.position.x);
        let action_label = match desired_state {
            DoorState::Open => format!("Open {}", door.label),
            DoorState::Closed => format!("Close {}", door.label),
        };
        let job_id = self.allocate_job_id();
        let order = PendingDoorOrder {
            job_id,
            door_id: cmd.door_id,
            pawn_id: cmd.pawn_id,
            desired_state,
        };
        self.orders_by_job.insert(job_id, order);
        self.active_job_by_door.insert(cmd.door_id, job_id);

        out.push_contract_command(&AssignPawnJobCmd {
            pawn: cmd.pawn_id,
            spec: JobSpec {
                job_id,
                kind: JobKind::Custom(DOOR_TOGGLE_JOB_CODE),
                title: action_label,
                target_entity: Some(cmd.door_id),
                target_voxel: Some(approach),
                required_work_ticks: DOOR_TOGGLE_WORK_TICKS,
                priority: JobPriority::URGENT,
                pre_task_hook_tag: None,
            },
        });
    }

    fn handle_job_completed(&mut self, ev: JobCompletedEvent, out: &mut TickOutput) {
        let Some(order) = self.orders_by_job.remove(&ev.job_id) else {
            return;
        };
        if self.active_job_by_door.get(&order.door_id) == Some(&ev.job_id) {
            self.active_job_by_door.remove(&order.door_id);
        }

        let Some(door) = self.doors.get_mut(&order.door_id) else {
            return;
        };
        let previous_state = door.state;
        door.state = order.desired_state;
        Self::emit_passability_voxels(door, out);

        let mut revealed_fog_zone = false;
        if door.state.is_open()
            && let Some(zone) = door.linked_reveal_zone
        {
            if !door.exterior_revealed {
                door.exterior_revealed = true;
                self.zones_revealed = self.zones_revealed.saturating_add(1);
            }
            revealed_fog_zone = true;
            out.push_contract_command(&RevealZoneCmd::new(zone.min_pos, zone.max_pos));
        }

        out.push_contract_event(&DoorStateChangedEvent {
            door_id: door.door_id,
            pawn_id: Some(ev.pawn),
            pos: door.pos,
            previous_state,
            new_state: door.state,
            revealed_fog_zone,
        });
    }

    fn handle_job_cancelled(&mut self, job_id: JobId) {
        if let Some(order) = self.orders_by_job.remove(&job_id)
            && self.active_job_by_door.get(&order.door_id) == Some(&job_id)
        {
            self.active_job_by_door.remove(&order.door_id);
        }
    }

    fn handle_entity_despawned(&mut self, dead: EntityId, out: &mut TickOutput) {
        // Remove door if it was despawned, clearing any closed bulkhead voxels and pending order.
        if let Some(removed) = self.doors.remove(&dead) {
            if removed.state.is_closed() {
                for dy in 0..i32::from(removed.height_voxels) {
                    out.push_command(CoreCommand::SetVoxel(SetVoxelCmd {
                        pos: VoxelPos::new(removed.pos.x, removed.pos.y + dy, removed.pos.z),
                        material: 0,
                    }));
                }
            }
            if let Some(job_id) = self.active_job_by_door.remove(&dead) {
                self.orders_by_job.remove(&job_id);
                out.push_contract_command(&CancelJobCmd { job_id });
            }
        }

        // Cancel any pending door orders assigned to a despawned pawn.
        let pawn_jobs: Vec<JobId> = self
            .orders_by_job
            .values()
            .filter(|o| o.pawn_id == dead)
            .map(|o| o.job_id)
            .collect();
        for job_id in pawn_jobs {
            if let Some(order) = self.orders_by_job.remove(&job_id)
                && self.active_job_by_door.get(&order.door_id) == Some(&job_id)
            {
                self.active_job_by_door.remove(&order.door_id);
            }
            out.push_contract_command(&CancelJobCmd { job_id });
        }
    }

    fn publish_state_and_hud(&mut self, store: &mut dyn RawTypedStore, out: &mut TickOutput) {
        let snap = self.summary_snapshot();
        if self.last_published_summary.as_ref() != Some(&snap) {
            let _ = store.set(DOORS_SUMMARY_KEY, &snap);
            out.push_contract_command(&project_doors_panel(&snap));
            self.last_published_summary = Some(snap);
        }
    }
}

impl Slice for DoorsSlice {
    fn visuals(&self) -> lib_render_desc::Visuals {
        let mut out = lib_render_desc::Visuals {
            materials: crate::material_defs(),
            ..Default::default()
        };
        crate::content::register(&mut out.prefabs);
        out
    }
    fn id(&self) -> &'static str {
        SLICE_ID
    }

    fn subscriptions(&self) -> &[EventTopic] {
        &[EventTopic::TickStarted, EventTopic::EntityLifecycle]
    }

    fn contract_subscriptions(&self) -> &[ContractTopic] {
        const SUBS: &[ContractTopic] = &[
            ContractTopic::of::<JobCompletedEvent>(),
            ContractTopic::of::<JobCancelledEvent>(),
        ];
        SUBS
    }

    fn published_contracts(&self) -> &[ContractTopic] {
        const PUBLISHED: &[ContractTopic] = &[ContractTopic::of::<DoorStateChangedEvent>()];
        PUBLISHED
    }

    fn handled_contract_commands(&self) -> &[ContractTopic] {
        const COMMANDS: &[ContractTopic] = &[
            ContractTopic::of_command::<RegisterDoorCmd>(),
            ContractTopic::of_command::<OrderDoorToggleCmd>(),
        ];
        COMMANDS
    }

    fn registered_elements(&self) -> Vec<ElementRegistration> {
        vec![
            ElementRegistration::new(
                ELEMENT_EXTERIOR_DOOR,
                FallbackChain::builder().floor(CorePrimitive::PropStatic),
            )
            .with_tag("door")
            .with_tag("interactive_door")
            .with_tag("cyberpunk_prop"),
        ]
    }

    fn on_tick(
        &mut self,
        _tick: u64,
        events: &[CoreEvent],
        query: &dyn WorldQuery,
        store: &mut dyn RawTypedStore,
    ) -> TickOutput {
        let mut out = TickOutput::new();

        for event in events {
            if let CoreEvent::EntityDespawned(dead) = event {
                self.handle_entity_despawned(*dead, &mut out);
            }
        }

        for cmd in decode_contract_commands::<RegisterDoorCmd>(events)
            .into_iter()
            .flatten()
        {
            self.handle_register_door(cmd, &mut out);
        }

        for ev in decode_contract_events::<JobCompletedEvent>(events)
            .into_iter()
            .flatten()
        {
            self.handle_job_completed(ev, &mut out);
        }

        for ev in decode_contract_events::<JobCancelledEvent>(events)
            .into_iter()
            .flatten()
        {
            self.handle_job_cancelled(ev.job_id);
        }

        for cmd in decode_contract_commands::<OrderDoorToggleCmd>(events)
            .into_iter()
            .flatten()
        {
            self.handle_order_toggle(cmd, query, store, &mut out);
        }

        self.publish_state_and_hud(store, &mut out);
        out
    }

    fn save(&self) -> Result<Snapshot, SliceError> {
        self.save_state()
    }

    fn load(&mut self, snapshot: Snapshot) -> Result<(), SliceError> {
        self.load_state(snapshot)
    }
}
