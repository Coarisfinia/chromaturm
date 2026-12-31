use std::collections::BTreeSet;

use chromaturm_core::{
    Capability, CoreCommand, DispenseItemCmd, EntityId, LockedSliceEntry, SetVoxelCmd,
    VoxelMaterialId, VoxelPos, assess_slice_change,
};

use crate::ui::{AppScreen, SliceModalRow, SliceModalState, UiClick};

use super::{
    CandidateMeta, ClickOutcome, FrameStepSummary, SessionError, SessionExitReport, ShellAppSession,
};

impl ShellAppSession {
    /// Processes a single user click / UI control interaction.
    pub fn click(&mut self, action: UiClick) -> Result<ClickOutcome, SessionError> {
        match action {
            UiClick::StartNewEnclave => self.handle_start_new_enclave(),
            UiClick::ToggleSlice { slice_id } => self.handle_toggle_slice(slice_id),
            UiClick::ConfirmSliceModal => self.handle_confirm_slice_modal(),
            UiClick::BuildVoxel { pos, material } => self.handle_build_voxel(pos, material),
            UiClick::DispenseItem {
                dispenser,
                recipient,
                item_element_id,
            } => self.handle_dispense_item(dispenser, recipient, item_element_id),
            UiClick::SetCutawayFloor(y) => self.handle_set_cutaway_floor(y),
            UiClick::SetCameraDistance(distance) => self.handle_set_camera_distance(distance),
            UiClick::TogglePerfAnalyzer => self.handle_toggle_perf_analyzer(),
            UiClick::DispatchCommand(cmd) => self.handle_dispatch_command(cmd),
            UiClick::StepFrames { frames, dt_seconds } => {
                self.handle_step_frames(frames, dt_seconds)
            }
            UiClick::Quit => self.handle_quit(),
        }
    }

    fn require_screen(
        &self,
        action: &'static str,
        expected: AppScreen,
    ) -> Result<(), SessionError> {
        if self.screen == expected {
            Ok(())
        } else {
            Err(SessionError::InvalidScreen {
                action,
                expected,
                actual: self.screen,
            })
        }
    }

    fn handle_start_new_enclave(&mut self) -> Result<ClickOutcome, SessionError> {
        self.require_screen("StartNewEnclave", AppScreen::Title)?;

        let candidates: Vec<CandidateMeta> = self
            .catalog
            .entries
            .iter()
            .map(|entry| CandidateMeta {
                manifest: entry.manifest.clone(),
                sha256: entry.sha256.clone(),
            })
            .collect();

        let rows: Vec<SliceModalRow> = candidates
            .iter()
            .map(|candidate| {
                let prior = self.slices_lock.get(&candidate.manifest.id);
                let assessment = assess_slice_change(&candidate.manifest, &candidate.sha256, prior);
                let mut row = SliceModalRow::from_assessment(&assessment);
                if self
                    .catalog
                    .entries
                    .iter()
                    .any(|e| e.manifest.id == row.slice_id && e.factory.is_none())
                {
                    row.checked = false;
                    row.badge = Some("Unavailable");
                }
                row
            })
            .collect();

        let row_count = rows.len();
        self.pending_candidates = candidates;
        self.slice_modal = SliceModalState::new(rows);
        self.screen = AppScreen::SliceChangesModal;

        Ok(ClickOutcome::OpenedSliceModal { row_count })
    }

    fn handle_toggle_slice(&mut self, slice_id: String) -> Result<ClickOutcome, SessionError> {
        self.require_screen("ToggleSlice", AppScreen::SliceChangesModal)?;
        let Some(checked) = self.slice_modal.toggle(&slice_id) else {
            return Err(SessionError::UnknownSlice(slice_id));
        };
        Ok(ClickOutcome::SliceToggled { slice_id, checked })
    }

    fn handle_confirm_slice_modal(&mut self) -> Result<ClickOutcome, SessionError> {
        self.require_screen("ConfirmSliceModal", AppScreen::SliceChangesModal)?;

        // Validate availability before changing the lock or executing any guest.
        for entry in &self.catalog.entries {
            if entry.factory.is_none()
                && self
                    .slice_modal
                    .row(&entry.manifest.id)
                    .is_some_and(|row| row.checked)
            {
                return Err(SessionError::SliceMount {
                    slice_id: entry.manifest.id.clone(),
                    reason: "component unavailable".into(),
                });
            }
        }
        // Stage mounts and contributions together. A failed factory leaves
        // the modal retryable, with neither partial permissions nor overrides.
        let mut sim = chromaturm_core::Simulation::new(self.config.simulation);
        let mut lock = self.slices_lock.clone();
        let mut contributions = Vec::new();
        for candidate in &self.pending_candidates {
            let enabled = self
                .slice_modal
                .row(&candidate.manifest.id)
                .is_some_and(|row| row.checked);

            let approved_capabilities: BTreeSet<Capability> = if enabled {
                candidate.manifest.capabilities.iter().cloned().collect()
            } else {
                self.slices_lock
                    .get(&candidate.manifest.id)
                    .map(|prior| prior.approved_capabilities.clone())
                    .unwrap_or_default()
            };

            if enabled {
                contributions.push(
                    self.catalog
                        .mount_selected(&mut sim, &candidate.manifest.id, &approved_capabilities)
                        .map_err(|reason| SessionError::SliceMount {
                            slice_id: candidate.manifest.id.clone(),
                            reason,
                        })?,
                );
            }
            lock.upsert(LockedSliceEntry {
                id: candidate.manifest.id.clone(),
                version: candidate.manifest.version.clone(),
                sha256: candidate.sha256.clone(),
                enabled,
                approved_capabilities,
            });
        }

        self.sim = sim;
        self.slices_lock = lock;
        self.pending_candidates.clear();
        for visuals in contributions {
            self.catalog.register_visuals(visuals);
        }

        // Seed initial actors provided by the catalog strictly via typed CoreCommands.
        for spawn_cmd in &self.catalog.initial_spawns {
            self.sim
                .enqueue_command(CoreCommand::SpawnEntity(spawn_cmd.clone()));
        }

        // Initial spawn tick populates entities and publishes initial RenderDelta packets.
        let spawn_delta = self.sim.sim_tick();
        let spawned_entities: Vec<EntityId> = spawn_delta
            .spawned_renderables
            .iter()
            .map(|r| r.entity)
            .collect();
        self.catalog.setup_guard.take();
        self.consumer.consume(spawn_delta);
        self.spawned_entities = spawned_entities.clone();
        self.screen = AppScreen::InGameHud;

        Ok(ClickOutcome::EnclaveStarted {
            mounted_slices: self.sim.active_slice_ids(),
            spawned_entities,
        })
    }

    fn handle_build_voxel(
        &mut self,
        pos: VoxelPos,
        material: VoxelMaterialId,
    ) -> Result<ClickOutcome, SessionError> {
        self.require_screen("BuildVoxel", AppScreen::InGameHud)?;
        let cmd = if let Some(ref builder) = self.catalog.build_voxel_command {
            builder(pos, material)
        } else {
            CoreCommand::SetVoxel(SetVoxelCmd { pos, material })
        };
        self.sim.enqueue_command(cmd);
        Ok(ClickOutcome::VoxelBuildQueued { pos, material })
    }

    fn handle_dispense_item(
        &mut self,
        dispenser: EntityId,
        recipient: EntityId,
        item_element_id: String,
    ) -> Result<ClickOutcome, SessionError> {
        self.require_screen("DispenseItem", AppScreen::InGameHud)?;
        self.sim
            .enqueue_command(CoreCommand::DispenseItem(DispenseItemCmd {
                dispenser,
                recipient,
                item_element_id: item_element_id.clone(),
            }));
        Ok(ClickOutcome::DispenseQueued {
            dispenser,
            recipient,
            item_element_id,
        })
    }

    fn handle_set_cutaway_floor(&mut self, y: i32) -> Result<ClickOutcome, SessionError> {
        self.require_screen("SetCutawayFloor", AppScreen::InGameHud)?;
        let active_y = self.cutaway.set_active_y(y);
        self.consumer.set_cutaway_y(active_y);
        Ok(ClickOutcome::CutawayUpdated {
            cutaway_y: active_y,
        })
    }

    fn handle_set_camera_distance(&mut self, distance: f32) -> Result<ClickOutcome, SessionError> {
        self.require_screen("SetCameraDistance", AppScreen::InGameHud)?;
        if !distance.is_finite() || distance <= 0.0 {
            return Err(SessionError::InvalidCameraDistance(format!(
                "distance must be finite and positive, got {distance}"
            )));
        }
        self.camera_distance = distance;
        self.visual_scale = self.config.window.scale_for_camera_distance(distance);
        Ok(ClickOutcome::CameraUpdated {
            distance,
            visual_scale: self.visual_scale,
        })
    }

    fn handle_toggle_perf_analyzer(&mut self) -> Result<ClickOutcome, SessionError> {
        self.require_screen("TogglePerfAnalyzer", AppScreen::InGameHud)?;
        self.perf_analyzer_visible = !self.perf_analyzer_visible;
        Ok(ClickOutcome::PerfAnalyzerToggled {
            visible: self.perf_analyzer_visible,
        })
    }

    fn handle_dispatch_command(&mut self, cmd: CoreCommand) -> Result<ClickOutcome, SessionError> {
        self.require_screen("DispatchCommand", AppScreen::InGameHud)?;
        self.sim.enqueue_command(cmd);
        Ok(ClickOutcome::CommandQueued)
    }

    fn handle_step_frames(
        &mut self,
        frames: u32,
        dt_seconds: f64,
    ) -> Result<ClickOutcome, SessionError> {
        self.require_screen("StepFrames", AppScreen::InGameHud)?;
        if !dt_seconds.is_finite() || dt_seconds < 0.0 {
            return Err(SessionError::InvalidFrameStep(format!(
                "dt_seconds must be finite and non-negative, got {dt_seconds}"
            )));
        }

        let mut deltas_consumed = Vec::new();
        let mut ticks_executed = 0u64;

        for _ in 0..frames {
            self.total_frames += 1;
            let deltas = self.sim.advance(dt_seconds);
            for delta in deltas {
                ticks_executed += 1;
                deltas_consumed.push(delta.clone());
                self.consumer.consume(delta);
            }
        }

        Ok(ClickOutcome::FramesStepped(FrameStepSummary {
            frames_stepped: frames,
            ticks_executed,
            deltas_consumed,
            interpolation_alpha: self.sim.interpolation_alpha(),
        }))
    }

    fn handle_quit(&mut self) -> Result<ClickOutcome, SessionError> {
        if self.screen == AppScreen::Exited {
            return Err(SessionError::AlreadyExited);
        }

        self.screen = AppScreen::Exited;
        let slices_lock = self.slices_lock.clone();
        let slices_lock_toml = slices_lock.to_toml_string();
        let report = SessionExitReport {
            final_screen: self.screen,
            total_ticks: self.sim.tick(),
            total_frames: self.total_frames,
            total_deltas_consumed: self.consumer.total_deltas_consumed(),
            active_slices: self.sim.active_slice_ids(),
            solid_voxel_count: self.consumer.solid_voxel_count(),
            renderable_count: self.consumer.renderable_count(),
            final_cutaway_y: self.consumer.cutaway_y(),
            final_visual_scale: self.visual_scale,
            slices_lock,
            slices_lock_toml,
        };
        self.exit_report = Some(report.clone());
        Ok(ClickOutcome::Exited(report))
    }
}
