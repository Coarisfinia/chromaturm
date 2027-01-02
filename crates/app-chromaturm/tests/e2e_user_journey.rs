//! Single Canonical End-to-End Click-Through User Journey for Chromaturm.
//!
//! Per `AGENTS.md` Testing Strategy, this file contains **EXACTLY ONE** `#[test]`
//! function driving `ShellAppSession` (injected with `app-chromaturm`'s WASI
//! `SliceCatalog`) from Title launch to clean Quit strictly via typed [`UiClick`]
//! interactions flowing through `core-sim`, Central Event Bus, Tier 3 `TypedStore`,
//! and typed `RenderDelta` COW chunk snapshots.

use std::fs;
use std::sync::Arc;
use std::time::Instant;

use chromaturm_core::{
    AsyncAutosaveWorker, AsyncPathPool, Capability, ChunkCoord, CoreCommand,
    DeterministicWorkBudget, EntityId, ExpressionId, PathCostProfile, PerfBudget,
    RequestAsyncPathCmd, SLICE_SOFT_WARN_US, SaveGameSnapshot, SetVoxelCmd, Simulation,
    SimulationConfig, SliceChangeKind, SliceManifest, SlicesLock, SpawnEntityCmd, Transform,
    TypedStore, Vec3, VoxelPos,
};
use chromaturm_shell::app_session::{
    ClickOutcome, SessionError, ShellAppSession, ShellSessionConfig,
};
use chromaturm_shell::renderer::entities::{DynamicVoxelMesh, build_dynamic_voxel_mesh};
use chromaturm_shell::renderer::math::Vec3f;
use chromaturm_shell::renderer::rig::append_procedural_pawn_rig;
use chromaturm_shell::renderer::software::SoftwareRenderer;
use chromaturm_shell::renderer::{Camera, RenderFrameInput, RendererBackend};
use chromaturm_shell::ui::{AppScreen, UiClick};
use chromaturm_shell::window::VisualScale;
use lib_disassembly_contract::{
    ASSEMBLY_SKILL, ASSEMBLY_XP, DISASSEMBLY_SUMMARY_KEY, DesignateAssembleCmd,
    DesignateDisassembleCmd, WRIST_TORCH_HP,
};
use lib_firmware_contract::{
    ChromeGlitchEvent, EmitterSourceKind, FIRMWARE_SUMMARY_KEY, FirmwareStrain, OverclockChromeCmd,
    PatchFirmwareCmd, RegisterFirmwareEmitterCmd, compute_infection_chance_pct,
    entity_firmware_state_key,
};
use lib_inventory_contract::{
    ApplyShrinkCmd, DropEntityCmd, EntityLocation, EquipItemCmd, MAT_STEEL, MaterialComposition,
    PickUpEntityCmd, RegisterItemCmd, StoreInContainerCmd, entity_inventory_snapshot_key,
};
use lib_jobs_contract::{
    EnqueueJobCmd, JOBS_SUMMARY_KEY, JobId, JobKind, JobPriority, JobSpec, JobStatus,
    PrependSubJobCmd, RegisterPreTaskHookCmd, SetPawnWorkPriorityCmd,
};
use lib_provenance_contract::{
    AssignEntityNameCmd, GenerateEntityNameCmd, JuryRigPartCmd, PROVENANCE_SUMMARY_KEY,
    ProvenanceEventKind, RecordProvenanceCmd, cyberpunk_day_tick, entity_provenance_key, pool,
};
use lib_render_desc::{ExpressionVisual, SocketId, SocketZone, WeatherVisualPhase};
use lib_scenario_contract::hooks::{
    EnclaveActors, TELEMETRY_BUILT_VOXEL_COUNT, TELEMETRY_VENDING_MALFUNCTIONS,
};
use lib_stat_contract::anatomy::tags as anatomy_tags;
use lib_stat_contract::tags::{BANDWIDTH, STABILITY, TEMPO};
use lib_stat_contract::{ApplyStatModifierCmd, BodyPartId, SetStatCmd, entity_stat_snapshot_key};
use lib_transport_contract::{
    CargoClass, RegisterTransportShaftCmd, SetPawnCargoCmd, SetShaftPowerCmd,
    TRANSPORT_NETWORK_KEY, TransportShaftKind, VerticalTravelMode, entity_movement_status_key,
};
use lib_ui_contract::{SelectPawnCmd, UI_TREE_KEY, UiNode, UiSourceCardKind};
use lib_vending_contract::{
    BuyVendingItemCmd, DEFAULT_VENDING_CHASSIS_KG, DesignateVendingDisassembleCmd,
    DesignateVendingHackCmd, LockState, RegisterVendingMachineCmd, SetPawnCreditsCmd,
    SetVendingBuyAllowedCmd, TICKS_PER_LOCKOUT_DAY, VENDING_SUMMARY_KEY, VendingDisassemblyInput,
    VendingMachineKind, VendingStockItem, compute_vending_disassembly_chances,
    entity_vending_machine_key,
};
use lib_worldgen_contract::{
    GenerateRegionCmd, RevealFogCmd, WORLDGEN_STATUS_KEY, WorldSeed, chunk_metadata_key,
};
use slice_acid_rain::{WEATHER_STATE_KEY, WeatherPhase};
use slice_anatomy::AnatomySlice;
use slice_biomes_cyberpunk::build_cyberpunk_biomes_slice;
use slice_common_sense::{
    COMMON_SENSE_SUMMARY_KEY, CommonSenseSlice, HazardKind, JOB_KIND_CUSTOM_OPPORTUNITY,
    OpportunityRuleSpec, RegisterOpportunityRuleCmd, RegisterPrepToolCmd, SHRINK_RAY_ITEM_NAME,
    SetHazardTileCmd, shrink_ray_equipment_spec,
};
use slice_disassembly::{DisassemblySlice, RECIPE_ASM_FIELD_PATCH_KIT};
use slice_faulty_vending::VENDING_MALFUNCTIONS_KEY;
use slice_firmware::{ATTACHMENT_FACEPLATE_POPUP_AD, ELEMENT_ROGUE_SIGNAL_BEACON, FirmwareSlice};
use slice_inventory::{
    InventorySlice, ballistic_vest_equipment_spec, builtin_materials, courier_pack_equipment_spec,
    cyber_earring_equipment_spec, fingerless_gloves_equipment_spec, padded_jacket_equipment_spec,
};
use slice_jobs::JobsSlice;
use slice_movement::{MovementSlice, SetMoveTarget};
use slice_nanomesh::nanomesh_forearm_blade_attachment;
use slice_needs::{AVERAGE_MOOD_KEY, entity_needs_key};
use slice_pawn_stats::PawnStatsSlice;
use slice_provenance::ProvenanceSlice;
use slice_stat_baseline::build_baseline_stats_slice;
use slice_ui_base::UiBaseSlice;
use slice_vending::{
    ELEMENT_ANCIENT_VENDING_MACHINE, ELEMENT_LIVING_MEGACORP_VENDING_MACHINE, VendingSlice,
};
use slice_voxel_build::{BUILT_VOXEL_COUNT_KEY, MAT_CATWALK_GRATE, MAT_NEON_CONCRETE};
use slice_worldgen::WorldgenSlice;

#[derive(Debug)]
struct TelemetryFixture;
impl chromaturm_core::Slice for TelemetryFixture {
    fn id(&self) -> &'static str {
        "slice-cloud-telemetry"
    }
    fn subscriptions(&self) -> &[chromaturm_core::sdk::EventTopic] {
        &[]
    }
    fn on_tick(
        &mut self,
        _: u64,
        _: &[chromaturm_core::sdk::CoreEvent],
        _: &dyn chromaturm_core::sdk::WorldQuery,
        _: &mut dyn chromaturm_core::RawTypedStore,
    ) -> chromaturm_core::sdk::TickOutput {
        chromaturm_core::sdk::TickOutput::new()
    }
}

fn assert_guests_active(sim: &Simulation) {
    let disabled = sim.disabled_slice_ids();
    assert!(
        disabled.is_empty(),
        "WASI guests disabled by tick {}: {disabled:?}. See wasm-host errors for timeout, fuel, or trap details.",
        sim.tick()
    );
}
trait CheckedStep {
    fn checked_step(&mut self, action: UiClick) -> Result<ClickOutcome, SessionError>;
}
impl CheckedStep for ShellAppSession {
    fn checked_step(&mut self, action: UiClick) -> Result<ClickOutcome, SessionError> {
        let result = self.click(action);
        assert_guests_active(self.simulation());
        result
    }
}

fn benchmark_catalog(scenario: &str, rain: bool) -> chromaturm_shell::catalog::SliceCatalog {
    let limits = chromaturm_core::SliceResourceLimits::default()
        .with_fuel_per_tick(200_000_000)
        .with_epoch_timeout_ms(4000);
    app_chromaturm::runtime::catalog_with_host(
        scenario,
        rain,
        chromaturm_core::WasmtimeSliceHost::with_limits(limits).unwrap(),
    )
    .unwrap()
}

#[test]
fn e2e_player_clickthrough_from_start_to_finish() {
    // -------------------------------------------------------------------------
    // 1. Launch at Title screen -> click "Start New Enclave"
    // -------------------------------------------------------------------------
    let privileged_manifest = SliceManifest::parse_toml(
        r#"
id = "slice-cloud-telemetry"
version = "0.1.0"
description = "Simulated third-party slice requesting outbound telemetry & privileged lifecycle hooks"
wasm = "slice.wasm"
capabilities = ["fs:isolated", "network:domains(telemetry.megacorp.local:443)", "host:privileged_events"]

[[elements]]
id = "slice_cloud_telemetry:uplink_beacon"
tags = ["outdoor_prop"]
fallbacks = ["tag:outdoor_prop", "core:prop_static"]
"#,
    )
    .expect("simulated privileged manifest must parse");

    // Bulk stress fixtures exceed real-time budgets, especially under debug
    // instrumentation. Only this test injects a benchmark host.
    let mut catalog = benchmark_catalog("enclave", false);
    let mut fixtures = Vec::new();
    for dir in fs::read_dir(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap(),
    )
    .unwrap()
    {
        let path = dir.unwrap().path();
        if path.is_dir()
            && path
                .file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("slice-")
        {
            let raw = fs::read_to_string(path.join("manifest.toml")).unwrap();
            let manifest = raw.parse::<toml::Table>().unwrap();
            fixtures.push((
                manifest["mount_order"].as_integer().unwrap(),
                manifest["id"].as_str().unwrap().to_owned(),
            ));
        }
    }
    fixtures.sort();
    let mut workspace_ids: Vec<&str> = fixtures.iter().map(|(_, id)| id.as_str()).collect();
    assert_eq!(
        catalog
            .entries
            .iter()
            .map(|e| e.manifest.id.as_str())
            .collect::<Vec<_>>(),
        workspace_ids
    );
    assert_eq!(catalog.prefabs.element_count(), 0);
    let skipped = SliceManifest::parse_toml(
        r#"
id = "slice-skipped"
version = "0.1.0"
capabilities = ["fs:isolated"]
"#,
    )
    .unwrap();
    catalog.push_entry(chromaturm_shell::catalog::SliceCatalogEntry::from_manifest(
        skipped,
        Some(Box::new(|_| panic!("deselected factory executed"))),
    ));
    catalog.push_entry(chromaturm_shell::catalog::SliceCatalogEntry::from_manifest(
        privileged_manifest,
        Some(Box::new(|approved| {
            assert!(approved.contains(&Capability::HostPrivilegedEvents));
            Ok(Box::new(TelemetryFixture))
        })),
    ));

    let mut session = ShellAppSession::launch(ShellSessionConfig::default(), catalog);
    assert_eq!(session.screen(), AppScreen::Title);
    assert_eq!(session.visual_scale(), VisualScale::TacticalVoxel);
    assert_eq!(session.render_consumer().cutaway_y(), 16);

    let opened = session
        .click(UiClick::StartNewEnclave)
        .expect("Start New Enclave click succeeds from Title");
    assert_eq!(
        opened,
        ClickOutcome::OpenedSliceModal {
            row_count: workspace_ids.len() + 2
        }
    );
    assert_eq!(session.screen(), AppScreen::SliceChangesModal);

    // -------------------------------------------------------------------------
    // 2. Slice Changes Modal -> verify Risk-Tiered defaults, toggle privileged
    //    slice explicitly, and click OK
    // -------------------------------------------------------------------------
    {
        let modal = session.slice_modal();
        assert_eq!(modal.rows.len(), workspace_ids.len() + 2);

        for &slice_id in &workspace_ids {
            let row = modal
                .row(slice_id)
                .unwrap_or_else(|| panic!("expected modal row for {slice_id}"));
            assert!(
                row.checked,
                "sandboxed workspace slice {slice_id} must default ON"
            );
            assert_eq!(row.change_kind, SliceChangeKind::NewZeroExtraPermissions);
            assert!(row.added_capabilities.is_empty());
        }

        let priv_row = modal
            .row("slice-cloud-telemetry")
            .expect("simulated privileged slice row present");
        assert!(
            !priv_row.checked,
            "privileged slice requesting elevated capabilities must default OFF"
        );
        assert_eq!(
            priv_row.change_kind,
            SliceChangeKind::NewWithElevatedCapabilities
        );
        assert_eq!(
            priv_row.added_capabilities,
            vec![
                "network:domains(telemetry.megacorp.local:443)".to_string(),
                "host:privileged_events".to_string(),
            ]
        );
    }

    let toggled = session
        .click(UiClick::ToggleSlice {
            slice_id: "slice-cloud-telemetry".into(),
        })
        .expect("explicit toggle of privileged slice succeeds");
    assert_eq!(
        toggled,
        ClickOutcome::SliceToggled {
            slice_id: "slice-cloud-telemetry".into(),
            checked: true,
        }
    );
    assert!(
        session
            .slice_modal()
            .row("slice-cloud-telemetry")
            .unwrap()
            .checked
    );

    assert_eq!(
        session
            .click(UiClick::ToggleSlice {
                slice_id: "slice-skipped".into()
            })
            .unwrap(),
        ClickOutcome::SliceToggled {
            slice_id: "slice-skipped".into(),
            checked: false
        }
    );
    workspace_ids.push("slice-cloud-telemetry");
    // Display guests and data packs participate in approval, but never tick or save.
    let gameplay_ids: Vec<_> = workspace_ids
        .iter()
        .copied()
        .filter(|id| {
            session.catalog().entries.iter().any(|entry| {
                entry.manifest.id == *id
                    && entry.factory.is_some()
                    && !entry.manifest.projection_only
            })
        })
        .collect();
    let started = session
        .click(UiClick::ConfirmSliceModal)
        .expect("confirming Slice Changes Modal enters InGameHud");
    let actors = match started {
        ClickOutcome::EnclaveStarted {
            mounted_slices,
            spawned_entities,
        } => {
            assert_eq!(mounted_slices, gameplay_ids);
            EnclaveActors::from_spawned(&spawned_entities)
        }
        other => panic!("expected EnclaveStarted, got {other:?}"),
    };
    assert_eq!(session.screen(), AppScreen::InGameHud);
    let prefabs = session.prefab_registry().clone();
    let palette = session.material_palette().clone();
    assert!(prefabs.element_count() > 0);
    assert_eq!(session.render_consumer().renderable_count(), 3);
    assert_eq!(
        session
            .simulation()
            .store()
            .get(WEATHER_STATE_KEY)
            .unwrap()
            .expect("initial weather published on slice mount")
            .phase,
        WeatherPhase::Clear
    );

    // -------------------------------------------------------------------------
    // 3. In-game HUD: build rooftop floor + overhead shelter roof above Runner A
    //    while leaving Runner B (3,1,1) & Synth-Noodle Vending Machine (3,1,2) exposed
    // -------------------------------------------------------------------------
    for x in 0..=3 {
        for z in 0..=2 {
            let material = if x == 3 {
                MAT_CATWALK_GRATE
            } else {
                MAT_NEON_CONCRETE
            };
            session
                .click(UiClick::BuildVoxel {
                    pos: VoxelPos::new(x, 0, z),
                    material,
                })
                .expect("queue floor voxel build");
        }
    }
    for x in 0..=2 {
        for z in 0..=2 {
            session
                .click(UiClick::BuildVoxel {
                    pos: VoxelPos::new(x, 3, z),
                    material: MAT_NEON_CONCRETE,
                })
                .expect("queue shelter roof voxel build");
        }
    }

    assert_eq!(session.render_consumer().solid_voxel_count(), 0);

    let build_step = match session
        .checked_step(UiClick::StepFrames {
            frames: 2,
            dt_seconds: 0.05,
        })
        .expect("step frames after build clicks")
    {
        ClickOutcome::FramesStepped(summary) => summary,
        other => panic!("expected FramesStepped, got {other:?}"),
    };
    assert_eq!(build_step.ticks_executed, 2);
    assert_eq!(session.render_consumer().solid_voxel_count(), 21);
    assert_eq!(
        session
            .simulation()
            .store()
            .get(BUILT_VOXEL_COUNT_KEY)
            .unwrap(),
        Some(21)
    );
    assert_eq!(
        session.render_consumer_mut().drain_remesh_queue().len(),
        1,
        "voxel placements ship COW chunk snapshot and mark rooftop chunk dirty"
    );

    // -------------------------------------------------------------------------
    // 4. Dispense synth-noodles at vending machine -> step 1 SINGLE tick -> verify
    //    bounded intra-tick sub-passes settle DispenseItem -> FaultyVending ->
    //    Needs -> Prioritized Expression in 1 tick!
    // -------------------------------------------------------------------------
    session
        .click(UiClick::DispenseItem {
            dispenser: actors.vending_machine,
            recipient: actors.runner_b,
            item_element_id: "slice_faulty_vending:synth_noodles".into(),
        })
        .expect("click Dispense Synth-Noodles");

    let dispense_step = match session
        .checked_step(UiClick::StepFrames {
            frames: 1,
            dt_seconds: 0.05,
        })
        .expect("step 1 frame after dispensing synth-noodles")
    {
        ClickOutcome::FramesStepped(summary) => summary,
        other => panic!("expected FramesStepped, got {other:?}"),
    };
    assert_eq!(dispense_step.ticks_executed, 1);

    let vending_pos = Vec3::new(3.0, 1.0, 2.0);
    let vending_sparks: Vec<_> = dispense_step
        .deltas_consumed
        .iter()
        .flat_map(|d| d.spark_effects.iter())
        .collect();
    assert_eq!(
        vending_sparks.len(),
        1,
        "faulty vending malfunction must emit exactly one SparkEffect in the same tick"
    );
    assert_eq!(vending_sparks[0].position, vending_pos);

    let runner_b_needs_post_vending = session
        .simulation()
        .store()
        .get(entity_needs_key(actors.runner_b))
        .unwrap()
        .expect("slice-needs owns Runner B profile");
    assert_eq!(
        runner_b_needs_post_vending.mood, 80.0,
        "FaultyVendingSlice drops Runner B mood by -20 via slice-needs in 1 tick"
    );
    assert_eq!(
        session
            .simulation()
            .entities()
            .get(actors.runner_b)
            .expect("Runner B alive")
            .expression,
        ExpressionId::Annoyed
    );

    let shell_runner_b = session
        .render_consumer()
        .renderable(actors.runner_b)
        .expect("Runner B renderable mirrored in shell");
    assert_eq!(shell_runner_b.expression, ExpressionId::Annoyed);
    assert_eq!(
        shell_runner_b.expression_atlas_index,
        ExpressionId::Annoyed.atlas_index()
    );
    assert_eq!(
        session
            .simulation()
            .store()
            .get(VENDING_MALFUNCTIONS_KEY)
            .unwrap(),
        Some(1)
    );
    assert_eq!(
        session.simulation().store().get(AVERAGE_MOOD_KEY).unwrap(),
        Some(90.0),
        "slice-needs must reflect Runner A (100) + Runner B (80) = 90.0 average mood in 1 tick"
    );

    let runner_a_expr_before_rain = session
        .render_consumer()
        .renderable(actors.runner_a)
        .expect("Runner A renderable")
        .expression;
    assert_ne!(runner_a_expr_before_rain, ExpressionId::Annoyed);

    // -------------------------------------------------------------------------
    // 5. Step frames through `NeonDrizzle` (verifying vending Annoyed TTL expires
    //    cleanly back to baseline Neutral) and into `AcidDownpour` -> verify:
    //    - Sheltered Runner A stays dry & unaffected
    //    - Exposed Runner B reacts (Mood drops further + Annoyed overrides baseline)
    //    - Exposed Vending Machine sparks under acid rain
    // -------------------------------------------------------------------------
    session
        .checked_step(UiClick::StepFrames {
            frames: 4,
            dt_seconds: 0.05,
        })
        .expect("step through NeonDrizzle");
    assert_eq!(
        session
            .simulation()
            .store()
            .get(WEATHER_STATE_KEY)
            .unwrap()
            .unwrap()
            .phase,
        WeatherPhase::NeonDrizzle
    );
    assert_eq!(
        session
            .render_consumer()
            .renderable(actors.runner_b)
            .unwrap()
            .expression,
        ExpressionId::Neutral,
        "vending Annoyed burst must auto-expire after TTL back to baseline Neutral"
    );

    let downpour_step = match session
        .checked_step(UiClick::StepFrames {
            frames: 4,
            dt_seconds: 0.05,
        })
        .expect("step into AcidDownpour")
    {
        ClickOutcome::FramesStepped(summary) => summary,
        other => panic!("expected FramesStepped, got {other:?}"),
    };
    assert_eq!(downpour_step.ticks_executed, 4);

    let weather_now = session
        .simulation()
        .store()
        .get(WEATHER_STATE_KEY)
        .unwrap()
        .unwrap();
    assert_eq!(weather_now.phase, WeatherPhase::AcidDownpour);
    assert!(weather_now.intensity >= 0.80);

    let runner_a_needs = session
        .simulation()
        .store()
        .get(entity_needs_key(actors.runner_a))
        .unwrap()
        .expect("Runner A needs profile");
    assert_eq!(
        runner_a_needs.mood, 100.0,
        "sheltered Runner A must receive zero Mood penalties during AcidDownpour"
    );
    assert!(
        runner_a_needs.hunger < 100.0,
        "slice-needs physiological decay stays active on Runner A"
    );
    let runner_a_downpour_exprs = downpour_step
        .deltas_consumed
        .iter()
        .flat_map(|d| d.expression_updates.iter())
        .filter(|e| e.entity == actors.runner_a)
        .count();
    assert_eq!(
        runner_a_downpour_exprs, 0,
        "sheltered Runner A must not react with distress expressions during AcidDownpour"
    );
    assert_eq!(
        session
            .render_consumer()
            .renderable(actors.runner_a)
            .unwrap()
            .expression,
        runner_a_expr_before_rain
    );

    let runner_b_needs_post_rain = session
        .simulation()
        .store()
        .get(entity_needs_key(actors.runner_b))
        .unwrap()
        .expect("Runner B needs profile");
    assert_eq!(runner_b_needs_post_rain.mood, 60.0);
    assert_eq!(
        session
            .simulation()
            .entities()
            .get(actors.runner_b)
            .expect("Runner B alive")
            .expression,
        ExpressionId::Annoyed
    );
    assert!(
        downpour_step
            .deltas_consumed
            .iter()
            .flat_map(|d| d.expression_updates.iter())
            .any(|e| e.entity == actors.runner_b && e.expression == ExpressionId::Annoyed),
        "AcidDownpour must emit Annoyed expression delta for exposed Runner B"
    );
    assert!(
        session
            .simulation()
            .store()
            .get(AVERAGE_MOOD_KEY)
            .unwrap()
            .is_some_and(|avg| avg < 90.0),
        "slice-needs average mood drops further during AcidDownpour"
    );

    let rain_sparks: Vec<_> = downpour_step
        .deltas_consumed
        .iter()
        .flat_map(|d| d.spark_effects.iter())
        .collect();
    assert_eq!(
        rain_sparks.len(),
        2,
        "spark_interval_ticks=2 across 4 AcidDownpour ticks emits 2 sparks on exposed vending machine"
    );
    assert!(rain_sparks.iter().all(|s| s.position == vending_pos));
    assert!(
        downpour_step
            .deltas_consumed
            .iter()
            .any(|d| !d.light_deltas.is_empty()),
        "acid-rain sparks emit dynamic LightDelta packets"
    );

    // -------------------------------------------------------------------------
    // 6. Click Cutaway Floor slider and Optical Zoom control -> verify
    //    `cutaway_y` and `VisualScale::OpticalPbr` transitions (zero remeshing)
    // -------------------------------------------------------------------------
    let cutaway_outcome = session
        .click(UiClick::SetCutawayFloor(2))
        .expect("click Cutaway Floor slider");
    assert_eq!(
        cutaway_outcome,
        ClickOutcome::CutawayUpdated { cutaway_y: 2 }
    );
    assert_eq!(session.render_consumer().cutaway_y(), 2);
    assert!(
        session
            .render_consumer_mut()
            .drain_remesh_queue()
            .is_empty(),
        "cutaway floor update must require zero CPU chunk remeshing"
    );

    assert_eq!(session.visual_scale(), VisualScale::TacticalVoxel);
    let zoom_outcome = session
        .click(UiClick::SetCameraDistance(10.0))
        .expect("click Optical Zoom control");
    assert_eq!(
        zoom_outcome,
        ClickOutcome::CameraUpdated {
            distance: 10.0,
            visual_scale: VisualScale::OpticalPbr,
        }
    );
    assert_eq!(session.visual_scale(), VisualScale::OpticalPbr);

    let hud = session.hud_snapshot();
    assert_eq!(hud.cutaway.active_y, 2);
    assert_eq!(hud.visual_scale, VisualScale::OpticalPbr);
    assert_eq!(hud.solid_voxel_count, 21);
    assert_eq!(hud.telemetry.counter(TELEMETRY_BUILT_VOXEL_COUNT), Some(21));
    assert_eq!(
        hud.telemetry.counter(TELEMETRY_VENDING_MALFUNCTIONS),
        Some(1)
    );
    assert_eq!(hud.weather.unwrap().phase, WeatherVisualPhase::AcidDownpour);
    assert!(
        !hud.perf_analyzer.visible,
        "Perf Analyzer HUD starts hidden until toggled by the player"
    );

    // -------------------------------------------------------------------------
    // 6b. Hierarchical Anatomy Slice (Issue #18):
    //     - Verify intact body parts boost Tempo/Bandwidth and stay hidden in HUD
    //     - Sever LeftIndexFinger -> ONLY "Left Index Finger (Missing)" appears
    //     - Sever LeftHand -> cascades 0 HP to all 5 left fingers & collapses HUD
    //       to ONLY "Left Hand (Missing)"
    //     - Damage HoloFaceplate (14/25) -> shows HP bar alongside collapsed Hand
    // -------------------------------------------------------------------------
    session
        .click(UiClick::DispatchCommand(CoreCommand::dispatch_contract(
            &SelectPawnCmd {
                pawn: Some(actors.runner_a),
            },
        )))
        .expect("focus Runner A for anatomy check");
    let snap_intact = session
        .simulation()
        .store()
        .get(entity_stat_snapshot_key(actors.runner_a))
        .unwrap()
        .expect("Runner A stat snapshot present");
    let tempo_intact = snap_intact.effective(TEMPO).expect("TEMPO registered");
    let bw_intact = snap_intact
        .effective(BANDWIDTH)
        .expect("BANDWIDTH registered");
    assert_eq!(
        snap_intact.effective_body_part(BodyPartId::HoloFaceplate),
        Some(25.0)
    );

    // Sever ONLY LeftIndexFinger -> Tempo drops by 0.1, Bandwidth by 0.05; HUD lists only finger.
    session
        .click(UiClick::DispatchCommand(CoreCommand::dispatch_contract(
            &SetStatCmd::new(actors.runner_a, anatomy_tags::LEFT_INDEX_FINGER, 0.0),
        )))
        .expect("sever LeftIndexFinger");
    session
        .checked_step(UiClick::StepFrames {
            frames: 1,
            dt_seconds: 0.05,
        })
        .expect("step 1 frame after severing finger");
    let snap_finger = session
        .simulation()
        .store()
        .get(entity_stat_snapshot_key(actors.runner_a))
        .unwrap()
        .unwrap();
    let tempo_finger = snap_finger.effective(TEMPO).unwrap();
    assert!(
        (tempo_finger - (tempo_intact - 0.1)).abs() < 1e-3,
        "missing LeftIndexFinger must remove +0.1 Tempo (intact={tempo_intact}, after_finger={tempo_finger})"
    );
    assert!(
        (snap_finger.effective(BANDWIDTH).unwrap() - (bw_intact - 0.05)).abs() < 1e-3,
        "missing LeftIndexFinger must remove +0.05 Bandwidth"
    );
    let tree_finger = session
        .simulation()
        .store()
        .get(UI_TREE_KEY)
        .unwrap()
        .expect("UiTree published");
    let anatomy_panel_finger = tree_finger
        .panels
        .iter()
        .find(|p| p.panel_id == "anatomy")
        .expect("ANATOMY panel present");
    let finger_titles: Vec<&str> = anatomy_panel_finger
        .nodes
        .iter()
        .filter_map(|n| match n {
            UiNode::SourceCard { title, .. } => Some(title.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(finger_titles, vec!["Left Index Finger (Missing)"]);

    // Sever LeftHand + damage HoloFaceplate (14/25) -> cascades 0 HP to all 5 left fingers,
    // removes LeftHand + all 5 fingers' boosts, and collapses HUD to ONLY Left Hand (Missing)
    // + damaged Holo Faceplate with HP bar!
    session
        .click(UiClick::DispatchCommand(CoreCommand::dispatch_contract(
            &SetStatCmd::new(actors.runner_a, anatomy_tags::LEFT_HAND, 0.0),
        )))
        .expect("sever LeftHand");
    session
        .click(UiClick::DispatchCommand(CoreCommand::dispatch_contract(
            &SetStatCmd::new(actors.runner_a, anatomy_tags::HOLO_FACEPLATE, 14.0),
        )))
        .expect("damage HoloFaceplate");
    session
        .checked_step(UiClick::StepFrames {
            frames: 1,
            dt_seconds: 0.05,
        })
        .expect("step 1 frame after severing hand and damaging faceplate");
    let snap_hand = session
        .simulation()
        .store()
        .get(entity_stat_snapshot_key(actors.runner_a))
        .unwrap()
        .unwrap();
    for finger in [
        BodyPartId::LeftThumb,
        BodyPartId::LeftIndexFinger,
        BodyPartId::LeftMiddleFinger,
        BodyPartId::LeftRingFinger,
        BodyPartId::LeftPinkyFinger,
    ] {
        assert_eq!(
            snap_hand.effective_body_part(finger),
            Some(0.0),
            "missing LeftHand must cascade 0 HP to {finger:?}"
        );
    }
    let tree_hand = session
        .simulation()
        .store()
        .get(UI_TREE_KEY)
        .unwrap()
        .expect("UiTree published");
    let anatomy_panel_hand = tree_hand
        .panels
        .iter()
        .find(|p| p.panel_id == "anatomy")
        .expect("ANATOMY panel present");
    let hand_titles: Vec<&str> = anatomy_panel_hand
        .nodes
        .iter()
        .filter_map(|n| match n {
            UiNode::SourceCard { title, .. } => Some(title.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(
        hand_titles,
        vec!["Left Hand (Missing)", "Holo Faceplate"],
        "HUD must collapse all 5 left fingers under Left Hand (Missing) and show damaged Holo Faceplate"
    );
    assert!(matches!(
        &anatomy_panel_hand.nodes[1],
        UiNode::SourceCard {
            kind: UiSourceCardKind::PassiveAugment {
                damaged_hp: Some((hp, max_hp)),
                ..
            },
            ..
        } if (*hp - 14.0).abs() < 1e-3 && (*max_hp - 25.0).abs() < 1e-3
    ));

    // -------------------------------------------------------------------------
    // 6c. Procedural Pawn Rig, 3-Tier Dynamic Socket Anchors & OLED Holo-Faceplate (Issue #20):
    //     - Verify RenderDelta carried Runner A's PawnRigSnapshot into RenderDeltaConsumer
    //     - Verify missing LeftHand omits LeftHand + all 5 left fingers from emitted primitives
    //     - Verify Nanomesh shifts RightArm outer_skin_point outward for OuterSkinPoint attachments
    //     - Verify HoloFaceplateState reflects damaged 14/25 amber visor tint & glitching
    // -------------------------------------------------------------------------
    let runner_a_rig = session
        .render_consumer()
        .renderable(actors.runner_a)
        .expect("Runner A renderable")
        .procedural_rig
        .clone()
        .expect("PawnRigSnapshot must arrive in RenderDeltaConsumer via RenderDelta::rig_updates");
    assert!(!runner_a_rig.is_socket_present(SocketId::LeftHand));
    assert!(runner_a_rig.faceplate.is_damaged());
    assert!(
        runner_a_rig.faceplate.damage_ratio > 0.40 && runner_a_rig.faceplate.damage_ratio < 0.50,
        "14/25 HoloFaceplate must report ~0.44 damage_ratio (got {})",
        runner_a_rig.faceplate.damage_ratio
    );
    assert!(
        runner_a_rig.faceplate.visor_rgb()[0] > 0.9 && runner_a_rig.faceplate.visor_rgb()[1] > 0.4,
        "damaged HoloFaceplate must shift to amber warning visor tint"
    );
    assert!(
        runner_a_rig.global_dermal_offset > 0.02,
        "active Dermal Nanomesh must shift global_dermal_offset outward"
    );

    // Compare RightArm outer_skin_point with Nanomesh active vs bare skin on a forearm blade.
    let blade = nanomesh_forearm_blade_attachment();
    let blade_origin_nanomesh = runner_a_rig.attachment_pawn_origin(&blade);
    let mut bare_rig = runner_a_rig.clone();
    bare_rig.global_dermal_offset = 0.0;
    let blade_origin_bare = bare_rig.attachment_pawn_origin(&blade);
    assert!(
        blade_origin_nanomesh[0] > blade_origin_bare[0] + 0.02,
        "Nanomesh must dynamically shift RightArm OuterSkinPoint attachment outward"
    );

    let mut rig_check_mesh = DynamicVoxelMesh::default();
    let pawn_prefab = session
        .prefab_registry()
        .resolve("slice_movement:runner_pawn", &[]);
    let rig_stats = append_procedural_pawn_rig(
        &mut rig_check_mesh,
        Vec3f::ZERO,
        &runner_a_rig,
        ExpressionVisual::Neutral,
        pawn_prefab,
        session.material_palette().effects(),
        false,
    );
    assert!(rig_stats.faceplate_emitted);
    assert!(rig_stats.sockets_emitted.contains(&SocketId::LeftArm));
    assert!(rig_stats.sockets_emitted.contains(&SocketId::RightHand));
    for missing_socket in [
        SocketId::LeftHand,
        SocketId::LeftThumb,
        SocketId::LeftIndexFinger,
        SocketId::LeftMiddleFinger,
        SocketId::LeftRingFinger,
        SocketId::LeftPinkyFinger,
    ] {
        assert!(
            !rig_stats.sockets_emitted.contains(&missing_socket),
            "procedural rig must omit {missing_socket:?} when LeftHand HP == 0"
        );
    }

    // -------------------------------------------------------------------------
    // 6d. Background Transport Layer & Anatomy-Driven Vertical Movement (Issue #25):
    //     - Early-game default climbing scales with limbs & Tempo (missing LeftHand
    //       on Runner A climbs slower than intact Runner B; boosting Tempo speeds up;
    //       missing both arms blocks climbing cleanly).
    //     - Mag-Rail: fast powered up/down; unpowered allows emergency slide-down ONLY.
    //     - Pneumatic Tube: ultra-fast transit for citizens & Light cargo; refuses/jams
    //       HeavyFreight when no Freight Lift is available.
    //     - Freight Lift: supports HeavyFreight & multi-pawn rides cleanly.
    // -------------------------------------------------------------------------
    // Both pawns climb vertically with zero transport shafts installed (no ladders/stairs!).
    session
        .click(UiClick::DispatchCommand(CoreCommand::dispatch_contract(
            &SetMoveTarget {
                entity: actors.runner_a,
                target: Vec3::new(1.0, 10.0, 1.0),
            },
        )))
        .expect("queue vertical climb for Runner A (missing LeftHand)");
    session
        .click(UiClick::DispatchCommand(CoreCommand::dispatch_contract(
            &SetMoveTarget {
                entity: actors.runner_b,
                target: Vec3::new(3.0, 10.0, 1.0),
            },
        )))
        .expect("queue vertical climb for intact Runner B");
    session
        .checked_step(UiClick::StepFrames {
            frames: 2,
            dt_seconds: 0.05,
        })
        .expect("step 2 frames of anatomy-driven vertical climbing");
    let climb_a = session
        .simulation()
        .store()
        .get(entity_movement_status_key(actors.runner_a))
        .unwrap()
        .expect("Runner A movement status published");
    let climb_b = session
        .simulation()
        .store()
        .get(entity_movement_status_key(actors.runner_b))
        .unwrap()
        .expect("Runner B movement status published");
    assert_eq!(climb_a.mode, VerticalTravelMode::Climbing);
    assert_eq!(climb_b.mode, VerticalTravelMode::Climbing);
    assert!(
        climb_a.last_vertical_speed < climb_b.last_vertical_speed,
        "missing LeftHand must slow climbing (a={}, b={})",
        climb_a.last_vertical_speed,
        climb_b.last_vertical_speed
    );

    // Boost Runner B Tempo -> climb speed increases smoothly.
    session
        .click(UiClick::DispatchCommand(CoreCommand::dispatch_contract(
            &ApplyStatModifierCmd::new(
                actors.runner_b,
                TEMPO,
                "climb_overclock",
                12.0,
                None,
                "slice-stat-baseline",
            )
            .with_max_delta(6.0),
        )))
        .expect("boost Runner B Tempo");
    session
        .checked_step(UiClick::StepFrames {
            frames: 2,
            dt_seconds: 0.05,
        })
        .expect("step 2 frames after Tempo boost");
    let climb_b_fast = session
        .simulation()
        .store()
        .get(entity_movement_status_key(actors.runner_b))
        .unwrap()
        .unwrap();
    assert!(
        climb_b_fast.last_vertical_speed > climb_b.last_vertical_speed * 1.4,
        "higher Tempo must boost vertical climbing speed"
    );

    // Park Runner A on its current floor so Runner B has sole claim on the capacity-1 Mag-Rail.
    let runner_a_pos = session
        .simulation()
        .entities()
        .get(actors.runner_a)
        .unwrap()
        .transform
        .position;
    session
        .click(UiClick::DispatchCommand(CoreCommand::dispatch_contract(
            &SetMoveTarget {
                entity: actors.runner_a,
                target: Vec3::new(
                    runner_a_pos.x,
                    runner_a_pos.y + climb_a.last_vertical_speed,
                    runner_a_pos.z,
                ),
            },
        )))
        .expect("park Runner A before single-rider Mag-Rail check");

    // Register powered Mag-Rail shaft at (3, -1) -> Runner B zips UP fast via MagRailUp!
    session
        .click(UiClick::DispatchCommand(CoreCommand::dispatch_contract(
            &RegisterTransportShaftCmd {
                shaft_id: 1,
                kind: TransportShaftKind::MagRail,
                x: 3,
                z: -1,
                min_y: 1,
                max_y: 15,
                powered: true,
            },
        )))
        .expect("register powered Mag-Rail shaft");
    session
        .checked_step(UiClick::StepFrames {
            frames: 3,
            dt_seconds: 0.05,
        })
        .expect("step 3 frames on powered Mag-Rail");
    let mag_up = session
        .simulation()
        .store()
        .get(entity_movement_status_key(actors.runner_b))
        .unwrap()
        .unwrap();
    assert_eq!(mag_up.mode, VerticalTravelMode::MagRailUp);
    assert_eq!(mag_up.active_shaft_id, Some(1));
    assert!(mag_up.last_vertical_speed > climb_b_fast.last_vertical_speed);

    // Cut power to Mag-Rail -> going DOWN uses emergency slide-down; going UP falls back to Climbing.
    session
        .click(UiClick::DispatchCommand(CoreCommand::dispatch_contract(
            &SetShaftPowerCmd {
                shaft_id: 1,
                powered: false,
            },
        )))
        .expect("cut power to Mag-Rail");
    session
        .click(UiClick::DispatchCommand(CoreCommand::dispatch_contract(
            &SetMoveTarget {
                entity: actors.runner_b,
                target: Vec3::new(3.0, 1.0, 1.0),
            },
        )))
        .expect("send Runner B down unpowered Mag-Rail");
    session
        .checked_step(UiClick::StepFrames {
            frames: 2,
            dt_seconds: 0.05,
        })
        .expect("step 2 frames on unpowered Mag-Rail emergency slide");
    let mag_slide = session
        .simulation()
        .store()
        .get(entity_movement_status_key(actors.runner_b))
        .unwrap()
        .unwrap();
    assert_eq!(mag_slide.mode, VerticalTravelMode::MagRailEmergencySlide);

    // Register powered Pneumatic Tube -> Light cargo automatically switches to PneumaticTube (3.20/tick)!
    session
        .click(UiClick::DispatchCommand(CoreCommand::dispatch_contract(
            &RegisterTransportShaftCmd {
                shaft_id: 2,
                kind: TransportShaftKind::PneumaticTube,
                x: 4,
                z: -1,
                min_y: 1,
                max_y: 15,
                powered: true,
            },
        )))
        .expect("register powered Pneumatic Tube");
    session
        .click(UiClick::DispatchCommand(CoreCommand::dispatch_contract(
            &SetPawnCargoCmd {
                entity: actors.runner_b,
                cargo: CargoClass::Light,
            },
        )))
        .expect("give Runner B Light cargo");
    session
        .click(UiClick::DispatchCommand(CoreCommand::dispatch_contract(
            &SetMoveTarget {
                entity: actors.runner_b,
                target: Vec3::new(3.0, 14.0, 1.0),
            },
        )))
        .expect("send Runner B up via Pneumatic Tube");
    session
        .checked_step(UiClick::StepFrames {
            frames: 2,
            dt_seconds: 0.05,
        })
        .expect("step 2 frames on Pneumatic Tube");
    let tube_status = session
        .simulation()
        .store()
        .get(entity_movement_status_key(actors.runner_b))
        .unwrap()
        .unwrap();
    assert_eq!(tube_status.mode, VerticalTravelMode::PneumaticTube);
    assert_eq!(tube_status.active_shaft_id, Some(2));
    assert!(tube_status.last_vertical_speed >= 3.0);

    // Switch Runner B to HeavyFreight with no FreightLift yet -> Pneumatic Tube rejects/blocks!
    session
        .click(UiClick::DispatchCommand(CoreCommand::dispatch_contract(
            &SetPawnCargoCmd {
                entity: actors.runner_b,
                cargo: CargoClass::HeavyFreight,
            },
        )))
        .expect("load HeavyFreight on Runner B");
    session
        .checked_step(UiClick::StepFrames {
            frames: 2,
            dt_seconds: 0.05,
        })
        .expect("step 2 frames verifying Pneumatic Tube rejects HeavyFreight");
    let heavy_blocked = session
        .simulation()
        .store()
        .get(entity_movement_status_key(actors.runner_b))
        .unwrap()
        .unwrap();
    assert_eq!(
        heavy_blocked.mode,
        VerticalTravelMode::BlockedHeavyCargoNoLift
    );

    // Register powered Open Industrial Freight Lift -> HeavyFreight routes onto FreightLift cleanly!
    session
        .click(UiClick::DispatchCommand(CoreCommand::dispatch_contract(
            &RegisterTransportShaftCmd {
                shaft_id: 3,
                kind: TransportShaftKind::FreightLift,
                x: 5,
                z: -1,
                min_y: 1,
                max_y: 15,
                powered: true,
            },
        )))
        .expect("register powered Freight Lift");
    session
        .checked_step(UiClick::StepFrames {
            frames: 2,
            dt_seconds: 0.05,
        })
        .expect("step 2 frames hauling HeavyFreight on Freight Lift");
    let lift_status = session
        .simulation()
        .store()
        .get(entity_movement_status_key(actors.runner_b))
        .unwrap()
        .unwrap();
    assert_eq!(lift_status.mode, VerticalTravelMode::FreightLift);
    assert_eq!(lift_status.active_shaft_id, Some(3));

    // Verify missing both arms completely blocks climbing capability on Runner A.
    session
        .click(UiClick::DispatchCommand(CoreCommand::dispatch_contract(
            &SetStatCmd::new(actors.runner_a, anatomy_tags::LEFT_ARM, 0.0),
        )))
        .expect("sever Runner A LeftArm");
    session
        .click(UiClick::DispatchCommand(CoreCommand::dispatch_contract(
            &SetStatCmd::new(actors.runner_a, anatomy_tags::RIGHT_ARM, 0.0),
        )))
        .expect("sever Runner A RightArm");
    session
        .click(UiClick::DispatchCommand(CoreCommand::dispatch_contract(
            &SetMoveTarget {
                entity: actors.runner_a,
                target: Vec3::new(1.0, 20.0, 1.0),
            },
        )))
        .expect("direct armless Runner A above shafts to verify climbing is blocked");
    session
        .checked_step(UiClick::StepFrames {
            frames: 2,
            dt_seconds: 0.05,
        })
        .expect("step 2 frames verifying armless climbing block");
    let blocked_limbs = session
        .simulation()
        .store()
        .get(entity_movement_status_key(actors.runner_a))
        .unwrap()
        .unwrap();
    assert_eq!(blocked_limbs.mode, VerticalTravelMode::BlockedMissingLimbs);
    assert!(!blocked_limbs.climb_capable);
    assert_eq!(blocked_limbs.last_vertical_speed, 0.0);

    // Re-power Mag-Rail so all 3 shafts are live for the save/load round-trip check below.
    session
        .click(UiClick::DispatchCommand(CoreCommand::dispatch_contract(
            &SetShaftPowerCmd {
                shaft_id: 1,
                powered: true,
            },
        )))
        .expect("re-power Mag-Rail");
    session
        .click(UiClick::DispatchCommand(CoreCommand::dispatch_contract(
            &SetPawnCargoCmd {
                entity: actors.runner_b,
                cargo: CargoClass::None,
            },
        )))
        .expect("unload HeavyFreight before stress phase");

    // -------------------------------------------------------------------------
    // 6e. Pawn Storage, Zero-Clone EntityId Containers & Multi-Material Derivation (Issue #29):
    //     - Zero-clone EntityId container pickup/drop & nested transfer
    //     - Multi-material % weight & armor derivation (BallisticVest vs PaddedJacket)
    //     - Explicit 10% fingerless glove & 0% cyber earring coverage
    //     - Shrink device compression preserving EntityId + SaveGameSnapshot round-trip
    // -------------------------------------------------------------------------
    let inv_mats = builtin_materials();
    let vest_spec = ballistic_vest_equipment_spec();
    let jacket_spec = padded_jacket_equipment_spec();
    assert!((vest_spec.thickness - jacket_spec.thickness).abs() < 1e-6);
    assert!(
        vest_spec.derived_weight_kg(&inv_mats, 1.0) > jacket_spec.derived_weight_kg(&inv_mats, 1.0)
    );
    assert!(
        vest_spec.derived_armor_rating(SocketId::Torso, &inv_mats)
            > jacket_spec.derived_armor_rating(SocketId::Torso, &inv_mats) * 4.0
    );
    let earring_spec = cyber_earring_equipment_spec();
    assert_eq!(earring_spec.coverage_for(SocketId::LeftEar), 0);
    assert_eq!(
        earring_spec.derived_armor_rating(SocketId::LeftEar, &inv_mats),
        0.0
    );
    let gloves_spec = fingerless_gloves_equipment_spec();
    assert_eq!(gloves_spec.coverage_for(SocketId::RightIndexFinger), 10);
    assert!(gloves_spec.derived_armor_rating(SocketId::RightIndexFinger, &inv_mats) > 0.0);

    let e2e_pack = chromaturm_core::EntityId::from_u64(0x9000_0001);
    let e2e_ingot = chromaturm_core::EntityId::from_u64(0x9000_0002);
    let e2e_vest = chromaturm_core::EntityId::from_u64(0x9000_0003);
    let pack_spec = courier_pack_equipment_spec();
    session
        .click(UiClick::DispatchCommand(CoreCommand::dispatch_contract(
            &RegisterItemCmd {
                entity: e2e_pack,
                name: "Courier Pack".into(),
                weight_kg: 1.4,
                volume_l: pack_spec.base_volume_l,
                composition: pack_spec.composition.clone(),
                equipment: Some(pack_spec),
                initial_location: EntityLocation::Placed(VoxelPos::new(2, 1, 1)),
            },
        )))
        .expect("register e2e pack");
    session
        .click(UiClick::DispatchCommand(CoreCommand::dispatch_contract(
            &RegisterItemCmd {
                entity: e2e_ingot,
                name: "Steel Ingot".into(),
                weight_kg: 6.0,
                volume_l: 3.0,
                composition: MaterialComposition::pure(MAT_STEEL),
                equipment: None,
                initial_location: EntityLocation::Placed(VoxelPos::new(2, 1, 1)),
            },
        )))
        .expect("register e2e ingot");
    session
        .click(UiClick::DispatchCommand(CoreCommand::dispatch_contract(
            &RegisterItemCmd {
                entity: e2e_vest,
                name: "Ballistic Vest".into(),
                weight_kg: 4.5,
                volume_l: vest_spec.base_volume_l,
                composition: vest_spec.composition.clone(),
                equipment: Some(vest_spec),
                initial_location: EntityLocation::Placed(VoxelPos::new(2, 1, 1)),
            },
        )))
        .expect("register e2e vest");
    session
        .click(UiClick::DispatchCommand(CoreCommand::dispatch_contract(
            &EquipItemCmd {
                wearer: actors.runner_b,
                item: e2e_pack,
                socket: SocketId::Torso,
                zone: SocketZone::TorsoBack,
            },
        )))
        .expect("equip pack on Runner B");
    session
        .click(UiClick::DispatchCommand(CoreCommand::dispatch_contract(
            &EquipItemCmd {
                wearer: actors.runner_b,
                item: e2e_vest,
                socket: SocketId::Torso,
                zone: SocketZone::TorsoFront,
            },
        )))
        .expect("equip vest on Runner B");
    session
        .click(UiClick::DispatchCommand(CoreCommand::dispatch_contract(
            &StoreInContainerCmd {
                actor: actors.runner_b,
                item: e2e_ingot,
                container: e2e_pack,
            },
        )))
        .expect("store ingot inside pack");
    session
        .checked_step(UiClick::StepFrames {
            frames: 1,
            dt_seconds: 0.05,
        })
        .expect("step 1 frame for inventory equip & store");

    let inv_b = session
        .simulation()
        .store()
        .get(entity_inventory_snapshot_key(actors.runner_b))
        .unwrap()
        .expect("Runner B inventory snapshot published");
    assert_eq!(inv_b.equipped.len(), 2);
    assert_eq!(inv_b.contained_items.len(), 1);
    assert_eq!(inv_b.contained_items[0].entity, e2e_ingot);

    // Drop loaded pack from Runner B and pick up on Runner A -> exact EntityIds intact!
    session
        .click(UiClick::DispatchCommand(CoreCommand::dispatch_contract(
            &DropEntityCmd {
                actor: actors.runner_b,
                item: e2e_pack,
                pos: VoxelPos::new(2, 1, 1),
            },
        )))
        .expect("drop loaded pack");
    session
        .click(UiClick::DispatchCommand(CoreCommand::dispatch_contract(
            &PickUpEntityCmd {
                carrier: actors.runner_a,
                item: e2e_pack,
            },
        )))
        .expect("pick up loaded pack on Runner A");
    session
        .click(UiClick::DispatchCommand(CoreCommand::dispatch_contract(
            &ApplyShrinkCmd {
                item: e2e_ingot,
                shrink_scale: 0.5,
            },
        )))
        .expect("shrink inner ingot preserving EntityId");
    session
        .checked_step(UiClick::StepFrames {
            frames: 1,
            dt_seconds: 0.05,
        })
        .expect("step 1 frame for zero-clone nested pack transfer");

    let inv_a = session
        .simulation()
        .store()
        .get(entity_inventory_snapshot_key(actors.runner_a))
        .unwrap()
        .expect("Runner A inventory snapshot published");
    assert_eq!(inv_a.carried_in_hands.len(), 1);
    assert_eq!(inv_a.carried_in_hands[0].entity, e2e_pack);
    assert_eq!(inv_a.contained_items.len(), 1);
    assert_eq!(inv_a.contained_items[0].entity, e2e_ingot);
    assert!((inv_a.contained_items[0].effective_weight_kg - 3.0).abs() < 1e-3);

    // Verify full SaveGameSnapshot round-trip preserves slice-inventory state losslessly.
    let inv_save = session.simulation().capture_save_snapshot();
    let inv_blob = inv_save
        .slice_snapshots
        .get("slice-inventory")
        .expect("SaveGameSnapshot must include slice-inventory binary state")
        .clone();
    let mut restored_inv = slice_inventory::InventorySlice::new();
    chromaturm_core::Slice::load(&mut restored_inv, inv_blob.clone())
        .expect("slice-inventory snapshot must reload cleanly");
    assert_eq!(
        chromaturm_core::Slice::save(&restored_inv).expect("re-save"),
        inv_blob
    );

    // -------------------------------------------------------------------------
    // 7. Perf Analyzer HUD + 200+ Pawn Multi-Block Stress Phase (Milestone 4a)
    //    - Toggle Perf Analyzer HUD open via UiClick::TogglePerfAnalyzer
    //    - Expand enclave across 2 voxel chunks & spawn 204 active runner pawns
    //    - Drive all 5 slices (movement, needs, acid-rain, faulty-vending, voxel-build)
    //      through active AcidDownpour + movement + dispensing ticks
    //    - Assert >= 200 active pawns, sorted per-slice timings, RenderPerfMetrics,
    //      and zero tick-time spikes exceeding PerfBudget
    // -------------------------------------------------------------------------
    let perf_toggle = session
        .click(UiClick::TogglePerfAnalyzer)
        .expect("click Perf Analyzer HUD toggle");
    assert_eq!(
        perf_toggle,
        ClickOutcome::PerfAnalyzerToggled { visible: true }
    );
    assert!(session.hud_snapshot().perf_analyzer.visible);

    // Build an 80-voxel multi-block enclave extension straddling chunks (0,0,0) and (1,0,0):
    // 8x8 floor slab (x=28..=35, z=0..=7, y=0) + 4x4 shelter canopy (x=28..=31, z=0..=3, y=4).
    for x in 28..=35 {
        for z in 0..=7 {
            let material = if x >= 32 {
                MAT_CATWALK_GRATE
            } else {
                MAT_NEON_CONCRETE
            };
            session
                .click(UiClick::BuildVoxel {
                    pos: VoxelPos::new(x, 0, z),
                    material,
                })
                .expect("queue multi-block enclave floor build");
        }
    }
    for x in 28..=31 {
        for z in 0..=3 {
            session
                .click(UiClick::BuildVoxel {
                    pos: VoxelPos::new(x, 4, z),
                    material: MAT_NEON_CONCRETE,
                })
                .expect("queue multi-block enclave shelter canopy");
        }
    }

    // Spawn 204 runner pawns across both sheltered and exposed zones (206 total runners, 207 entities).
    const STRESS_PAWN_COUNT: usize = 204;
    for i in 0..STRESS_PAWN_COUNT {
        let gx = 28.0 + (i % 8) as f32 + 0.25 * ((i / 64) as f32);
        let gz = ((i / 8) % 8) as f32 + 0.15 * ((i / 128) as f32);
        session
            .click(UiClick::DispatchCommand(CoreCommand::SpawnEntity(
                SpawnEntityCmd {
                    element_id: "slice_movement:runner_pawn".into(),
                    transform: Transform::from_xyz(gx, 1.0, gz),
                    mesh: None,
                },
            )))
            .expect("spawn stress runner pawn");
    }

    // Step 1 frame to spawn all 204 pawns and register them in slice-movement & slice-needs.
    let stress_spawn_step = match session
        .checked_step(UiClick::StepFrames {
            frames: 1,
            dt_seconds: 0.05,
        })
        .expect("step frame to materialize 204 stress pawns")
    {
        ClickOutcome::FramesStepped(summary) => summary,
        other => panic!("expected FramesStepped, got {other:?}"),
    };
    let stress_pawn_ids: Vec<_> = stress_spawn_step
        .deltas_consumed
        .iter()
        .flat_map(|d| d.spawned_renderables.iter().map(|s| s.entity))
        .collect();
    assert_eq!(stress_pawn_ids.len(), STRESS_PAWN_COUNT);

    // Issue SetMoveTarget contracts for every stress pawn so slice-movement steps all 204 pawns.
    for (idx, &pawn_id) in stress_pawn_ids.iter().enumerate() {
        let tx = 28.0 + ((idx + 3) % 8) as f32 + 0.5;
        let tz = (((idx / 8) + 4) % 8) as f32 + 0.5;
        session
            .click(UiClick::DispatchCommand(CoreCommand::dispatch_contract(
                &SetMoveTarget {
                    entity: pawn_id,
                    target: Vec3::new(tx, 1.0, tz),
                },
            )))
            .expect("dispatch SetMoveTarget for stress pawn");
    }

    // Also dispense synth-noodles for two stress pawns so slice-faulty-vending fires during stress.
    for &recipient in stress_pawn_ids.iter().take(2) {
        session
            .click(UiClick::DispenseItem {
                dispenser: actors.vending_machine,
                recipient,
                item_element_id: "slice_faulty_vending:synth_noodles".into(),
            })
            .expect("queue vending dispense during stress phase");
    }

    // Advance 10 ticks, trigger a mid-run async COW autosave on the 204+ pawn colony,
    // and continue advancing 10 more ticks while the background worker encodes & writes!
    let stress_step_a = match session
        .checked_step(UiClick::StepFrames {
            frames: 10,
            dt_seconds: 0.05,
        })
        .expect("step first 10 frames during 200+ pawn stress phase")
    {
        ClickOutcome::FramesStepped(summary) => summary,
        other => panic!("expected FramesStepped, got {other:?}"),
    };
    assert_eq!(stress_step_a.ticks_executed, 10);

    // Trigger async COW autosave mid-run and assert zero frame drop / zero deep voxel copy.
    let autosave_path = std::env::temp_dir().join(format!(
        "chromaturm_e2e_autosave_{}.save",
        std::process::id()
    ));
    let autosave_tmp = std::path::PathBuf::from(format!("{}.tmp", autosave_path.display()));
    let _ = fs::remove_file(&autosave_path);
    let _ = fs::remove_file(&autosave_tmp);

    let autosave_worker = AsyncAutosaveWorker::new();
    let handoff_start = Instant::now();
    let cow_snapshot = session.simulation().capture_save_snapshot();
    // Verify COW Arc<VoxelChunk> sharing (zero deep-copy of 32x32x32 voxel arrays).
    assert!(cow_snapshot.voxel_chunks.len() >= 2);
    for (&coord, snap_chunk) in &cow_snapshot.voxel_chunks {
        let live_chunk = session
            .simulation()
            .voxels()
            .chunk_arc(coord)
            .expect("live chunk present during COW capture");
        assert!(
            Arc::ptr_eq(snap_chunk, &live_chunk),
            "COW snapshot must share Arc<VoxelChunk> with live VoxelGrid"
        );
        assert!(Arc::strong_count(snap_chunk) >= 2);
    }
    let expected_autosave_tick = cow_snapshot.tick;
    autosave_worker.request_autosave(cow_snapshot, autosave_path.clone());
    let handoff_us = handoff_start.elapsed().as_micros();
    let max_handoff_us: u128 = if cfg!(debug_assertions) {
        50_000
    } else {
        5_000
    };
    assert!(
        handoff_us <= max_handoff_us,
        "COW autosave capture + handoff took {handoff_us}us (budget <= {max_handoff_us}us)"
    );

    // Continue advancing 10 more ticks concurrently while the background thread writes to disk!
    let stress_step_b = match session
        .checked_step(UiClick::StepFrames {
            frames: 10,
            dt_seconds: 0.05,
        })
        .expect("step remaining 10 frames during concurrent async autosave")
    {
        ClickOutcome::FramesStepped(summary) => summary,
        other => panic!("expected FramesStepped, got {other:?}"),
    };
    assert_eq!(stress_step_b.ticks_executed, 10);
    assert!(
        stress_step_a
            .deltas_consumed
            .iter()
            .chain(stress_step_b.deltas_consumed.iter())
            .any(|d| d.transform_updates.len() >= 150),
        "slice-movement must actively update transforms for 200+ stress pawns"
    );

    // Verify lossless background completion, zero leftover `.tmp`, and full 207-entity reload.
    let autosave_outcomes = autosave_worker.flush();
    assert_eq!(autosave_outcomes.len(), 1);
    let autosave_receipt = autosave_outcomes[0]
        .as_ref()
        .expect("background COW autosave must succeed");
    assert_eq!(autosave_receipt.tick, expected_autosave_tick);
    assert!(autosave_path.is_file());
    assert!(
        !autosave_tmp.exists(),
        "atomic rename must leave zero leftover .tmp file"
    );
    eprintln!(
        "[perf-e2e-autosave] tick={} handoff={}us bg_write={}us bytes={}",
        autosave_receipt.tick,
        handoff_us,
        autosave_receipt.elapsed_us,
        autosave_receipt.bytes_written,
    );

    let reloaded_save = SaveGameSnapshot::load_from_file(&autosave_path)
        .expect("204+ pawn autosave must reload and pass SHA-256 verification");
    assert_eq!(reloaded_save.sha256_bytes(), autosave_receipt.sha256);
    assert_eq!(
        reloaded_save.encode().len(),
        autosave_receipt.bytes_written,
        "deterministic re-encode must match exact autosave byte length"
    );
    assert_eq!(reloaded_save.entities.records.len(), 207);
    assert_eq!(reloaded_save.slice_snapshots.len(), gameplay_ids.len());
    // Restoring into a fresh Simulation with unmounted slices must preserve all slice
    // snapshots as dormant tombstones and retain opaque Tier 3 KV bytes across save/load.
    let mut reloaded_sim = Simulation::new(SimulationConfig::default());
    reloaded_sim
        .restore_save_snapshot(&reloaded_save)
        .expect("restoring 204+ pawn save snapshot into fresh Simulation must succeed");
    assert_eq!(reloaded_sim.entities().len(), 207);
    assert_eq!(reloaded_sim.voxels().solid_voxel_count(), 101);
    assert_eq!(
        reloaded_sim.dormant_slice_snapshots().len(),
        gameplay_ids.len(),
        "unmounted slices must remain preserved in dormant_slice_snapshots"
    );
    assert_eq!(
        reloaded_sim.store().get(BUILT_VOXEL_COUNT_KEY).unwrap(),
        Some(101),
        "opaque Tier 3 KV bytes must survive save/load even while owning slices are unmounted"
    );
    let reloaded_runner_a_stats = reloaded_sim
        .store()
        .get(entity_stat_snapshot_key(actors.runner_a))
        .unwrap()
        .expect("Runner A anatomy stats must survive save/load round-trip");
    assert_eq!(
        reloaded_runner_a_stats.effective_body_part(BodyPartId::LeftHand),
        Some(0.0)
    );
    assert_eq!(
        reloaded_runner_a_stats.effective_body_part(BodyPartId::LeftPinkyFinger),
        Some(0.0)
    );
    assert_eq!(
        reloaded_runner_a_stats.effective_body_part(BodyPartId::HoloFaceplate),
        Some(14.0)
    );
    let reloaded_transport = reloaded_sim
        .store()
        .get(TRANSPORT_NETWORK_KEY)
        .unwrap()
        .expect("background transport shafts must survive save/load round-trip");
    assert_eq!(reloaded_transport.shafts.len(), 3);
    assert_eq!(
        reloaded_transport.shafts[0].kind,
        TransportShaftKind::MagRail
    );
    assert_eq!(
        reloaded_transport.shafts[1].kind,
        TransportShaftKind::PneumaticTube
    );
    assert_eq!(
        reloaded_transport.shafts[2].kind,
        TransportShaftKind::FreightLift
    );
    assert_eq!(reloaded_transport.shafts[2].capacity, 4);
    assert!(
        reloaded_sim
            .store()
            .get(VENDING_MALFUNCTIONS_KEY)
            .unwrap()
            .is_some_and(|n| n >= 1)
    );
    // Re-saving and reloading the dormant simulation must round-trip byte-for-byte identically.
    let dormant_snap_a = reloaded_sim.capture_save_snapshot();
    let dormant_bytes_a = dormant_snap_a.encode();
    let dormant_decoded = SaveGameSnapshot::decode(&dormant_bytes_a)
        .expect("dormant tombstone save must decode cleanly");
    assert_eq!(dormant_decoded.encode(), dormant_bytes_a);
    assert_eq!(
        dormant_decoded.dormant_slice_snapshots.len(),
        gameplay_ids.len()
    );
    let _ = fs::remove_file(&autosave_path);

    // Exercise real chunk remeshing + frame stats wiring into RenderPerfMetrics / HudSnapshot.
    let dirty_stress_chunks = session.render_consumer_mut().drain_remesh_queue();
    assert!(
        dirty_stress_chunks.len() >= 2,
        "multi-block enclave build must dirty at least 2 voxel chunks, got {}",
        dirty_stress_chunks.len()
    );
    let mut mini_renderer =
        SoftwareRenderer::with_palette(64, 36, session.material_palette().clone());
    mini_renderer.set_cutaway_y(16);
    mini_renderer.sync_dirty_chunks(session.render_consumer().chunks(), &dirty_stress_chunks);
    let stress_dynamic = build_dynamic_voxel_mesh(
        session.render_consumer(),
        session.prefab_registry(),
        session.material_palette(),
        0.5,
        16,
        session.hud_snapshot().weather,
    );
    let stress_camera = Camera {
        position: Vec3f::new(42.0, 14.0, 18.0),
        target: Vec3f::new(31.5, 1.5, 3.5),
        up: Vec3f::Y,
        fov_y_degrees: 40.0,
        near: 0.25,
        far: 120.0,
    };
    let stress_frame_stats = mini_renderer.render_frame(&RenderFrameInput {
        camera: &stress_camera,
        lights: &[],
        cutaway_y: 16,
        front_cutaway_z: None,
        dynamic_mesh: Some(&stress_dynamic),
        weather: session.hud_snapshot().weather,
        ui_tree: None,
    });
    session.record_remesh_us(stress_frame_stats.remesh_us, dirty_stress_chunks.len());
    session.record_frame_stats(stress_frame_stats);

    let perf = session.perf_snapshot();
    let stress_hud = session.hud_snapshot();
    assert!(stress_hud.perf_analyzer.visible);
    assert!(
        stress_hud.perf_analyzer.active_entities >= 207,
        "Perf Analyzer HUD must report >= 200 active pawns (got {} entities)",
        stress_hud.perf_analyzer.active_entities
    );
    assert_eq!(stress_hud.renderable_count, 207);
    assert_eq!(stress_hud.solid_voxel_count, 101);
    assert_eq!(
        stress_hud.perf_analyzer.slices.len(),
        gameplay_ids.len(),
        "Perf Analyzer HUD must report timing rows for all mounted slices"
    );
    for &slice_id in &gameplay_ids {
        assert!(
            stress_hud
                .perf_analyzer
                .slices
                .iter()
                .any(|row| row.slice_id == slice_id),
            "Perf Analyzer missing timing row for {slice_id}"
        );
    }
    assert!(
        stress_hud
            .perf_analyzer
            .slices
            .windows(2)
            .all(|w| w[0].p95_us >= w[1].p95_us),
        "Perf Analyzer slice rows must be sorted hottest-first by p95_us"
    );
    assert!(
        stress_hud.perf_analyzer.render_perf.total_chunks_remeshed
            >= dirty_stress_chunks.len() as u64
    );
    assert!(stress_hud.perf_analyzer.render_perf.last_dynamic_entities >= 200);

    // Log actual observed microsecond timings & deterministic work counters for CI visibility.
    eprintln!(
        "[perf-e2e-200pawns] ticks={} samples={} entities={} p50={}us p95={}us max={}us last={}us remesh={}us render={}us",
        perf.tick,
        perf.sample_count,
        perf.active_entities(),
        perf.p50_us,
        perf.p95_us,
        perf.max_us,
        perf.last_us,
        stress_hud.perf_analyzer.render_perf.last_remesh_us,
        stress_hud.perf_analyzer.render_perf.last_render_us,
    );
    eprintln!(
        "[perf-e2e-work] events(last={},mean={},max={}) cmds(last={},mean={},max={}) kv_writes(last={},mean={},max={}) kv_bytes(last={},mean={},max={}) delta_bytes(last={},mean={},max={}) wasm_fuel(last={},mean={},max={})",
        perf.work.events_dispatched.last,
        perf.work.events_dispatched.mean,
        perf.work.events_dispatched.max,
        perf.work.commands_applied.last,
        perf.work.commands_applied.mean,
        perf.work.commands_applied.max,
        perf.work.kv_writes.last,
        perf.work.kv_writes.mean,
        perf.work.kv_writes.max,
        perf.work.kv_bytes_written.last,
        perf.work.kv_bytes_written.mean,
        perf.work.kv_bytes_written.max,
        perf.work.render_delta_bytes.last,
        perf.work.render_delta_bytes.mean,
        perf.work.render_delta_bytes.max,
        perf.work.wasm_fuel_consumed.last,
        perf.work.wasm_fuel_consumed.mean,
        perf.work.wasm_fuel_consumed.max,
    );
    assert_eq!(
        stress_hud.perf_analyzer.work, perf.work,
        "PerfAnalyzerPanel must project deterministic work counters verbatim"
    );
    for row in &perf.slices {
        eprintln!(
            "  [slice] {:22} last={:5}us p95={:5}us max={:5}us overruns={} warn={}",
            row.slice_id,
            row.last_us,
            row.p95_us,
            row.max_us,
            row.soft_overrun_count,
            row.soft_warning,
        );
    }

    // Primary regression gate: 100% deterministic, host-independent work-per-tick caps.
    // Catches O(N^2) loops, bus storms, KV write amplification, or accidental full-chunk
    // snapshot regressions with zero CPU-speed flakiness across any CI runner.
    // Full WASI journey with 207 entities measured 148M peak and 23M mean fuel.
    // Require real guest execution and leave headroom for compiler codegen changes.
    assert!(perf.work.wasm_fuel_consumed.mean > 0);
    let work_budget = DeterministicWorkBudget {
        // 29 slices (including slice-intel + slice-pawn-identity) measured 4_566 peak events on 207 pawns.
        max_events_dispatched: Some(4_800),
        max_commands_applied: Some(1_600),
        max_kv_writes: Some(800),
        // 28 slices + PawnRigSnapshot v2 identity fields measured 325_290 peak bytes on 207 pawns.
        max_kv_bytes_written: Some(340_000),
        max_render_delta_bytes: Some(220_000),
        max_wasm_fuel_consumed: Some(200_000_000),
        mean_events_dispatched: Some(750),
        mean_commands_applied: Some(350),
        mean_kv_writes: Some(500),
        mean_kv_bytes_written: Some(200_000),
        mean_render_delta_bytes: Some(40_000),
        mean_wasm_fuel_consumed: Some(32_000_000),
    };
    perf.check_work_budget(&work_budget)
        .unwrap_or_else(|violation| {
            panic!("200+ pawn stress phase exceeded deterministic work budget: {violation}")
        });
    assert!(
        perf.work.render_delta_bytes.last < 32_768,
        "steady-state tick must not re-ship full 64 KiB voxel chunk snapshots (got {} bytes)",
        perf.work.render_delta_bytes.last
    );

    // Secondary wall-clock spike guard kept intentionally generous so shared GitHub Actions
    // runners never flake on CPU contention; tight regression catching lives in `work_budget`.
    let stress_budget = if cfg!(debug_assertions) {
        PerfBudget {
            // Debug WASI host callbacks across 200+ pawns measured 1.27s p95.
            max_p95_tick_us: 2_500_000,
            max_single_tick_us: 4_000_000,
            slice_soft_warn_us: SLICE_SOFT_WARN_US,
        }
    } else {
        PerfBudget {
            max_p95_tick_us: 100_000,
            max_single_tick_us: 500_000,
            slice_soft_warn_us: SLICE_SOFT_WARN_US,
        }
    };
    perf.check_budget(&stress_budget)
        .unwrap_or_else(|violation| {
            panic!("200+ pawn stress phase exceeded wall-clock perf budget: {violation}")
        });

    // -------------------------------------------------------------------------
    // 8. Click Quit -> verify clean exit state, persisted `SlicesLock` snapshot,
    //    and zero errors
    // -------------------------------------------------------------------------
    assert_guests_active(session.simulation());
    let exit_report = match session.click(UiClick::Quit).expect("clean Quit succeeds") {
        ClickOutcome::Exited(report) => report,
        other => panic!("expected Exited report, got {other:?}"),
    };

    assert_eq!(session.screen(), AppScreen::Exited);
    assert_eq!(exit_report.final_screen, AppScreen::Exited);
    assert_eq!(exit_report.active_slices, gameplay_ids);
    assert_eq!(exit_report.solid_voxel_count, 101);
    assert_eq!(exit_report.renderable_count, 207);
    assert_eq!(exit_report.final_cutaway_y, 2);
    assert_eq!(exit_report.final_visual_scale, VisualScale::OpticalPbr);
    assert_eq!(exit_report.total_frames, 53);
    assert_eq!(exit_report.total_ticks, 54);
    assert_eq!(exit_report.total_deltas_consumed, 54);

    let reparsed_lock = SlicesLock::parse_toml(&exit_report.slices_lock_toml)
        .expect("persisted slices_lock.toml must parse cleanly");
    assert_eq!(reparsed_lock, exit_report.slices_lock);
    assert_eq!(reparsed_lock.entries.len(), workspace_ids.len() + 1);

    for &slice_id in &workspace_ids {
        let entry = reparsed_lock
            .get(slice_id)
            .unwrap_or_else(|| panic!("SlicesLock missing {slice_id}"));
        assert!(entry.enabled);
        assert_eq!(entry.sha256.len(), 64);
    }

    assert!(!reparsed_lock.get("slice-skipped").unwrap().enabled);
    let priv_entry = reparsed_lock
        .get("slice-cloud-telemetry")
        .expect("SlicesLock persisted opted-in privileged slice");
    assert!(priv_entry.enabled);
    assert!(
        priv_entry
            .approved_capabilities
            .contains(&Capability::HostPrivilegedEvents)
    );
    assert!(
        priv_entry
            .approved_capabilities
            .contains(&Capability::NetworkDomains(vec![
                "telemetry.megacorp.local:443".into()
            ]))
    );

    assert!(matches!(
        session.click(UiClick::SetCutawayFloor(8)),
        Err(SessionError::InvalidScreen {
            actual: AppScreen::Exited,
            ..
        })
    ));
    assert_eq!(
        session.click(UiClick::Quit),
        Err(SessionError::AlreadyExited)
    );

    // -------------------------------------------------------------------------
    // 9. Deterministic procedural worldgen slices (`slice-worldgen` + `slice-biomes-cyberpunk`):
    //    same seed -> bit-identical multi-stratum generation, modular prefab stamping,
    //    2.5D fog-of-war reveal, modified-chunk tracking, save/load round-trip, and
    //    clean unmount of `slice-biomes-cyberpunk`.
    // -------------------------------------------------------------------------
    let wg_seed = WorldSeed(0x2077_0027_5EED_0001);
    let run_worldgen = |seed: WorldSeed| {
        let mut sim = Simulation::new(SimulationConfig::default());
        sim.mount_slice(Box::new(WorldgenSlice::new(seed))).unwrap();
        sim.mount_slice(Box::new(build_cyberpunk_biomes_slice()))
            .unwrap();
        // Tick 0: register all 9 cyberpunk biomes & 5 modular room prefabs.
        sim.sim_tick();
        // Generate two vertical strata (Undercity + SunkenOldCity) across horizontal districts.
        sim.dispatch_contract_command(&GenerateRegionCmd::new(
            VoxelPos::new(0, -10, 0),
            VoxelPos::new(35, -1, 4),
        ));
        sim.dispatch_contract_command(&GenerateRegionCmd::new(
            VoxelPos::new(0, -42, 0),
            VoxelPos::new(21, -33, 4),
        ));
        sim.sim_tick();
        sim.sim_tick();

        let mut sample = Vec::new();
        for y in (-10..=-1).chain(-42..=-33) {
            for x in 0..=21 {
                for z in 0..=4 {
                    sample.push(sim.voxels().get(VoxelPos::new(x, y, z)));
                }
            }
        }
        (sim, sample)
    };

    let (mut wg_sim, sample_a) = run_worldgen(wg_seed);
    let (_wg_sim_b, sample_b) = run_worldgen(wg_seed);
    assert_eq!(
        sample_a, sample_b,
        "same WorldSeed must produce bit-identical multi-stratum voxels"
    );
    assert!(sample_a.iter().any(|&m| m != 0));

    let undercity_chunk = ChunkCoord::new(0, -1, 0);
    let sunken_chunk = ChunkCoord::new(0, -2, 0);
    let undercity_meta = wg_sim
        .store()
        .get(chunk_metadata_key(undercity_chunk))
        .unwrap()
        .expect("undercity chunk metadata");
    let sunken_meta = wg_sim
        .store()
        .get(chunk_metadata_key(sunken_chunk))
        .unwrap()
        .expect("sunken old city chunk metadata");
    assert_ne!(
        undercity_meta.primary_biome_id, sunken_meta.primary_biome_id,
        "vertical strata must select distinct registered biomes"
    );
    assert!(
        undercity_meta.prefabs_stamped >= 1,
        "modular room prefabs must stamp into generated strata"
    );
    assert!(!undercity_meta.modified);

    // 2.5D Fog-of-War reveal + external player modification tracking
    wg_sim.dispatch_contract_command(&RevealFogCmd::new(VoxelPos::new(8, -5, 2), 8));
    wg_sim.enqueue_command(CoreCommand::SetVoxel(SetVoxelCmd {
        pos: VoxelPos::new(4, -3, 2),
        material: 6,
    }));
    wg_sim.sim_tick();
    wg_sim.sim_tick();

    let updated_meta = wg_sim
        .store()
        .get(chunk_metadata_key(undercity_chunk))
        .unwrap()
        .unwrap();
    assert!(updated_meta.revealed_cells > 0);
    assert!(updated_meta.modified);
    assert!(
        !wg_sim
            .store()
            .get(chunk_metadata_key(sunken_chunk))
            .unwrap()
            .unwrap()
            .modified,
        "unmodified chunk must remain clean for lazy seed regeneration"
    );

    // Save/load round-trip preserves worldgen seed, fog, and modified chunks
    let wg_summary_before = wg_sim.store().get(WORLDGEN_STATUS_KEY).unwrap().unwrap();
    let wg_save_bytes = wg_sim.capture_save_snapshot().encode();
    let wg_decoded = SaveGameSnapshot::decode(&wg_save_bytes).unwrap();
    let mut wg_restored = Simulation::new(SimulationConfig::default());
    wg_restored
        .mount_slice(Box::new(WorldgenSlice::default()))
        .unwrap();
    wg_restored
        .mount_slice(Box::new(build_cyberpunk_biomes_slice()))
        .unwrap();
    wg_restored.restore_save_snapshot(&wg_decoded).unwrap();
    wg_restored.sim_tick();
    assert_eq!(
        wg_restored
            .store()
            .get(WORLDGEN_STATUS_KEY)
            .unwrap()
            .unwrap(),
        wg_summary_before
    );

    // Unmounting `slice-biomes-cyberpunk` prunes its biomes & prefabs and leaves
    // `slice-worldgen` cleanly intact with zero panics.
    wg_restored.queue_unmount_slice("slice-biomes-cyberpunk");
    wg_restored.sim_tick();
    assert_eq!(wg_restored.active_slice_ids(), vec!["slice-worldgen"]);
    let post_unmount = wg_restored
        .store()
        .get(WORLDGEN_STATUS_KEY)
        .unwrap()
        .unwrap();
    assert_eq!(post_unmount.registered_biomes, 0);
    assert_eq!(post_unmount.registered_prefabs, 0);
    wg_restored.dispatch_contract_command(&GenerateRegionCmd::new(
        VoxelPos::new(0, 16, 0),
        VoxelPos::new(15, 21, 4),
    ));
    wg_restored.sim_tick();

    // -------------------------------------------------------------------------
    // 10. Async multi-core COW batch pathfinding + dirty-chunk invalidation +
    //     dynamic `slice-jobs` queue, atomic reservations, pre-task hooks, and
    //     save/load round-trip (Issue #38):
    // -------------------------------------------------------------------------
    let mut job_sim = Simulation::new(SimulationConfig::default());
    job_sim
        .mount_slice(Box::new(MovementSlice::new(0.5)))
        .unwrap();
    job_sim.mount_slice(Box::new(JobsSlice::new())).unwrap();

    // Build a solid wall at x=3, y=0..=3, z=-2..=2 with a doorway at z=3.
    for y in 0..=3 {
        for z in -2..=2 {
            job_sim.enqueue_command(CoreCommand::SetVoxel(SetVoxelCmd {
                pos: VoxelPos::new(3, y, z),
                material: MAT_NEON_CONCRETE,
            }));
        }
    }
    job_sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "slice_movement:runner_pawn".into(),
        transform: Transform::from_xyz(1.5, 1.0, 1.5),
        mesh: None,
    }));
    job_sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "slice_movement:runner_pawn".into(),
        transform: Transform::from_xyz(1.5, 1.0, 0.5),
        mesh: None,
    }));
    job_sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "core:prop_static".into(),
        transform: Transform::from_xyz(5.5, 1.0, 1.5),
        mesh: None,
    }));
    job_sim.sim_tick(); // Tick 0: wall + entities spawned

    // Verify bit-for-bit determinism across 1 vs 4 worker threads on the COW snapshot.
    let cow_snap = job_sim.voxels().chunks_cow_snapshot();
    let sample_reqs = vec![
        (
            1,
            RequestAsyncPathCmd {
                request_id: 20,
                requester_entity: EntityId::new(1, 0),
                start: VoxelPos::new(1, 1, 1),
                goal: VoxelPos::new(5, 1, 1),
                cost_profile: PathCostProfile::default(),
            },
        ),
        (
            1,
            RequestAsyncPathCmd {
                request_id: 5,
                requester_entity: EntityId::new(2, 0),
                start: VoxelPos::new(1, 1, 0),
                goal: VoxelPos::new(5, 1, 1),
                cost_profile: PathCostProfile::default(),
            },
        ),
    ];
    let pool_single = AsyncPathPool::new(1);
    pool_single.submit_batch(cow_snap.clone(), sample_reqs.clone());
    let single_res = pool_single.drain_all_blocking();

    let pool_quad = AsyncPathPool::new(4);
    pool_quad.submit_batch(cow_snap, sample_reqs);
    let quad_res = pool_quad.drain_all_blocking();
    assert_eq!(
        single_res, quad_res,
        "async COW pathfinding must be bit-identical across 1 vs 4 workers"
    );
    assert_eq!(single_res[0].request_id, 5);
    assert_eq!(single_res[1].request_id, 20);
    assert!(
        single_res[0]
            .path
            .as_ref()
            .expect("path around wall")
            .iter()
            .all(|&p| job_sim.voxels().get(p) == 0),
        "resolved async path must avoid solid wall voxels"
    );

    // Enqueue two competing jobs targeting the same entity + register a pre-task hook.
    let j_ids = job_sim.entity_ids();
    let j_pawn_a = j_ids[0];
    let j_pawn_b = j_ids[1];
    let j_target = j_ids[2];

    job_sim.dispatch_contract_command(&RegisterPreTaskHookCmd {
        hook_id: "e2e:prep_hook".into(),
        owner_slice: "slice-jobs".into(),
        match_kind: Some(JobKind::Repair),
        match_tag: Some("prep".into()),
    });
    job_sim.dispatch_contract_command(&SetPawnWorkPriorityCmd {
        pawn: j_pawn_a,
        kind: JobKind::Repair,
        priority: JobPriority::URGENT,
        enabled: true,
    });
    job_sim.dispatch_contract_command(&EnqueueJobCmd {
        spec: JobSpec {
            job_id: JobId::new(10),
            kind: JobKind::Repair,
            title: "Repair Relay".into(),
            target_entity: Some(j_target),
            target_voxel: Some(VoxelPos::new(5, 1, 1)),
            required_work_ticks: 2,
            priority: JobPriority::URGENT,
            pre_task_hook_tag: Some("prep".into()),
        },
    });
    job_sim.dispatch_contract_command(&EnqueueJobCmd {
        spec: JobSpec {
            job_id: JobId::new(11),
            kind: JobKind::Build,
            title: "Competing Target Job".into(),
            target_entity: Some(j_target),
            target_voxel: Some(VoxelPos::new(5, 1, 1)),
            required_work_ticks: 2,
            priority: JobPriority::NORMAL,
            pre_task_hook_tag: None,
        },
    });
    job_sim.sim_tick(); // Tick 1: pawn A reserves & claims job 10, job 11 stays queued
    let jobs_snap_1 = job_sim.store().get(JOBS_SUMMARY_KEY).unwrap().unwrap();
    let job_10 = jobs_snap_1
        .jobs
        .iter()
        .find(|j| j.job_id == JobId::new(10))
        .unwrap();
    let job_11 = jobs_snap_1
        .jobs
        .iter()
        .find(|j| j.job_id == JobId::new(11))
        .unwrap();
    assert_eq!(job_10.assigned_pawn, Some(j_pawn_a));
    assert_eq!(job_10.status, JobStatus::InProgress);
    assert_eq!(job_11.status, JobStatus::Queued);
    assert_ne!(job_11.assigned_pawn, Some(j_pawn_b));

    // Prepend an opportunistic sub-job ahead of job 10 -> pauses job 10 until sub-job completes!
    job_sim.dispatch_contract_command(&PrependSubJobCmd {
        parent_job_id: JobId::new(10),
        sub_job: JobSpec {
            job_id: JobId::new(100),
            kind: JobKind::Custom(1),
            title: "Pocket Fill Prep".into(),
            target_entity: None,
            target_voxel: None,
            required_work_ticks: 1,
            priority: JobPriority::URGENT,
            pre_task_hook_tag: None,
        },
    });
    job_sim.sim_tick();
    let jobs_snap_blocked = job_sim.store().get(JOBS_SUMMARY_KEY).unwrap().unwrap();
    assert_eq!(
        jobs_snap_blocked
            .jobs
            .iter()
            .find(|j| j.job_id == JobId::new(10))
            .unwrap()
            .status,
        JobStatus::Blocked
    );

    // Trigger a dirty-chunk voxel edit along the path, then step until sub-job finishes & parent resumes.
    job_sim.enqueue_command(CoreCommand::SetVoxel(SetVoxelCmd {
        pos: VoxelPos::new(3, 1, 4),
        material: MAT_NEON_CONCRETE,
    }));
    job_sim.sim_tick();
    let jobs_snap_resumed = job_sim.store().get(JOBS_SUMMARY_KEY).unwrap().unwrap();
    assert_eq!(
        jobs_snap_resumed
            .jobs
            .iter()
            .find(|j| j.job_id == JobId::new(10))
            .unwrap()
            .status,
        JobStatus::InProgress
    );

    // Save/load round-trip preserves `slice-jobs` state & hooks deterministically.
    let job_save = job_sim.capture_save_snapshot().encode();
    let job_decoded = SaveGameSnapshot::decode(&job_save).unwrap();
    let mut job_restored = Simulation::new(SimulationConfig::default());
    job_restored
        .mount_slice(Box::new(MovementSlice::new(0.5)))
        .unwrap();
    job_restored
        .mount_slice(Box::new(JobsSlice::new()))
        .unwrap();
    job_restored.restore_save_snapshot(&job_decoded).unwrap();
    job_restored.sim_tick();
    let restored_jobs = job_restored.store().get(JOBS_SUMMARY_KEY).unwrap().unwrap();
    assert_eq!(restored_jobs.registered_hooks, 1);
    assert!(restored_jobs.total_completed >= 1);

    // -------------------------------------------------------------------------
    // 11. Dynamic field disassembly & assembly (Issue #28 — no bench required):
    //     derived Assembly skill (`Tempo` + `Assembly XP` + `WristTorch` + intact
    //     hands/fingers), `60% Steel + 40% Synthweave` multi-material scrap yields,
    //     field assembly, and deterministic save/load round-trip.
    // -------------------------------------------------------------------------
    let mut disasm_sim = Simulation::new(SimulationConfig::default());
    disasm_sim
        .mount_slice(Box::new(MovementSlice::new(1.0)))
        .unwrap();
    disasm_sim
        .mount_slice(Box::new(PawnStatsSlice::new()))
        .unwrap();
    disasm_sim
        .mount_slice(Box::new(build_baseline_stats_slice()))
        .unwrap();
    disasm_sim
        .mount_slice(Box::new(AnatomySlice::new()))
        .unwrap();
    disasm_sim
        .mount_slice(Box::new(InventorySlice::new()))
        .unwrap();
    disasm_sim
        .mount_slice(Box::new(UiBaseSlice::new()))
        .unwrap();
    disasm_sim.mount_slice(Box::new(JobsSlice::new())).unwrap();
    disasm_sim
        .mount_slice(Box::new(DisassemblySlice::new()))
        .unwrap();

    disasm_sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "slice_movement:runner_pawn".into(),
        transform: Transform::from_xyz(4.5, 1.0, 2.5),
        mesh: None,
    }));
    disasm_sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "slice_inventory:ballistic_vest".into(),
        transform: Transform::from_xyz(4.5, 1.0, 2.5),
        mesh: None,
    }));
    disasm_sim.sim_tick();
    let d_ids = disasm_sim.entity_ids();
    let d_pawn = d_ids[0];
    let d_vest = d_ids[1];

    // Equip WristTorch + raise Tempo -> verify derived Assembly skill & missing-hand scaling.
    disasm_sim.dispatch_contract_command(&SetStatCmd::new(d_pawn, TEMPO, 24.0));
    disasm_sim.dispatch_contract_command(&SetStatCmd::new(d_pawn, WRIST_TORCH_HP, 30.0));
    disasm_sim.sim_tick();
    disasm_sim.sim_tick();
    let skill_intact = disasm_sim
        .store()
        .get(entity_stat_snapshot_key(d_pawn))
        .unwrap()
        .unwrap()
        .effective(ASSEMBLY_SKILL)
        .unwrap();
    assert!(skill_intact > 19.0);

    disasm_sim.dispatch_contract_command(&SetStatCmd::new(d_pawn, anatomy_tags::LEFT_HAND, 0.0));
    disasm_sim.sim_tick();
    disasm_sim.sim_tick();
    let skill_one_hand = disasm_sim
        .store()
        .get(entity_stat_snapshot_key(d_pawn))
        .unwrap()
        .unwrap()
        .effective(ASSEMBLY_SKILL)
        .unwrap();
    assert!(skill_one_hand < skill_intact * 0.60);

    // Restore LeftHand and disassemble the 60% Steel + 40% Synthweave ballistic vest in the field!
    disasm_sim.dispatch_contract_command(&SetStatCmd::new(d_pawn, anatomy_tags::LEFT_HAND, 20.0));
    disasm_sim
        .dispatch_contract_command(&DesignateDisassembleCmd::new(d_vest, JobPriority::URGENT));
    for _ in 0..10 {
        disasm_sim.sim_tick();
    }
    let d_summary = disasm_sim
        .store()
        .get(DISASSEMBLY_SUMMARY_KEY)
        .unwrap()
        .unwrap();
    assert_eq!(d_summary.completed_disassemblies, 1);
    assert!(d_summary.total_scrap_spawned_kg > 3.0);
    assert!(!disasm_sim.entity_ids().contains(&d_vest));
    assert!(
        disasm_sim
            .store()
            .get(entity_stat_snapshot_key(d_pawn))
            .unwrap()
            .unwrap()
            .effective(ASSEMBLY_XP)
            .unwrap()
            > 0.0
    );

    // Both Steel & Synthweave scrap entities spawned proportionally from the 60/40 vest.
    let scrap_ids: Vec<_> = disasm_sim
        .entity_ids()
        .into_iter()
        .filter(|&id| id != d_pawn)
        .collect();
    assert_eq!(scrap_ids.len(), 2);

    // Assemble a Field Patch Kit right in the field using the recovered scrap!
    disasm_sim.dispatch_contract_command(&DesignateAssembleCmd {
        recipe_id: RECIPE_ASM_FIELD_PATCH_KIT.into(),
        location: VoxelPos::new(4, 1, 2),
        material_entities: scrap_ids,
        priority: JobPriority::URGENT,
    });
    for _ in 0..10 {
        disasm_sim.sim_tick();
    }
    let d_after = disasm_sim
        .store()
        .get(DISASSEMBLY_SUMMARY_KEY)
        .unwrap()
        .unwrap();
    assert_eq!(d_after.completed_assemblies, 1);

    // Save/load round-trip preserves disassembly counters & recipes deterministically.
    let d_save = disasm_sim.capture_save_snapshot().encode();
    let d_decoded = SaveGameSnapshot::decode(&d_save).unwrap();
    let mut d_restored = Simulation::new(SimulationConfig::default());
    d_restored
        .mount_slice(Box::new(MovementSlice::new(1.0)))
        .unwrap();
    d_restored
        .mount_slice(Box::new(PawnStatsSlice::new()))
        .unwrap();
    d_restored
        .mount_slice(Box::new(build_baseline_stats_slice()))
        .unwrap();
    d_restored
        .mount_slice(Box::new(AnatomySlice::new()))
        .unwrap();
    d_restored
        .mount_slice(Box::new(InventorySlice::new()))
        .unwrap();
    d_restored
        .mount_slice(Box::new(UiBaseSlice::new()))
        .unwrap();
    d_restored.mount_slice(Box::new(JobsSlice::new())).unwrap();
    d_restored
        .mount_slice(Box::new(DisassemblySlice::new()))
        .unwrap();
    d_restored.restore_save_snapshot(&d_decoded).unwrap();
    d_restored.sim_tick();
    let d_restored_summary = d_restored
        .store()
        .get(DISASSEMBLY_SUMMARY_KEY)
        .unwrap()
        .unwrap();
    assert_eq!(d_restored_summary.completed_disassemblies, 1);
    assert_eq!(d_restored_summary.completed_assemblies, 1);

    // -------------------------------------------------------------------------
    // 12. Pawn Common Sense AI (Issue #34):
    //     - Opportunistic pocket-fill before heavy haul (strictly gated to
    //       revealed fog-of-war & safe non-hazard tiles within radius N,
    //       respecting reservations & personal container weight/volume).
    //     - Automatic Shrink Ray prep queuing ahead of bulky furniture haul
    //       with double-shrink protection.
    //     - Slice-extensible opportunity rules + lossless save/load round-trip.
    // -------------------------------------------------------------------------
    let mut cs_sim = Simulation::new(SimulationConfig::default());
    cs_sim
        .mount_slice(Box::new(MovementSlice::new(1.5)))
        .unwrap();
    cs_sim.mount_slice(Box::new(InventorySlice::new())).unwrap();
    cs_sim.mount_slice(Box::new(UiBaseSlice::new())).unwrap();
    cs_sim
        .mount_slice(Box::new(WorldgenSlice::new(WorldSeed(0x34E2))))
        .unwrap();
    cs_sim.mount_slice(Box::new(JobsSlice::new())).unwrap();
    cs_sim
        .mount_slice(Box::new(CommonSenseSlice::new()))
        .unwrap();

    cs_sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "slice_movement:runner_pawn".into(),
        transform: Transform::from_xyz(5.5, 1.0, 2.5),
        mesh: None,
    }));
    cs_sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "core:prop_static".into(),
        transform: Transform::from_xyz(6.5, 1.0, 2.5),
        mesh: None,
    }));
    cs_sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "core:item_generic".into(),
        transform: Transform::from_xyz(5.5, 1.0, 2.5),
        mesh: None,
    }));
    cs_sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "core:item_generic".into(),
        transform: Transform::from_xyz(7.5, 1.0, 2.5),
        mesh: None,
    }));
    cs_sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "core:item_generic".into(),
        transform: Transform::from_xyz(12.1, 1.0, 2.5),
        mesh: None,
    }));
    cs_sim.sim_tick();

    let cs_ids = cs_sim.entity_ids();
    let cs_pawn = cs_ids[0];
    let cs_fridge = cs_ids[1];
    let cs_loot_safe = cs_ids[2];
    let cs_loot_hazard = cs_ids[3];
    let cs_loot_fog = cs_ids[4];
    let cs_shrink_ray = chromaturm_core::EntityId::from_u64(0x9000_0E2E);

    // Reveal fog cells x=0..=2 (voxels 0..=11) so `cs_loot_fog` at x=12 stays behind fog-of-war.
    cs_sim.dispatch_contract_command(&RevealFogCmd::new(VoxelPos::new(5, 1, 2), 2));
    cs_sim.dispatch_contract_command(&SetHazardTileCmd {
        pos: VoxelPos::new(7, 1, 2),
        kind: HazardKind::AcidPool,
        active: true,
    });
    let ray_spec = shrink_ray_equipment_spec();
    cs_sim.dispatch_contract_command(&RegisterItemCmd {
        entity: cs_shrink_ray,
        name: SHRINK_RAY_ITEM_NAME.into(),
        weight_kg: 1.2,
        volume_l: ray_spec.base_volume_l,
        composition: MaterialComposition::pure(MAT_STEEL),
        equipment: Some(ray_spec),
        initial_location: EntityLocation::CarriedBy(cs_pawn),
    });
    cs_sim.dispatch_contract_command(&EquipItemCmd {
        wearer: cs_pawn,
        item: cs_shrink_ray,
        socket: SocketId::RightHand,
        zone: SocketZone::Default,
    });
    cs_sim.dispatch_contract_command(&RegisterPrepToolCmd {
        item_entity: cs_shrink_ray,
        shrink_scale: 0.25,
    });
    for (ent, name, w, v, pos) in [
        (
            cs_fridge,
            "Bulky Fridge",
            60.0,
            100.0,
            VoxelPos::new(6, 1, 2),
        ),
        (cs_loot_safe, "Safe Cells", 2.0, 2.5, VoxelPos::new(5, 1, 2)),
        (
            cs_loot_hazard,
            "Acid Scrap",
            1.5,
            2.0,
            VoxelPos::new(7, 1, 2),
        ),
        (cs_loot_fog, "Fog Scrap", 1.5, 2.0, VoxelPos::new(12, 1, 2)),
    ] {
        cs_sim.dispatch_contract_command(&RegisterItemCmd {
            entity: ent,
            name: name.into(),
            weight_kg: w,
            volume_l: v,
            composition: MaterialComposition::pure(MAT_STEEL),
            equipment: None,
            initial_location: EntityLocation::Placed(pos),
        });
    }
    cs_sim.dispatch_contract_command(&RegisterOpportunityRuleCmd {
        spec: OpportunityRuleSpec {
            rule_id: "e2e:sweep_before_repair".into(),
            owner_slice: "slice-jobs".into(),
            match_job_kind: JobKind::Repair,
            search_radius: 4.0,
            require_visible: true,
            require_safe: true,
            required_target_tag: None,
            sub_job_kind: JobKind::Custom(JOB_KIND_CUSTOM_OPPORTUNITY),
            sub_job_title: "Sweep Worksite".into(),
            work_ticks: 1,
        },
    });
    cs_sim.sim_tick();

    // Heavy haul triggers BOTH Shrink Ray prep AND opportunistic pocket-fill!
    cs_sim.dispatch_contract_command(&EnqueueJobCmd {
        spec: JobSpec {
            job_id: JobId::new(201),
            kind: JobKind::Haul,
            title: "Haul Bulky Fridge".into(),
            target_entity: Some(cs_fridge),
            target_voxel: Some(VoxelPos::new(6, 1, 2)),
            required_work_ticks: 2,
            priority: JobPriority::URGENT,
            pre_task_hook_tag: None,
        },
    });
    for _ in 0..10 {
        cs_sim.sim_tick();
    }
    let cs_summary = cs_sim
        .store()
        .get(COMMON_SENSE_SUMMARY_KEY)
        .unwrap()
        .expect("CommonSenseSummarySnapshot published");
    assert_eq!(cs_summary.pocket_fills_completed, 1);
    assert_eq!(cs_summary.shrink_preps_completed, 1);
    assert_eq!(cs_summary.fog_blocked_candidates, 1);
    assert_eq!(cs_summary.hazard_blocked_candidates, 1);
    let cs_inv = cs_sim
        .store()
        .get(entity_inventory_snapshot_key(cs_pawn))
        .unwrap()
        .unwrap();
    assert!(
        cs_inv
            .contained_items
            .iter()
            .any(|i| i.entity == cs_loot_safe),
        "safe visible loot must be pocket-filled into pawn container"
    );
    let cs_world = cs_sim
        .store()
        .get(lib_inventory_contract::WORLD_ITEMS_SNAPSHOT_KEY)
        .unwrap()
        .unwrap();
    let cs_fridge_rec = cs_world
        .items
        .iter()
        .find(|i| i.entity == cs_fridge)
        .expect("fridge still tracked");
    assert!(
        (cs_fridge_rec.shrink_scale - 0.25).abs() < 1e-4,
        "Shrink Ray auto-prep must compress bulky fridge to 0.25 scale"
    );

    // Trigger custom opportunity rule on a Repair job.
    cs_sim.dispatch_contract_command(&EnqueueJobCmd {
        spec: JobSpec {
            job_id: JobId::new(202),
            kind: JobKind::Repair,
            title: "Repair Relay".into(),
            target_entity: None,
            target_voxel: Some(VoxelPos::new(5, 1, 2)),
            required_work_ticks: 1,
            priority: JobPriority::URGENT,
            pre_task_hook_tag: None,
        },
    });
    for _ in 0..6 {
        cs_sim.sim_tick();
    }
    let cs_after = cs_sim
        .store()
        .get(COMMON_SENSE_SUMMARY_KEY)
        .unwrap()
        .unwrap();
    assert_eq!(cs_after.custom_rules_triggered, 1);

    // Save/load round-trip preserves slice-common-sense state deterministically.
    let cs_save = cs_sim.capture_save_snapshot().encode();
    let cs_decoded = SaveGameSnapshot::decode(&cs_save).unwrap();
    let mut cs_restored = Simulation::new(SimulationConfig::default());
    cs_restored
        .mount_slice(Box::new(MovementSlice::new(1.5)))
        .unwrap();
    cs_restored
        .mount_slice(Box::new(InventorySlice::new()))
        .unwrap();
    cs_restored
        .mount_slice(Box::new(UiBaseSlice::new()))
        .unwrap();
    cs_restored
        .mount_slice(Box::new(WorldgenSlice::new(WorldSeed(0x34E2))))
        .unwrap();
    cs_restored.mount_slice(Box::new(JobsSlice::new())).unwrap();
    cs_restored
        .mount_slice(Box::new(CommonSenseSlice::new()))
        .unwrap();
    cs_restored.restore_save_snapshot(&cs_decoded).unwrap();
    cs_restored.sim_tick();
    let cs_restored_summary = cs_restored
        .store()
        .get(COMMON_SENSE_SUMMARY_KEY)
        .unwrap()
        .unwrap();
    assert_eq!(cs_restored_summary.pocket_fills_completed, 1);
    assert_eq!(cs_restored_summary.shrink_preps_completed, 1);
    assert_eq!(cs_restored_summary.custom_rules_triggered, 1);

    // -------------------------------------------------------------------------
    // 13. Entity Provenance History, Deterministic Cyberpunk Name Registry &
    //     Field Jury-Rigging (Issue #31):
    //     - Deterministic cyberpunk name generation + persistent registry
    //     - Actor-despawn-safe provenance lineage ("Fibblecorp Security Drone
    //       Herbert shot this arm on day 3z5")
    //     - Field jury-rigging on a missing limb (restores partial HP, applies
    //       -Stability tradeoff, mounts mismatched industrial prosthetic on the
    //       procedural rig, appends lineage to both salvage part & pawn, and
    //       guards against intact parts & double-installation)
    //     - Lossless SaveGameSnapshot save/load round-trip
    // -------------------------------------------------------------------------
    let mut prov_sim = Simulation::new(SimulationConfig::default());
    prov_sim
        .mount_slice(Box::new(PawnStatsSlice::new()))
        .unwrap();
    prov_sim
        .mount_slice(Box::new(build_baseline_stats_slice()))
        .unwrap();
    prov_sim.mount_slice(Box::new(AnatomySlice::new())).unwrap();
    prov_sim.mount_slice(Box::new(UiBaseSlice::new())).unwrap();
    prov_sim
        .mount_slice(Box::new(ProvenanceSlice::new()))
        .unwrap();

    prov_sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "core:actor_pawn".into(),
        transform: Transform::from_xyz(2.0, 1.0, 2.0),
        mesh: None,
    }));
    prov_sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "corp:security_drone".into(),
        transform: Transform::from_xyz(4.0, 1.0, 2.0),
        mesh: None,
    }));
    prov_sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "salvage:derelict_drone".into(),
        transform: Transform::from_xyz(3.0, 1.0, 2.0),
        mesh: None,
    }));
    prov_sim.sim_tick();

    let prov_ids = prov_sim.entity_ids();
    let prov_pawn = prov_ids[0];
    let prov_drone = prov_ids[1];
    let prov_salvage = prov_ids[2];

    // Deterministic name generation + explicit actor naming.
    prov_sim.dispatch_contract_command(
        &GenerateEntityNameCmd::new(prov_salvage, pool::SALVAGE).with_corp_hint("Fibblecorp"),
    );
    prov_sim.dispatch_contract_command(&AssignEntityNameCmd::new(
        prov_drone,
        "Fibblecorp Security Drone Herbert",
        pool::DRONE,
    ));
    prov_sim.dispatch_contract_command(
        &RecordProvenanceCmd::new(prov_pawn, ProvenanceEventKind::Shot, "shot this arm")
            .with_actor(prov_drone)
            .with_part(BodyPartId::LeftArm)
            .with_tick(cyberpunk_day_tick(3, 'z', 5)),
    );
    // Sever LeftArm so the pawn has a missing anatomical socket ready for field jury-rigging.
    prov_sim.dispatch_contract_command(&SetStatCmd::new(prov_pawn, anatomy_tags::LEFT_ARM, 0.0));
    prov_sim.sim_tick();
    prov_sim.sim_tick();

    // Despawn Herbert; pawn's provenance entry must remain 100% readable!
    prov_sim.enqueue_command(CoreCommand::DespawnEntity(prov_drone));
    prov_sim.sim_tick();

    let pawn_prov_before = prov_sim
        .store()
        .get(entity_provenance_key(prov_pawn))
        .unwrap()
        .expect("pawn provenance snapshot");
    assert_eq!(
        pawn_prov_before.entries[0].format_line(),
        "Fibblecorp Security Drone Herbert shot this arm on day 3z5"
    );

    let stab_before = prov_sim
        .store()
        .get(entity_stat_snapshot_key(prov_pawn))
        .unwrap()
        .unwrap()
        .effective(STABILITY)
        .expect("Stability stat");

    // Guard check: intact RightArm must be rejected.
    prov_sim.dispatch_contract_command(&JuryRigPartCmd::new(
        prov_pawn,
        BodyPartId::RightArm,
        prov_salvage,
    ));
    // Valid field jury-rig on missing LeftArm (on-the-spot field disassembly + bolt-on).
    prov_sim.dispatch_contract_command(
        &JuryRigPartCmd::new(prov_pawn, BodyPartId::LeftArm, prov_salvage)
            .with_field_disassembly(true),
    );
    prov_sim.sim_tick();
    prov_sim.sim_tick();

    // Guard check: double-installing the same salvage entity onto another missing socket must be rejected.
    prov_sim.dispatch_contract_command(&SetStatCmd::new(prov_pawn, anatomy_tags::RIGHT_ARM, 0.0));
    prov_sim.sim_tick();
    prov_sim.dispatch_contract_command(&JuryRigPartCmd::new(
        prov_pawn,
        BodyPartId::RightArm,
        prov_salvage,
    ));
    prov_sim.sim_tick();

    let prov_stats_after = prov_sim
        .store()
        .get(entity_stat_snapshot_key(prov_pawn))
        .unwrap()
        .unwrap();
    let left_arm_hp = prov_stats_after
        .effective_body_part(BodyPartId::LeftArm)
        .expect("LeftArm HP");
    assert!(
        left_arm_hp > 0.0 && left_arm_hp < BodyPartId::LeftArm.max_hp(),
        "field jury-rigging must restore partial LeftArm HP (got {left_arm_hp})"
    );
    let stab_after = prov_stats_after
        .effective(STABILITY)
        .expect("Stability stat after jury-rig");
    assert!(
        stab_after < stab_before - 1.5,
        "field jury-rigging must apply -Stability tradeoff (before={stab_before}, after={stab_after})"
    );

    // Procedural rig must carry the visibly mismatched industrial salvage prosthetic attachment.
    let prov_rig = prov_sim
        .store()
        .get(chromaturm_core::entity_pawn_rig_key(prov_pawn))
        .unwrap()
        .expect("PawnRigSnapshot published for jury-rigged pawn");
    assert!(
        prov_rig.attachments.iter().any(|att| {
            att.socket == SocketId::LeftArm
                && att.replaces_base
                && att.attachment_id.starts_with("slice_provenance:jury_rig:")
        }),
        "procedural rig must mount mismatched salvage prosthetic on LeftArm"
    );

    // Both salvage part and recipient pawn lineages record the jury-rigging event.
    let salvage_prov = prov_sim
        .store()
        .get(entity_provenance_key(prov_salvage))
        .unwrap()
        .expect("salvage provenance");
    assert!(
        salvage_prov
            .entries
            .iter()
            .any(|e| e.kind == ProvenanceEventKind::JuryRigged),
        "salvage entity must record JuryRigged lineage"
    );
    let prov_summary = prov_sim
        .store()
        .get(PROVENANCE_SUMMARY_KEY)
        .unwrap()
        .expect("ProvenanceSummarySnapshot");
    assert_eq!(prov_summary.active_jury_rigs, 1);
    assert_eq!(prov_summary.rejected_jury_rigs, 2);

    // Lossless save/load round-trip.
    let prov_save = prov_sim.capture_save_snapshot().encode();
    let prov_decoded = SaveGameSnapshot::decode(&prov_save).unwrap();
    let mut prov_restored = Simulation::new(SimulationConfig::default());
    prov_restored
        .mount_slice(Box::new(PawnStatsSlice::new()))
        .unwrap();
    prov_restored
        .mount_slice(Box::new(build_baseline_stats_slice()))
        .unwrap();
    prov_restored
        .mount_slice(Box::new(AnatomySlice::new()))
        .unwrap();
    prov_restored
        .mount_slice(Box::new(UiBaseSlice::new()))
        .unwrap();
    prov_restored
        .mount_slice(Box::new(ProvenanceSlice::new()))
        .unwrap();
    prov_restored.restore_save_snapshot(&prov_decoded).unwrap();
    prov_restored.sim_tick();
    let prov_restored_summary = prov_restored
        .store()
        .get(PROVENANCE_SUMMARY_KEY)
        .unwrap()
        .unwrap();
    assert_eq!(prov_restored_summary.active_jury_rigs, 1);
    assert_eq!(prov_restored_summary.rejected_jury_rigs, 2);
    assert!(
        prov_restored_summary
            .focused_recent_lines
            .iter()
            .any(|l| l.contains("Fibblecorp Security Drone Herbert shot this arm on day 3z5")),
        "despawned actor provenance must survive save/load round-trip"
    );

    // Verify destroying a jury-rigged limb back to 0 HP reconciles active rig, prosthetic, & -Stability.
    prov_restored.dispatch_contract_command(&SetStatCmd::new(
        prov_pawn,
        anatomy_tags::LEFT_ARM,
        0.0,
    ));
    prov_restored.sim_tick();
    prov_restored.sim_tick();
    let reconciled_summary = prov_restored
        .store()
        .get(PROVENANCE_SUMMARY_KEY)
        .unwrap()
        .unwrap();
    assert_eq!(
        reconciled_summary.active_jury_rigs, 0,
        "destroying a jury-rigged limb to 0 HP must release the active jury-rig"
    );
    let reconciled_rig = prov_restored
        .store()
        .get(chromaturm_core::entity_pawn_rig_key(prov_pawn))
        .unwrap()
        .unwrap();
    assert!(
        !reconciled_rig
            .attachments
            .iter()
            .any(|a| a.attachment_id.starts_with("slice_provenance:jury_rig:")),
        "destroying a jury-rigged limb must detach its procedural prosthetic"
    );

    // -------------------------------------------------------------------------
    // 14. Ancient & Living Megacorp Vending Machines (Issue #35):
    //     - Ancient machine haul preserving EntityId & stock, manual buy toggle
    //       blocking auto-buy until enabled, and dead-corp credit sink
    //     - Hack outcomes (CriticalFail, TimedLockout, PartialSuccess, FullSuccess)
    //       + Living Megacorp permanent restock disable & retaliation
    //     - Stat-gated field disassembly invariants (blow_up == 0% & free_items == 0%
    //       for healthy vanilla pawn; blow_up > 0% for severely under-statted pawn;
    //       free_items > 0% for skilled/chromed pawn; co-occurring outcomes)
    //     - Lossless binary save/load roundtrip
    // -------------------------------------------------------------------------
    let mut vend_sim = Simulation::new(SimulationConfig::default());
    vend_sim
        .mount_slice(Box::new(PawnStatsSlice::new()))
        .unwrap();
    vend_sim
        .mount_slice(Box::new(build_baseline_stats_slice()))
        .unwrap();
    vend_sim.mount_slice(Box::new(AnatomySlice::new())).unwrap();
    vend_sim
        .mount_slice(Box::new(InventorySlice::new()))
        .unwrap();
    vend_sim.mount_slice(Box::new(UiBaseSlice::new())).unwrap();
    vend_sim
        .mount_slice(Box::new(ProvenanceSlice::new()))
        .unwrap();
    vend_sim
        .mount_slice(Box::new(DisassemblySlice::new()))
        .unwrap();
    vend_sim.mount_slice(Box::new(VendingSlice::new())).unwrap();

    vend_sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "core:actor_pawn".into(),
        transform: Transform::from_xyz(2.0, 1.0, 2.0),
        mesh: None,
    }));
    vend_sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: ELEMENT_ANCIENT_VENDING_MACHINE.into(),
        transform: Transform::from_xyz(4.0, 1.0, 2.0),
        mesh: None,
    }));
    vend_sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: ELEMENT_LIVING_MEGACORP_VENDING_MACHINE.into(),
        transform: Transform::from_xyz(6.0, 1.0, 2.0),
        mesh: None,
    }));
    vend_sim.sim_tick();

    let v_ids = vend_sim.entity_ids();
    let v_pawn = v_ids[0];
    let v_ancient = v_ids[1];
    let v_living = v_ids[2];
    let v_item_a1 = EntityId::from_u64(0x35_0001);
    let v_item_a2 = EntityId::from_u64(0x35_0002);
    let v_item_l1 = EntityId::from_u64(0x35_0003);
    let v_item_l2 = EntityId::from_u64(0x35_0004);

    vend_sim.dispatch_contract_command(&SetPawnCreditsCmd {
        pawn: v_pawn,
        credits: 500,
    });
    vend_sim.dispatch_contract_command(&RegisterVendingMachineCmd {
        machine_id: v_ancient,
        kind: VendingMachineKind::Ancient,
        corp_name: "Pre-Megablock OmniVend".into(),
        allow_buying: None,
        location: EntityLocation::Placed(VoxelPos::new(4, 1, 2)),
        stock: vec![
            VendingStockItem::new(v_item_a1, "Ancient Synth-Ramen", 50),
            VendingStockItem::new(v_item_a2, "Ancient Fizz-Can", 35),
        ],
    });
    vend_sim.dispatch_contract_command(&RegisterVendingMachineCmd {
        machine_id: v_living,
        kind: VendingMachineKind::LivingMegacorp,
        corp_name: "Kuroda-Sato Corp".into(),
        allow_buying: None,
        location: EntityLocation::Placed(VoxelPos::new(6, 1, 2)),
        stock: vec![
            VendingStockItem::new(v_item_l1, "Kuroda Stim-Bar", 40),
            VendingStockItem::new(v_item_l2, "Kuroda Cold Brew", 30),
        ],
    });
    vend_sim.sim_tick();
    vend_sim.sim_tick();

    // Haul ancient machine via universal carry (#29): EntityId, stock, and provenance stay intact!
    vend_sim.dispatch_contract_command(&PickUpEntityCmd {
        carrier: v_pawn,
        item: v_ancient,
    });
    vend_sim.sim_tick();
    vend_sim.dispatch_contract_command(&DropEntityCmd {
        actor: v_pawn,
        item: v_ancient,
        pos: VoxelPos::new(1, 1, 1),
    });
    vend_sim.sim_tick();
    let hauled_ancient = vend_sim
        .store()
        .get(entity_vending_machine_key(v_ancient))
        .unwrap()
        .expect("ancient machine snapshot after haul");
    assert_eq!(hauled_ancient.machine_id, v_ancient);
    assert_eq!(
        hauled_ancient.location,
        EntityLocation::Placed(VoxelPos::new(1, 1, 1))
    );
    assert_eq!(hauled_ancient.stock.len(), 2);
    assert!(!hauled_ancient.allow_buying);

    // Buying blocked while allow_buying == false, then succeeds after explicit toggle & sinks dead credits.
    vend_sim.dispatch_contract_command(&BuyVendingItemCmd {
        buyer: v_pawn,
        machine_id: v_ancient,
        item_entity: v_item_a1,
    });
    vend_sim.sim_tick();
    assert_eq!(
        vend_sim
            .store()
            .get(entity_vending_machine_key(v_ancient))
            .unwrap()
            .unwrap()
            .stock
            .len(),
        2
    );
    vend_sim.dispatch_contract_command(&SetVendingBuyAllowedCmd {
        machine_id: v_ancient,
        allowed: true,
    });
    vend_sim.dispatch_contract_command(&BuyVendingItemCmd {
        buyer: v_pawn,
        machine_id: v_ancient,
        item_entity: v_item_a1,
    });
    vend_sim.sim_tick();
    assert_eq!(
        vend_sim
            .store()
            .get(VENDING_SUMMARY_KEY)
            .unwrap()
            .unwrap()
            .dead_ledger_credits_lost,
        50
    );

    // Verify all 4 hack outcomes + Living Megacorp restocking disable & retaliation across deterministic seeds.
    let (mut saw_crit, mut saw_timed, mut saw_partial, mut saw_full, mut saw_retal) =
        (false, false, false, false, false);
    for seed in 1u64..=64 {
        let mut hsim = Simulation::new(SimulationConfig::default());
        hsim.mount_slice(Box::new(VendingSlice::with_seed(seed * 7919)))
            .unwrap();
        hsim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
            element_id: "core:actor_pawn".into(),
            transform: Transform::from_xyz(1.0, 1.0, 1.0),
            mesh: None,
        }));
        hsim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
            element_id: ELEMENT_LIVING_MEGACORP_VENDING_MACHINE.into(),
            transform: Transform::from_xyz(2.0, 1.0, 1.0),
            mesh: None,
        }));
        hsim.sim_tick();
        let h_ids = hsim.entity_ids();
        hsim.dispatch_contract_command(&RegisterVendingMachineCmd {
            machine_id: h_ids[1],
            kind: VendingMachineKind::LivingMegacorp,
            corp_name: "Kuroda-Sato Corp".into(),
            allow_buying: None,
            location: EntityLocation::Placed(VoxelPos::new(2, 1, 1)),
            stock: vec![
                VendingStockItem::new(EntityId::from_u64(0x35_1001), "A", 10),
                VendingStockItem::new(EntityId::from_u64(0x35_1002), "B", 20),
                VendingStockItem::new(EntityId::from_u64(0x35_1003), "C", 30),
                VendingStockItem::new(EntityId::from_u64(0x35_1004), "D", 40),
            ],
        });
        hsim.sim_tick();
        hsim.dispatch_contract_command(&DesignateVendingHackCmd {
            hacker: h_ids[0],
            machine_id: h_ids[1],
        });
        hsim.sim_tick();
        let snap = hsim
            .store()
            .get(entity_vending_machine_key(h_ids[1]))
            .unwrap()
            .unwrap();
        assert!(snap.restocking_disabled);
        saw_retal |= snap.retaliation_triggered;
        let free_n = snap.stock.iter().filter(|i| i.price_credits == 0).count();
        match (snap.lock_state, free_n) {
            (LockState::Permanent, 0) => saw_crit = true,
            (LockState::Timed { unlock_tick }, 0) if unlock_tick >= TICKS_PER_LOCKOUT_DAY => {
                saw_timed = true;
            }
            (LockState::Unlocked, n) if n > 0 && n < 4 => saw_partial = true,
            (LockState::Unlocked, 4) => saw_full = true,
            _ => {}
        }
        if saw_crit && saw_timed && saw_partial && saw_full && saw_retal {
            break;
        }
    }
    assert!(saw_crit && saw_timed && saw_partial && saw_full && saw_retal);

    // Verify disassembly probability invariants (vanilla vs impaired vs chromed).
    let vanilla_prev = compute_vending_disassembly_chances(VendingDisassemblyInput::default());
    assert_eq!(vanilla_prev.blow_up_pct, 0);
    assert_eq!(vanilla_prev.free_items_pct, 0);
    assert_eq!(vanilla_prev.burn_items_pct, 100);
    let impaired_prev = compute_vending_disassembly_chances(VendingDisassemblyInput {
        skill_input: lib_disassembly_contract::AssemblySkillInput {
            tempo: 3.0,
            assembly_xp: 0.0,
            tool_implant_bonus: 0.0,
            dexterity: lib_disassembly_contract::HandDexterityReport {
                intact_hands: 1,
                intact_fingers: 4,
                dexterity_factor: 0.45,
            },
        },
        kind: VendingMachineKind::Ancient,
        chassis_weight_kg: DEFAULT_VENDING_CHASSIS_KG,
    });
    assert!(impaired_prev.blow_up_pct > 0);
    let chromed_prev = compute_vending_disassembly_chances(VendingDisassemblyInput {
        skill_input: lib_disassembly_contract::AssemblySkillInput {
            tempo: 18.0,
            assembly_xp: 45.0,
            tool_implant_bonus: 11.0,
            dexterity: lib_disassembly_contract::HandDexterityReport::default(),
        },
        kind: VendingMachineKind::LivingMegacorp,
        chassis_weight_kg: DEFAULT_VENDING_CHASSIS_KG,
    });
    assert_eq!(chromed_prev.blow_up_pct, 0);
    assert!(chromed_prev.free_items_pct > 0);
    assert!(chromed_prev.retaliation_pct > 0);

    // Disassemble the living machine in vend_sim and verify lossless binary save/load roundtrip.
    vend_sim.dispatch_contract_command(&DesignateVendingDisassembleCmd {
        worker: v_pawn,
        machine_id: v_living,
    });
    vend_sim.sim_tick();
    let v_save = vend_sim.capture_save_snapshot().encode();
    let v_decoded = SaveGameSnapshot::decode(&v_save).unwrap();
    let mut vend_restored = Simulation::new(SimulationConfig::default());
    vend_restored
        .mount_slice(Box::new(PawnStatsSlice::new()))
        .unwrap();
    vend_restored
        .mount_slice(Box::new(build_baseline_stats_slice()))
        .unwrap();
    vend_restored
        .mount_slice(Box::new(AnatomySlice::new()))
        .unwrap();
    vend_restored
        .mount_slice(Box::new(InventorySlice::new()))
        .unwrap();
    vend_restored
        .mount_slice(Box::new(UiBaseSlice::new()))
        .unwrap();
    vend_restored
        .mount_slice(Box::new(ProvenanceSlice::new()))
        .unwrap();
    vend_restored
        .mount_slice(Box::new(DisassemblySlice::new()))
        .unwrap();
    vend_restored
        .mount_slice(Box::new(VendingSlice::new()))
        .unwrap();
    vend_restored.restore_save_snapshot(&v_decoded).unwrap();
    vend_restored.sim_tick();
    let v_restored_sum = vend_restored
        .store()
        .get(VENDING_SUMMARY_KEY)
        .unwrap()
        .unwrap();
    assert_eq!(v_restored_sum.dead_ledger_credits_lost, 50);
    assert_eq!(v_restored_sum.total_disassembled, 1);
    assert_eq!(v_restored_sum.ancient_count, 1);
    assert_eq!(v_restored_sum.living_count, 0);

    // -------------------------------------------------------------------------
    // 15. Firmware & Signal Ecology (GitHub Issue #32):
    //     - Wireless emitter contagion propagation & Bandwidth resistance
    //     - Visible Holo-Faceplate corruption + Stability drain + ChromeGlitchEvent
    //     - MegacorpRetaliationEvent::SignalInterference emitter hookup
    //     - Live Netrunner patching (clears infection, restores faceplate, grants
    //       strain immunity, records provenance)
    //     - Friendly chrome overclock (+Tempo / -Stability timed buff + expiry)
    //     - Lossless binary save/load roundtrip
    // -------------------------------------------------------------------------
    assert!(
        compute_infection_chance_pct(90, 1.0, 5.0, 6.0)
            > compute_infection_chance_pct(90, 1.0, 5.0, 26.0),
        "higher Bandwidth firewall must reduce wireless contagion risk"
    );

    let mut fw_sim = Simulation::new(SimulationConfig::default());
    fw_sim.mount_slice(Box::new(PawnStatsSlice::new())).unwrap();
    fw_sim
        .mount_slice(Box::new(build_baseline_stats_slice()))
        .unwrap();
    fw_sim.mount_slice(Box::new(AnatomySlice::new())).unwrap();
    fw_sim.mount_slice(Box::new(UiBaseSlice::new())).unwrap();
    fw_sim
        .mount_slice(Box::new(ProvenanceSlice::new()))
        .unwrap();
    fw_sim.mount_slice(Box::new(VendingSlice::new())).unwrap();
    fw_sim.mount_slice(Box::new(FirmwareSlice::new())).unwrap();

    #[derive(Debug, Clone, Default)]
    struct GlitchProbe {
        glitches: Arc<std::sync::Mutex<Vec<ChromeGlitchEvent>>>,
    }
    impl chromaturm_core::Slice for GlitchProbe {
        fn id(&self) -> &'static str {
            "e2e-firmware-glitch-probe"
        }
        fn subscriptions(&self) -> &[chromaturm_core::EventTopic] {
            &[]
        }
        fn contract_subscriptions(&self) -> &[chromaturm_core::ContractTopic] {
            const SUBS: &[chromaturm_core::ContractTopic] =
                &[chromaturm_core::ContractTopic::of::<ChromeGlitchEvent>()];
            SUBS
        }
        fn on_tick(
            &mut self,
            _tick: u64,
            events: &[chromaturm_core::CoreEvent],
            _query: &dyn chromaturm_core::WorldQuery,
            _store: &mut dyn chromaturm_core::RawTypedStore,
        ) -> chromaturm_core::TickOutput {
            for ev in chromaturm_core::decode_contract_events::<ChromeGlitchEvent>(events)
                .into_iter()
                .flatten()
            {
                self.glitches.lock().unwrap().push(ev);
            }
            chromaturm_core::TickOutput::new()
        }
    }
    let glitch_probe = GlitchProbe::default();
    let recorded_glitches = glitch_probe.glitches.clone();
    fw_sim.mount_slice(Box::new(glitch_probe)).unwrap();

    fw_sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: ELEMENT_ROGUE_SIGNAL_BEACON.into(),
        transform: Transform::from_xyz(2.0, 1.0, 2.0),
        mesh: None,
    }));
    fw_sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "core:actor_pawn".into(),
        transform: Transform::from_xyz(3.0, 1.0, 2.0),
        mesh: None,
    }));
    fw_sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "core:actor_pawn".into(),
        transform: Transform::from_xyz(5.0, 1.0, 2.0),
        mesh: None,
    }));
    fw_sim.sim_tick();

    let fw_ids = fw_sim.entity_ids();
    let fw_beacon = fw_ids[0];
    let fw_victim = fw_ids[1];
    let fw_netrunner = fw_ids[2];

    fw_sim.dispatch_contract_command(&SetStatCmd::new(fw_victim, BANDWIDTH, 6.0));
    fw_sim.dispatch_contract_command(&SetStatCmd::new(fw_netrunner, BANDWIDTH, 24.0));
    fw_sim.sim_tick();

    let pre_stability = fw_sim
        .store()
        .get(entity_stat_snapshot_key(fw_victim))
        .unwrap()
        .unwrap()
        .effective(STABILITY)
        .unwrap();

    // Activate wireless emitter -> victim catches ViralAdware, suffers faceplate corruption,
    // Stability drain, and periodic ChromeGlitchEvent.
    fw_sim.dispatch_contract_command(&RegisterFirmwareEmitterCmd {
        emitter_id: fw_beacon,
        source_kind: EmitterSourceKind::DarknetVault,
        label: "Darknet Relay #32".into(),
        strain: FirmwareStrain::ViralAdware,
        radius_tiles: 2.0,
        signal_strength: 100,
        ttl_ticks: Some(100),
    });
    for _ in 0..12 {
        fw_sim.sim_tick();
    }

    let victim_fw = fw_sim
        .store()
        .get(entity_firmware_state_key(fw_victim))
        .unwrap()
        .expect("victim firmware snapshot published");
    assert_eq!(
        victim_fw.infection.map(|i| i.strain),
        Some(FirmwareStrain::ViralAdware)
    );
    assert!(victim_fw.faceplate_corrupted);
    assert!(victim_fw.total_glitches >= 1);
    assert!(
        recorded_glitches
            .lock()
            .unwrap()
            .iter()
            .any(|g| g.entity == fw_victim && g.strain == FirmwareStrain::ViralAdware),
        "ChromeGlitchEvent must be emitted on the Central Event Bus for infected pawns"
    );
    assert_eq!(
        fw_sim.entities().get(fw_victim).unwrap().expression,
        ExpressionId::CyberpsychosisTwitch
    );
    let victim_rig = fw_sim
        .store()
        .get(chromaturm_core::entity_pawn_rig_key(fw_victim))
        .unwrap()
        .expect("victim rig snapshot");
    assert!(
        victim_rig
            .attachments
            .iter()
            .any(|a| a.attachment_id == ATTACHMENT_FACEPLATE_POPUP_AD),
        "infected pawn rig must display OLED Holo-Faceplate pop-up ad corruption overlay"
    );
    let infected_stability = fw_sim
        .store()
        .get(entity_stat_snapshot_key(fw_victim))
        .unwrap()
        .unwrap()
        .effective(STABILITY)
        .unwrap();
    assert!(
        infected_stability < pre_stability,
        "infection must drain Stability ({infected_stability} < {pre_stability})"
    );

    // Live Netrunner patching: clears infection, restores faceplate, grants immunity, records provenance.
    fw_sim.dispatch_contract_command(&PatchFirmwareCmd {
        netrunner: fw_netrunner,
        target: fw_victim,
    });
    fw_sim.sim_tick();
    fw_sim.sim_tick();

    let patched_fw = fw_sim
        .store()
        .get(entity_firmware_state_key(fw_victim))
        .unwrap()
        .unwrap();
    assert!(patched_fw.infection.is_none());
    assert!(!patched_fw.faceplate_corrupted);
    assert_eq!(patched_fw.total_patches_received, 1);
    assert_eq!(patched_fw.immunities.len(), 1);
    let restored_rig = fw_sim
        .store()
        .get(chromaturm_core::entity_pawn_rig_key(fw_victim))
        .unwrap()
        .unwrap();
    assert!(
        !restored_rig
            .attachments
            .iter()
            .any(|a| a.attachment_id == ATTACHMENT_FACEPLATE_POPUP_AD),
        "patching must remove Holo-Faceplate corruption overlay"
    );
    let victim_prov = fw_sim
        .store()
        .get(entity_provenance_key(fw_victim))
        .unwrap()
        .expect("victim provenance recorded");
    assert!(
        victim_prov
            .entries
            .iter()
            .any(|e| e.detail.contains("patched Viral Adware rogue firmware")),
        "patching must record provenance entry"
    );

    // Friendly chrome overclock (+Tempo / -Stability timed buff + automatic expiry cleanup).
    let pre_oc_tempo = fw_sim
        .store()
        .get(entity_stat_snapshot_key(fw_victim))
        .unwrap()
        .unwrap()
        .effective(TEMPO)
        .unwrap();
    let pre_oc_stab = fw_sim
        .store()
        .get(entity_stat_snapshot_key(fw_victim))
        .unwrap()
        .unwrap()
        .effective(STABILITY)
        .unwrap();
    fw_sim.dispatch_contract_command(&OverclockChromeCmd {
        netrunner: fw_netrunner,
        target: fw_victim,
        duration_ticks: Some(6),
    });
    fw_sim.sim_tick();
    fw_sim.sim_tick();

    let oc_stats = fw_sim
        .store()
        .get(entity_stat_snapshot_key(fw_victim))
        .unwrap()
        .unwrap();
    assert!(oc_stats.effective(TEMPO).unwrap() > pre_oc_tempo);
    assert!(oc_stats.effective(STABILITY).unwrap() < pre_oc_stab);

    // MegacorpRetaliationEvent::SignalInterference hookup seeds a rogue firmware emitter.
    #[derive(Debug)]
    struct CorpSignalInjector(Option<lib_vending_contract::MegacorpRetaliationEvent>);
    impl chromaturm_core::Slice for CorpSignalInjector {
        fn id(&self) -> &'static str {
            "e2e-corp-signal-injector"
        }
        fn subscriptions(&self) -> &[chromaturm_core::EventTopic] {
            &[chromaturm_core::EventTopic::TickStarted]
        }
        fn published_contracts(&self) -> &[chromaturm_core::ContractTopic] {
            const PUB: &[chromaturm_core::ContractTopic] = &[chromaturm_core::ContractTopic::of::<
                lib_vending_contract::MegacorpRetaliationEvent,
            >()];
            PUB
        }
        fn on_tick(
            &mut self,
            _tick: u64,
            _events: &[chromaturm_core::CoreEvent],
            _query: &dyn chromaturm_core::WorldQuery,
            _store: &mut dyn chromaturm_core::RawTypedStore,
        ) -> chromaturm_core::TickOutput {
            let mut out = chromaturm_core::TickOutput::new();
            if let Some(ev) = self.0.take() {
                out.push_contract_event(&ev);
            }
            out
        }
    }
    fw_sim
        .mount_slice(Box::new(CorpSignalInjector(Some(
            lib_vending_contract::MegacorpRetaliationEvent {
                machine_id: fw_beacon,
                corp_name: "Kuroda-Sato Corp".into(),
                kind: lib_vending_contract::RetaliationKind::SignalInterference,
                severity: 3,
                offender: fw_netrunner,
            },
        ))))
        .unwrap();
    fw_sim.sim_tick();
    assert_eq!(
        fw_sim
            .store()
            .get(FIRMWARE_SUMMARY_KEY)
            .unwrap()
            .unwrap()
            .megacorp_emitters_seeded,
        1
    );

    // Lossless binary save/load roundtrip while overclock & immunity are active.
    let fw_save = fw_sim.capture_save_snapshot();
    let fw_blob = fw_save
        .slice_snapshots
        .get("slice-firmware")
        .expect("slice-firmware snapshot present")
        .clone();
    let mut fw_restored = FirmwareSlice::new();
    chromaturm_core::Slice::load(&mut fw_restored, fw_blob.clone()).unwrap();
    assert_eq!(chromaturm_core::Slice::save(&fw_restored).unwrap(), fw_blob);

    // Step past overclock expiry and verify Tempo modifier cleanup.
    for _ in 0..8 {
        fw_sim.sim_tick();
    }
    let post_oc_fw = fw_sim
        .store()
        .get(entity_firmware_state_key(fw_victim))
        .unwrap()
        .unwrap();
    assert!(post_oc_fw.overclock.is_none());
    let post_oc_tempo = fw_sim
        .store()
        .get(entity_stat_snapshot_key(fw_victim))
        .unwrap()
        .unwrap()
        .effective(TEMPO)
        .unwrap();
    assert!((post_oc_tempo - pre_oc_tempo).abs() < 1e-3);

    // -------------------------------------------------------------------------
    // 16. Interactive Doors, Click-to-Select Pawn Ordering & Fog-of-War Reveal
    //     onto Starter Cyberpunk Street (GitHub Issue #56)
    // -------------------------------------------------------------------------
    {
        use app_chromaturm::scene::{
            STREET_REVEAL_MAX, STREET_REVEAL_MIN, TOWER_EXIT_DOOR_POS,
            build_tower_25d_scene_with_catalog,
        };
        use chromaturm_shell::renderer::CameraPreset;
        use chromaturm_shell::renderer::picking::{
            PickTargetKind, ViewportMouseButton, ViewportPick, translate_viewport_click,
        };
        use lib_door_contract::{DOORS_SUMMARY_KEY, DoorState, OrderDoorToggleCmd};
        use lib_worldgen_contract::WORLDGEN_FOG_VISIBILITY_KEY;
        use slice_doors::{DoorsSlice, MAT_DOOR_BULKHEAD};

        let mut door_scene = build_tower_25d_scene_with_catalog(
            24,
            CameraPreset::SideMacro,
            true,
            benchmark_catalog("tower", true),
        )
        .unwrap();
        let exit_door = door_scene
            .exit_door
            .expect("starter tower must spawn exterior exit door");
        let pawn = door_scene.runner_vending;
        {
            use lib_combat_contract::{CombatCmd, Stance};
            use lib_ui_contract::{UI_TREE_KEY, UiNode, viewport::ViewportCmd};
            let ids = vec![pawn, door_scene.runner_rooftop];
            door_scene
                .sim
                .dispatch_contract_command(&ViewportCmd::Select {
                    ids: ids.clone(),
                    toggle: false,
                });
            door_scene
                .sim
                .dispatch_contract_command(&CombatCmd::Stance {
                    pawns: ids,
                    stance: Stance::Hold,
                });
            for _ in 0..4 {
                door_scene.sim.sim_tick();
                assert_guests_active(&door_scene.sim);
            }
            let tree = door_scene.sim.store().get(UI_TREE_KEY).unwrap().unwrap();
            assert!(tree.panels.iter().flat_map(|p|&p.nodes).any(|n|matches!(n,UiNode::Viewport(v) if v.points.iter().filter(|p|p.selected).count()==2)));
        }

        // Contact on the apartment floor. Check the live WASI projection and
        // drive the same typed actions used by the contextual buttons.
        {
            use chromaturm_core::WorldQuery;
            use lib_intel_contract::IntelCmd;
            use lib_render_desc::Accent;
            use lib_ui_contract::{UI_TREE_KEY, UiNode};
            let sim = &mut door_scene.sim;
            let view = |sim: &Simulation| {
                sim.store()
                    .get(UI_TREE_KEY)
                    .unwrap()
                    .unwrap()
                    .panels
                    .into_iter()
                    .find(|p| p.owner_slice == "slice-intel")
                    .unwrap()
                    .nodes
                    .into_iter()
                    .find_map(|n| match n {
                        UiNode::Viewport(v) => Some(v),
                        _ => None,
                    })
                    .unwrap()
            };
            let v = view(sim);
            assert!(
                v.accents
                    .iter()
                    .any(|a| matches!(a.shape, Accent::TwoFingersToEar { .. })),
                "{v:?}"
            );
            assert!(v.signals.iter().any(|a| a.rgb == [40, 235, 255]), "{v:?}");
            let camera = sim.entities_with_tag("security_camera")[0];
            let lead = sim.entities_with_tag("team_lead")[0];
            let deck = sim.entities_with_tag("cyberdeck")[0];
            sim.dispatch_contract_command(
                &lib_stat_contract::ApplyStatModifierCmd::new(
                    deck,
                    BANDWIDTH,
                    "deck_overclock",
                    50.,
                    None,
                    "slice-stat-baseline",
                )
                .with_max_delta(50.),
            );
            for cmd in [
                IntelCmd::Blind(camera),
                IntelCmd::Spoof(camera),
                IntelCmd::Extract(lead),
            ] {
                sim.dispatch_contract_command(&cmd);
                for _ in 0..4 {
                    door_scene.consumer.consume(sim.sim_tick());
                    assert_guests_active(sim);
                }
                let v = view(sim);
                match cmd {
                    IntelCmd::Blind(_) => assert!(
                        v.accents.iter().any(|a| a.anchor
                            == sim.entity_transform(camera).unwrap().position
                            && matches!(a.shape, Accent::Burst)),
                        "{v:?}"
                    ),
                    IntelCmd::Spoof(_) => assert!(
                        v.accents
                            .iter()
                            .any(|a| matches!(a.shape, Accent::Cone { .. })
                                && a.rgb == [0, 255, 255]),
                        "{v:?}"
                    ),
                    _ => assert!(
                        sim.store()
                            .get(WORLDGEN_FOG_VISIBILITY_KEY)
                            .unwrap()
                            .unwrap()
                            .is_voxel_revealed(VoxelPos::new(60, 14, 2)),
                        "missing base intel {v:?}"
                    ),
                }
            }
        }
        // 16a. Starter scene starts with exit door Closed, solid blocking voxels, and street fogged.
        let init_doors = door_scene
            .sim
            .store()
            .get(DOORS_SUMMARY_KEY)
            .unwrap()
            .expect("DoorsSummarySnapshot published");
        assert!(init_doors.is_door_closed(exit_door));
        for dy in 0..3 {
            assert_eq!(
                door_scene.sim.voxels().get(VoxelPos::new(
                    TOWER_EXIT_DOOR_POS.x,
                    TOWER_EXIT_DOOR_POS.y + dy,
                    TOWER_EXIT_DOOR_POS.z,
                )),
                MAT_DOOR_BULKHEAD
            );
        }
        let init_fog = door_scene
            .sim
            .store()
            .get(WORLDGEN_FOG_VISIBILITY_KEY)
            .unwrap()
            .expect("FogVisibilitySnapshot published");
        assert!(
            !init_fog.is_voxel_revealed(VoxelPos::new(26, 5, 2)),
            "street outside closed exit door must start shrouded in fog of war"
        );
        assert!(
            !init_fog.is_voxel_revealed(STREET_REVEAL_MIN),
            "street threshold must start shrouded in fog of war"
        );

        // 16b. Thin Shell click translation: left-click pawn -> SelectPawnCmd, right-click door -> OrderDoorToggleCmd.
        let select_cmd = translate_viewport_click(
            ViewportMouseButton::Left,
            Some(ViewportPick {
                entity_id: pawn,
                kind: PickTargetKind::Pawn,
                distance: 15.0,
            }),
            None,
        )
        .expect("left-click on pawn must yield SelectPawnCmd");
        door_scene.sim.enqueue_command(select_cmd);

        let open_order_cmd = translate_viewport_click(
            ViewportMouseButton::Right,
            Some(ViewportPick {
                entity_id: exit_door,
                kind: PickTargetKind::Door,
                distance: 18.0,
            }),
            Some(pawn),
        )
        .expect("right-click on door with selected pawn must yield OrderDoorToggleCmd");
        door_scene.sim.enqueue_command(open_order_cmd);

        // Step simulation until pawn walks to exit door and opens it.
        for _ in 0..45 {
            let delta = door_scene.sim.sim_tick();
            assert_guests_active(&door_scene.sim);
            door_scene.consumer.consume(delta);
            if door_scene
                .sim
                .store()
                .get(DOORS_SUMMARY_KEY)
                .unwrap()
                .is_some_and(|s| s.is_door_open(exit_door))
            {
                break;
            }
        }

        let open_doors = door_scene
            .sim
            .store()
            .get(DOORS_SUMMARY_KEY)
            .unwrap()
            .unwrap();
        assert!(
            open_doors.is_door_open(exit_door),
            "pawn must walk to exit door and open it via slice-jobs"
        );
        for dy in 0..3 {
            assert_eq!(
                door_scene.sim.voxels().get(VoxelPos::new(
                    TOWER_EXIT_DOOR_POS.x,
                    TOWER_EXIT_DOOR_POS.y + dy,
                    TOWER_EXIT_DOOR_POS.z,
                )),
                0,
                "opened door must clear blocking voxels"
            );
        }
        let revealed_fog = door_scene
            .sim
            .store()
            .get(WORLDGEN_FOG_VISIBILITY_KEY)
            .unwrap()
            .unwrap();
        assert!(
            revealed_fog.is_voxel_revealed(STREET_REVEAL_MIN),
            "opening exit door must immediately reveal street threshold"
        );
        assert!(
            revealed_fog.is_voxel_revealed(VoxelPos::new(26, 5, 2)),
            "opening exit door must immediately reveal cluttered cyberpunk street"
        );
        assert!(
            revealed_fog.is_voxel_revealed(STREET_REVEAL_MAX),
            "opening exit door must reveal full linked street zone"
        );

        // 16c. Order the pawn to close the exit door again -> transitions cleanly back to Closed.
        door_scene
            .sim
            .dispatch_contract_command(&OrderDoorToggleCmd::close(pawn, exit_door));
        for _ in 0..12 {
            let delta = door_scene.sim.sim_tick();
            assert_guests_active(&door_scene.sim);
            door_scene.consumer.consume(delta);
            if door_scene
                .sim
                .store()
                .get(DOORS_SUMMARY_KEY)
                .unwrap()
                .is_some_and(|s| s.is_door_closed(exit_door))
            {
                break;
            }
        }
        let closed_again = door_scene
            .sim
            .store()
            .get(DOORS_SUMMARY_KEY)
            .unwrap()
            .unwrap();
        assert!(closed_again.is_door_closed(exit_door));
        assert_eq!(
            closed_again.get(exit_door).unwrap().state,
            DoorState::Closed
        );
        assert_eq!(
            door_scene.sim.voxels().get(TOWER_EXIT_DOOR_POS),
            MAT_DOOR_BULKHEAD
        );

        // 16d. Despawned pawn / invalid door guards and lossless binary save/load roundtrip.
        let bogus = chromaturm_core::EntityId::from_u64(0xBAD_D002);
        door_scene
            .sim
            .dispatch_contract_command(&OrderDoorToggleCmd::open(bogus, exit_door));
        door_scene
            .sim
            .dispatch_contract_command(&OrderDoorToggleCmd::open(pawn, bogus));
        door_scene.sim.sim_tick();
        assert_guests_active(&door_scene.sim);
        let guarded = door_scene
            .sim
            .store()
            .get(DOORS_SUMMARY_KEY)
            .unwrap()
            .unwrap();
        assert_eq!(guarded.pending_orders, 0);

        let door_save = door_scene.sim.capture_save_snapshot();
        let door_blob = door_save
            .slice_snapshots
            .get("slice-doors")
            .expect("SaveGameSnapshot must include slice-doors binary state")
            .clone();
        let mut restored_doors = DoorsSlice::new();
        chromaturm_core::Slice::load(&mut restored_doors, door_blob.clone())
            .expect("slice-doors snapshot must reload cleanly");
        assert_eq!(
            chromaturm_core::Slice::save(&restored_doors).expect("re-save"),
            door_blob
        );

        // 16e. In this same tower, stage the blade holder and marksman, then
        // choose the projected less-lethal action and verify the sentry survives.
        {
            use chromaturm_core::WorldQuery;
            use lib_combat_contract::{CombatCmd, Order};
            use lib_ui_contract::{UI_TREE_KEY, UiAction, UiNode, viewport::ViewportCmd};
            let sim = &mut door_scene.sim;
            let front = sim
                .store()
                .get(lib_factions_contract::FACTIONS_SUMMARY_KEY)
                .unwrap()
                .unwrap()
                .elbow_blade_holder
                .unwrap();
            let pawn = sim.entities_with_tag("ranged")[0];
            assert_ne!(front, pawn);
            let sentry = sim.entities_with_tag("sleeping")[0];
            let garrison = sim
                .store()
                .get(lib_factions_contract::FACTIONS_SUMMARY_KEY)
                .unwrap()
                .unwrap()
                .bases
                .into_iter()
                .find(|b| b.faction_id.0 == 1)
                .unwrap()
                .garrison_ids;
            // The first sighting at the open door can already dispatch the
            // garrison. The captive call must not duplicate those passengers.
            let mut saw_callout = false;
            let mut saw_passengers = false;
            let mut observe_response = |sim: &Simulation| {
                let mut anchor = sim.entity_transform(sentry).unwrap().position;
                anchor.y += 1.4;
                let tree = sim.store().get(UI_TREE_KEY).unwrap().unwrap();
                saw_callout |= tree.panels.iter().flat_map(|p| &p.nodes).any(|n| {
                    matches!(n, UiNode::Viewport(v) if v.accents.iter().any(|a|
                        a.anchor == anchor && a.label == lib_i18n_contract::LocalizedText::key("intel.incoming").wire()))
                });
                let transit = sim
                    .store()
                    .get(lib_transit_contract::TRANSIT_SUMMARY_KEY)
                    .unwrap()
                    .unwrap();
                saw_passengers |= transit.vehicles.iter().any(|v| {
                    v.passenger_ids
                        .iter()
                        .any(|id| *id != sentry && garrison.contains(id))
                });
            };
            let evidence = lib_provenance_contract::entity_provenance_key(sentry);
            let stunned = |sim: &Simulation| {
                sim.store().get(evidence).unwrap().is_some_and(|s| {
                    s.entries.iter().any(|e| {
                        e.actor_id == Some(pawn)
                            && e.target_part == Some(lib_stat_contract::BodyPartId::Head)
                    })
                })
            };
            sim.dispatch_contract_command(&ViewportCmd::Select {
                ids: vec![front, pawn],
                toggle: false,
            });
            for order in [Order::TakePosition, Order::Subdue] {
                sim.dispatch_contract_command(&ViewportCmd::Context {
                    entity: Some(exit_door),
                    position: sim.entity_transform(exit_door).unwrap().position,
                });
                for _ in 0..3 {
                    door_scene.consumer.consume(sim.sim_tick());
                    assert_guests_active(sim);
                    observe_response(sim);
                }
                let tree = sim.store().get(UI_TREE_KEY).unwrap().unwrap();
                let action = tree
                    .panels
                    .iter()
                    .flat_map(|p| &p.nodes)
                    .find_map(|node| {
                        let UiNode::Button {
                            action: UiAction::Dispatch(cmd),
                            ..
                        } = node
                        else {
                            return None;
                        };
                        match cmd.decode::<CombatCmd>().ok()? {
                            CombatCmd::Order {
                                order: o, pawns, ..
                            } if o == order && pawns.len() == 2 => Some(cmd.clone()),
                            _ => None,
                        }
                    })
                    .expect("door context action for squad");
                sim.enqueue_command(CoreCommand::DispatchContract(action));
                for _ in 0..80 {
                    door_scene.consumer.consume(sim.sim_tick());
                    assert_guests_active(sim);
                    observe_response(sim);
                    if order == Order::TakePosition
                        && sim
                            .entity_transform(front)
                            .unwrap()
                            .position
                            .distance(Vec3::new(20.5, 5., 2.5))
                            < 1.1
                        || stunned(sim)
                    {
                        break;
                    }
                }
                let doors = sim.store().get(DOORS_SUMMARY_KEY).unwrap().unwrap();
                if order == Order::TakePosition {
                    assert!(doors.is_door_closed(exit_door) && !stunned(sim));
                    assert!(
                        sim.entity_transform(front)
                            .unwrap()
                            .position
                            .distance(Vec3::new(20.5, 5., 2.5))
                            < 1.1,
                        "melee failed to stage: {:?}",
                        sim.entity_transform(front)
                    );
                } else {
                    assert!(
                        doors.is_door_open(exit_door),
                        "synchronized breach failed: {:?} {:?}",
                        sim.entity_transform(front),
                        sim.entity_transform(pawn)
                    );
                    assert!(
                        stunned(sim) && sim.entity_transform(sentry).is_some(),
                        "missing controlled strike: {:?}",
                        sim.store().get(evidence)
                    );
                }
            }
            // The subdued guard gets another chance to call. Use the actual
            // contextual controls to disable the transmitter before it completes.
            use lib_intel_contract::IntelCmd;
            sim.dispatch_contract_command(&ViewportCmd::Context {
                entity: Some(sentry),
                position: sim.entity_transform(sentry).unwrap().position,
            });
            for _ in 0..4 {
                door_scene.consumer.consume(sim.sim_tick());
                assert_guests_active(sim);
                observe_response(sim);
            }
            let tree = sim.store().get(UI_TREE_KEY).unwrap().unwrap();
            let controls: Vec<_> = tree
                .panels
                .iter()
                .flat_map(|p| &p.nodes)
                .filter_map(|n| match n {
                    UiNode::Button {
                        action: UiAction::Dispatch(c),
                        ..
                    } => c.decode::<IntelCmd>().ok(),
                    _ => None,
                })
                .collect();
            assert!(controls.contains(&IntelCmd::Tap(sentry)), "{controls:?}");
            let jammer = controls
                .iter()
                .find(|c| matches!(c, IntelCmd::InstallJammer(_)))
                .unwrap();
            let projected = app_chromaturm::scene::project_hud(sim, None)
                .unwrap()
                .unwrap();
            let label = projected
                .panels
                .iter()
                .flat_map(|p| &p.nodes)
                .find_map(|n| match n {
                    UiNode::Button {
                        label,
                        action: UiAction::Dispatch(c),
                    } if c.decode::<IntelCmd>().as_ref().ok() == Some(jammer) => Some(label),
                    _ => None,
                })
                .unwrap();
            let actions = chromaturm_shell::egui_hud::click_context_headless(
                &projected,
                &door_scene.camera,
                label,
            );
            let [UiAction::Dispatch(clicked)] = actions.as_slice() else {
                panic!("context click missed {label} {actions:?}")
            };
            let clicked = clicked.decode::<IntelCmd>().unwrap();
            assert_eq!(&clicked, jammer);
            sim.dispatch_contract_command(&clicked);
            for _ in 0..4 {
                door_scene.consumer.consume(sim.sim_tick());
                assert_guests_active(sim);
                observe_response(sim);
            }
            let tree = sim.store().get(UI_TREE_KEY).unwrap().unwrap();
            assert!(tree.panels.iter().flat_map(|p|&p.nodes).any(|n|matches!(n,UiNode::Viewport(v) if v.accents.iter().any(|a|a.label==lib_i18n_contract::LocalizedText::key("intel.blocked").wire()&&matches!(a.shape,lib_render_desc::Accent::Burst)))));
            let IntelCmd::InstallJammer(zone) = *jammer else {
                unreachable!()
            };
            sim.dispatch_contract_command(&IntelCmd::Power(zone, false));
            for _ in 0..24 {
                door_scene.consumer.consume(sim.sim_tick());
                assert_guests_active(sim);
                observe_response(sim);
            }
            let tree = sim.store().get(UI_TREE_KEY).unwrap().unwrap();
            assert!(tree.panels.iter().flat_map(|p|&p.nodes).any(|n|matches!(n,UiNode::Viewport(v) if v.accents.iter().any(|a|["intel.alert","intel.incoming"].iter().any(|key|a.label==lib_i18n_contract::LocalizedText::key(key).wire())))),"No HQ report on blackout");
            for _ in 0..36 {
                door_scene.consumer.consume(sim.sim_tick());
                assert_guests_active(sim);
                observe_response(sim);
            }
            assert!(saw_callout, "no reinforcement callout on the sentry");
            assert!(saw_passengers, "missing extraction passengers {garrison:?}");
        }
    }

    // -------------------------------------------------------------------------
    // 17. Breakout Starter, Emergent Factions, Tiered Raids, Persistent Async
    //     Faction Bases, Bidirectional NPC Crossing & 1-Room Fogged Halo Buffer (#57)
    // -------------------------------------------------------------------------
    {
        use lib_door_contract::{
            DOORS_SUMMARY_KEY, DoorState, OrderDoorToggleCmd, RegisterDoorCmd, RevealZoneBounds,
        };
        use lib_factions_contract::{
            AttemptVaultBruteHackCmd, BaseHydrationState, BasePerimeterBounds, BountyCondition,
            BountyId, BreakoutCutFreeCmd, BreakoutState, DemoteNpcToAbstractSimCmd,
            FACTIONS_SUMMARY_KEY, FactionBaseId, FactionId, FactionKind, GenerateMegacorpWorldCmd,
            LootBossKeystickCmd, MegacorpRing, NpcSimTier, PostBountyCmd, PromoteNpcToFullSimCmd,
            RaidDoctrine, RegisterBountyKioskCmd, RegisterFactionBaseCmd, RegisterFactionCmd,
            ReportStarterThugCallInCmd, RequestBaseHydrationCmd, RescueQuestStatus,
            SubmitBountyAtKioskCmd, TriggerRaidCheckCmd, UnlockVaultWithKeystickCmd,
        };
        use lib_render_desc::ATTACHMENT_ELBOW_BLADE;
        use lib_worldgen_contract::{
            RevealZoneCmd, WORLDGEN_FOG_VISIBILITY_KEY, WORLDGEN_HALO_BUFFER_KEY,
        };
        use slice_doors::{DoorsSlice, ELEMENT_EXTERIOR_DOOR, MAT_DOOR_BULKHEAD};
        use slice_factions::{AsyncFactionPool, ELEMENT_GANG_THUG, FactionsSlice};

        let mut fsim = Simulation::new(SimulationConfig::default());
        fsim.mount_slice(Box::new(PawnStatsSlice::new())).unwrap();
        fsim.mount_slice(Box::new(build_baseline_stats_slice()))
            .unwrap();
        fsim.mount_slice(Box::new(AnatomySlice::new())).unwrap();
        fsim.mount_slice(Box::new(InventorySlice::new())).unwrap();
        fsim.mount_slice(Box::new(ProvenanceSlice::new())).unwrap();
        fsim.mount_slice(Box::new(MovementSlice::new(0.5))).unwrap();
        fsim.mount_slice(Box::new(JobsSlice::new())).unwrap();
        fsim.mount_slice(Box::new(WorldgenSlice::new(WorldSeed(0x5700_0001))))
            .unwrap();
        fsim.mount_slice(Box::new(UiBaseSlice::new())).unwrap();
        fsim.mount_slice(Box::new(DoorsSlice::new())).unwrap();
        fsim.mount_slice(Box::new(FactionsSlice::new())).unwrap();

        // Spawn 3 captive starter pawns in the derelict outskirts tower (x = 4..8)
        for x in [4.0_f32, 6.0, 8.0] {
            fsim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
                element_id: "slice_movement:runner_pawn".into(),
                transform: Transform::from_xyz(x, 5.0, 2.0),
                mesh: None,
            }));
        }
        // Spawn a sleeping gang thug on the unexplored halo side of a closed door (x = 22)
        fsim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
            element_id: ELEMENT_GANG_THUG.into(),
            transform: Transform::from_xyz(22.5, 5.0, 2.0),
            mesh: None,
        }));
        // Spawn a persistent garrison thug entity (for anatomy/inventory/provenance preservation)
        fsim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
            element_id: ELEMENT_GANG_THUG.into(),
            transform: Transform::from_xyz(42.0, 5.0, 2.0),
            mesh: None,
        }));
        // Spawn an exterior bulkhead door at x = 21 separating explored tower from fogged halo room
        fsim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
            element_id: ELEMENT_EXTERIOR_DOOR.into(),
            transform: Transform::from_xyz(21.5, 5.0, 2.0),
            mesh: None,
        }));
        fsim.sim_tick();

        let f_ids = fsim.entity_ids();
        let starter_blade_pawn = f_ids[0];
        let halo_thug = f_ids[3];
        let persistent_raider = f_ids[4];
        let halo_door = f_ids[5];

        // 17a. Captive breakout with 2-durability Elbow Blade mounted on elbow socket.
        let pre_breakout = fsim.store().get(FACTIONS_SUMMARY_KEY).unwrap().unwrap();
        assert_eq!(pre_breakout.breakout_state, BreakoutState::Captive);
        assert_eq!(pre_breakout.elbow_blade_durability, 2);
        assert_eq!(pre_breakout.elbow_blade_max_durability, 2);

        fsim.dispatch_contract_command(&BreakoutCutFreeCmd {
            actor_id: starter_blade_pawn,
        });
        fsim.sim_tick();
        fsim.sim_tick();

        let post_breakout = fsim.store().get(FACTIONS_SUMMARY_KEY).unwrap().unwrap();
        assert_eq!(post_breakout.breakout_state, BreakoutState::Free);
        assert_eq!(post_breakout.elbow_blade_durability, 1);
        assert_eq!(post_breakout.elbow_blade_holder, Some(starter_blade_pawn));

        let rig_snap = fsim
            .store()
            .get(chromaturm_core::entity_pawn_rig_key(starter_blade_pawn))
            .unwrap()
            .expect("pawn rig published");
        let elbow_att = rig_snap
            .attachments
            .iter()
            .find(|a| a.attachment_id == ATTACHMENT_ELBOW_BLADE)
            .expect("ElbowBlade attachment mounted on starter pawn");
        assert_eq!(elbow_att.socket, SocketId::RightArm);
        assert_eq!(elbow_att.zone, SocketZone::ElbowOuter);

        let mut rig_mesh = DynamicVoxelMesh::default();
        let emit = append_procedural_pawn_rig(
            &mut rig_mesh,
            Vec3f::ZERO,
            &rig_snap,
            ExpressionVisual::Neutral,
            prefabs.resolve("slice_movement:runner_pawn", &[]),
            palette.effects(),
            false,
        );
        assert!(
            emit.attachments_emitted >= 1,
            "ElbowBlade must emit rig geometry"
        );

        // 17b. Peaceful fallback ecology (RogueBots / WildCyberfauna) when zero factions are hostile.
        fsim.dispatch_contract_command(&TriggerRaidCheckCmd {
            target_pos: VoxelPos::new(8, 5, 2),
            force_dispatch: true,
        });
        fsim.sim_tick();
        let eco_snap = fsim.store().get(FACTIONS_SUMMARY_KEY).unwrap().unwrap();
        assert_eq!(eco_snap.hostile_faction_count(), 0);
        assert_eq!(eco_snap.fallback_ecology_raids, 1);

        // 17c. Register persistent gang faction + dormant base, wrong sleeping thugs ->
        //      Tier 1 non-lethal raid departing physically from base (garrison depleted).
        let gang_id = FactionId::new(5701);
        let gang_base_id = FactionBaseId::new(5710);
        let garrison_b = EntityId::from_u64(0x57B2);
        let garrison_c = EntityId::from_u64(0x57B3);
        fsim.dispatch_contract_command(&RegisterFactionCmd {
            faction_id: gang_id,
            name: "Outskirts Jackals".into(),
            kind: FactionKind::Gang,
            base_id: Some(gang_base_id),
        });
        fsim.dispatch_contract_command(&RegisterFactionBaseCmd {
            base_id: gang_base_id,
            faction_id: gang_id,
            bounds: BasePerimeterBounds::new(
                VoxelPos::new(40, 4, 0),
                VoxelPos::new(52, 10, 5),
                VoxelPos::new(40, 5, 2),
            ),
            initial_hydration: BaseHydrationState::AbstractDormant,
            garrison_ids: vec![persistent_raider, garrison_b, garrison_c],
            supplies: 60,
            morale: 75,
            raid_readiness: 65,
        });
        // Seed anatomy, inventory, and provenance on `persistent_raider` before crossing boundaries.
        fsim.dispatch_contract_command(&SetStatCmd::new(
            persistent_raider,
            anatomy_tags::LEFT_ARM,
            19.0,
        ));
        fsim.dispatch_contract_command(&AssignEntityNameCmd::new(
            persistent_raider,
            "Vex the Bruiser",
            pool::PAWN,
        ));
        fsim.dispatch_contract_command(&RecordProvenanceCmd::new(
            persistent_raider,
            ProvenanceEventKind::Custom,
            "Recruited into Outskirts Jackals",
        ));
        let stun_baton = EntityId::from_u64(0x57BA);
        fsim.dispatch_contract_command(&RegisterItemCmd {
            entity: stun_baton,
            name: "Shock Baton".into(),
            weight_kg: 1.5,
            volume_l: 1.5,
            composition: MaterialComposition::pure(MAT_STEEL),
            equipment: None,
            initial_location: EntityLocation::Placed(VoxelPos::new(42, 5, 2)),
        });
        fsim.dispatch_contract_command(&PickUpEntityCmd {
            carrier: persistent_raider,
            item: stun_baton,
        });
        fsim.sim_tick();

        // Starter thug call-in posts a small local Alive bounty -> NonLethalStunBonkLootCapture.
        fsim.dispatch_contract_command(&ReportStarterThugCallInCmd {
            faction_id: gang_id,
            target_pawn: starter_blade_pawn,
            caller_thug_id: persistent_raider,
            reason: "Stunned sleeping gang thugs during breakout".into(),
        });
        fsim.dispatch_contract_command(&TriggerRaidCheckCmd {
            target_pos: VoxelPos::new(10, 5, 2),
            force_dispatch: true,
        });
        fsim.sim_tick();

        let t1_snap = fsim.store().get(FACTIONS_SUMMARY_KEY).unwrap().unwrap();
        let gang_t1 = t1_snap.faction(gang_id).unwrap();
        assert_eq!(gang_t1.doctrine, RaidDoctrine::NonLethalStunBonkLootCapture);
        assert!(!gang_t1.doctrine.allows_lethal_weapons());
        assert_eq!(gang_t1.active_raid_count, 1);
        assert_eq!(
            t1_snap.base(gang_base_id).unwrap().garrison_ids,
            vec![garrison_c],
            "2 raiders must physically depart, depleting base garrison"
        );

        // 17d. Higher DeadOrAlive bounty escalates to LethalBladesFirearms hit squad.
        fsim.dispatch_contract_command(&PostBountyCmd {
            issuer_faction: gang_id,
            target_pawn: starter_blade_pawn,
            target_faceplate_id: Some("fp-starter".into()),
            amount_credits: 600,
            condition: BountyCondition::DeadOrAlive,
            reason: "Looted gang armory".into(),
        });
        fsim.dispatch_contract_command(&TriggerRaidCheckCmd {
            target_pos: VoxelPos::new(10, 5, 2),
            force_dispatch: true,
        });
        fsim.sim_tick();
        let t2_snap = fsim.store().get(FACTIONS_SUMMARY_KEY).unwrap().unwrap();
        assert_eq!(
            t2_snap.faction(gang_id).unwrap().doctrine,
            RaidDoctrine::LethalBladesFirearms
        );
        assert!(
            t2_snap
                .faction(gang_id)
                .unwrap()
                .doctrine
                .allows_lethal_weapons()
        );
        assert!(t2_snap.base(gang_base_id).unwrap().garrison_ids.is_empty());

        // 17d2. Public Bounty Kiosk turn-in Alive -> holding cell + building-only Rescue quest,
        //       plus Starter Ring 3-unique Megacorps and Two-Path Basement Vault Breach (#72).
        let kiosk_id = EntityId::from_u64(0x57E0);
        fsim.dispatch_contract_command(&RegisterBountyKioskCmd {
            kiosk_id,
            label: "Street Bounty Chute".into(),
            pos: VoxelPos::new(28, 5, 2),
            linked_tube_network: Some(1),
            linked_megacorp: None,
        });
        let bounty1_faceplate = t2_snap
            .bounty(BountyId::new(1))
            .expect("starter call-in bounty must exist")
            .target_faceplate_id
            .clone();
        fsim.dispatch_contract_command(&SubmitBountyAtKioskCmd {
            bounty_id: BountyId::new(1),
            kiosk_id,
            claimant_id: persistent_raider,
            target_pawn: starter_blade_pawn,
            delivered_alive: true,
            scanned_faceplate_id: Some(bounty1_faceplate),
            proof_of_kill_entity: None,
        });
        fsim.dispatch_contract_command(&GenerateMegacorpWorldCmd {
            seed: 7201,
            starter_base_pos: VoxelPos::new(10, 5, 2),
            outer_ring_count: 1,
        });
        fsim.sim_tick();
        let bn_snap = fsim.store().get(FACTIONS_SUMMARY_KEY).unwrap().unwrap();
        assert_eq!(bn_snap.rescue_quests.len(), 1);
        assert_eq!(bn_snap.rescue_quests[0].status, RescueQuestStatus::Active);
        assert!(!bn_snap.rescue_quests[0].exact_room_revealed);
        let starter_vaults: Vec<_> = bn_snap
            .vaults
            .iter()
            .filter(|v| v.ring == MegacorpRing::Starter)
            .collect();
        assert_eq!(starter_vaults.len(), 3);
        let va = starter_vaults[0].clone();
        let vb = starter_vaults[1].clone();
        fsim.dispatch_contract_command(&AttemptVaultBruteHackCmd {
            base_id: va.base_id,
            netrunner_id: starter_blade_pawn,
            encounter_pawns: vec![starter_blade_pawn],
            hack_skill: 15,
            roll_seed: 1,
        });
        let ks = vb.keystick_item_id.unwrap();
        fsim.dispatch_contract_command(&LootBossKeystickCmd {
            base_id: vb.base_id,
            actor_id: starter_blade_pawn,
            keystick_id: ks,
        });
        fsim.dispatch_contract_command(&UnlockVaultWithKeystickCmd {
            base_id: vb.base_id,
            actor_id: starter_blade_pawn,
            keystick_id: ks,
        });
        fsim.sim_tick();
        let breach_snap = fsim.store().get(FACTIONS_SUMMARY_KEY).unwrap().unwrap();
        assert!(breach_snap.vault(va.base_id).unwrap().vault_sealed);
        assert!(!breach_snap.vault(vb.base_id).unwrap().vault_sealed);

        // 17e. Bidirectional NPC boundary crossing (FullFidelity -> AbstractAsync -> FullFidelity)
        //      preserving exact EntityId, 42-part anatomy, inventory, and provenance.
        fsim.dispatch_contract_command(&DemoteNpcToAbstractSimCmd {
            entity_id: persistent_raider,
            base_id: gang_base_id,
        });
        fsim.sim_tick();
        fsim.dispatch_contract_command(&PromoteNpcToFullSimCmd {
            entity_id: persistent_raider,
            faction_id: Some(gang_id),
            world_pos: VoxelPos::new(26, 5, 2),
        });
        fsim.sim_tick();

        let preserved_stats = fsim
            .store()
            .get(entity_stat_snapshot_key(persistent_raider))
            .unwrap()
            .expect("42-part anatomy preserved across boundary crossing");
        assert_eq!(
            preserved_stats.effective(anatomy_tags::LEFT_ARM),
            Some(19.0)
        );
        let preserved_inv = fsim
            .store()
            .get(entity_inventory_snapshot_key(persistent_raider))
            .unwrap()
            .expect("inventory preserved across boundary crossing");
        assert!(
            preserved_inv
                .carried_in_hands
                .iter()
                .any(|item| item.entity == stun_baton)
        );
        let preserved_prov = fsim
            .store()
            .get(entity_provenance_key(persistent_raider))
            .unwrap()
            .expect("provenance preserved across boundary crossing");
        assert_eq!(preserved_prov.display_name, "Vex the Bruiser");
        assert!(!preserved_prov.entries.is_empty());

        // 17f. Separate-core async abstract base tick determinism + lazy hydration on fog reveal.
        let async_ticks_before = fsim
            .store()
            .get(FACTIONS_SUMMARY_KEY)
            .unwrap()
            .unwrap()
            .abstract_async_ticks;
        assert!(
            async_ticks_before >= 1,
            "dormant base must advance on separate-core AsyncFactionPool"
        );
        let pool_4 = AsyncFactionPool::new(4);
        let pool_1 = AsyncFactionPool::new(1);
        let det_batch = Arc::new(vec![
            slice_factions::AbstractBaseSnapshot {
                base_id: FactionBaseId::new(902),
                faction_id: gang_id,
                active_bounty_credits: 1200,
                doctrine: RaidDoctrine::LethalBladesFirearms,
                garrison_count: 3,
                supplies: 40,
                morale: 70,
                raid_readiness: 20,
            },
            slice_factions::AbstractBaseSnapshot {
                base_id: FactionBaseId::new(901),
                faction_id: gang_id,
                active_bounty_credits: 300,
                doctrine: RaidDoctrine::NonLethalStunBonkLootCapture,
                garrison_count: 2,
                supplies: 18,
                morale: 65,
                raid_readiness: 35,
            },
        ]);
        pool_4.submit_batch(100, 1, Arc::clone(&det_batch));
        pool_1.submit_batch(100, 1, det_batch);
        assert_eq!(
            pool_4.drain_all_blocking(),
            pool_1.drain_all_blocking(),
            "AsyncFactionPool must produce bit-identical barrier-ordered results across thread counts"
        );

        let dormant_supplies = fsim
            .store()
            .get(FACTIONS_SUMMARY_KEY)
            .unwrap()
            .unwrap()
            .base(gang_base_id)
            .unwrap()
            .supplies;
        fsim.dispatch_contract_command(&RequestBaseHydrationCmd {
            base_id: gang_base_id,
            target_state: BaseHydrationState::FullyHydrated,
        });
        fsim.sim_tick();
        let hydrated_base = fsim
            .store()
            .get(FACTIONS_SUMMARY_KEY)
            .unwrap()
            .unwrap()
            .base(gang_base_id)
            .unwrap()
            .clone();
        assert_eq!(
            hydrated_base.hydration_state,
            BaseHydrationState::FullyHydrated
        );
        assert!(
            hydrated_base.supplies >= dormant_supplies && hydrated_base.supplies > 60,
            "lazy hydration must materialize directly from live advanced abstract state (got {}, dormant {}, initial 60)",
            hydrated_base.supplies,
            dormant_supplies
        );

        // 17g. 1-room pre-generated fogged halo buffer around explored frontier + NPC opening
        //      a closed door from the unexplored halo side.
        fsim.dispatch_contract_command(&RegisterDoorCmd {
            door_id: halo_door,
            label: "Halo Bulkhead".into(),
            pos: VoxelPos::new(21, 5, 2),
            height_voxels: 3,
            initial_state: DoorState::Closed,
            occludes_fog: true,
            linked_reveal_zone: Some(RevealZoneBounds::new(
                VoxelPos::new(22, 4, 0),
                VoxelPos::new(30, 10, 5),
            )),
            closed_material: MAT_DOOR_BULKHEAD,
        });
        fsim.dispatch_contract_command(&RevealZoneCmd::new(
            VoxelPos::new(0, 0, 0),
            VoxelPos::new(19, 10, 5),
        ));
        fsim.sim_tick();

        let fog_snap = fsim
            .store()
            .get(WORLDGEN_FOG_VISIBILITY_KEY)
            .unwrap()
            .expect("fog snapshot published");
        let halo_snap = fsim
            .store()
            .get(WORLDGEN_HALO_BUFFER_KEY)
            .unwrap()
            .expect("1-room halo buffer snapshot published");
        let halo_npc_voxel = VoxelPos::new(22, 5, 2);
        assert!(
            !fog_snap.is_voxel_revealed(halo_npc_voxel),
            "1-room halo must remain visually shrouded in fog-of-war"
        );
        assert!(
            halo_snap.is_voxel_in_halo(halo_npc_voxel),
            "neighboring room beyond frontier must be pre-generated in 1-room halo"
        );

        // NPC standing on the unexplored halo side opens the door cleanly!
        fsim.dispatch_contract_command(&OrderDoorToggleCmd::open(halo_thug, halo_door));
        for _ in 0..25 {
            fsim.sim_tick();
            if fsim
                .store()
                .get(DOORS_SUMMARY_KEY)
                .unwrap()
                .is_some_and(|d| d.is_door_open(halo_door))
            {
                break;
            }
        }
        let door_after_halo = fsim.store().get(DOORS_SUMMARY_KEY).unwrap().unwrap();
        assert_eq!(
            door_after_halo.get(halo_door).unwrap().state,
            DoorState::Open,
            "NPC in pre-generated fogged halo must be able to open door from unexplored side"
        );

        // 17h. Lossless save()/load() round-trip across slice-factions & slice-worldgen.
        let f_save = fsim.capture_save_snapshot();
        let factions_blob = f_save
            .slice_snapshots
            .get("slice-factions")
            .expect("slice-factions snapshot present")
            .clone();
        let mut restored_factions = FactionsSlice::new();
        chromaturm_core::Slice::load(&mut restored_factions, factions_blob.clone())
            .expect("slice-factions reload");
        assert_eq!(
            chromaturm_core::Slice::save(&restored_factions).expect("re-save"),
            factions_blob
        );
        assert_eq!(
            restored_factions
                .state()
                .npc_tiers
                .get(&persistent_raider)
                .unwrap()
                .tier,
            NpcSimTier::FullFidelity
        );

        let wg_blob = f_save
            .slice_snapshots
            .get("slice-worldgen")
            .expect("slice-worldgen snapshot present")
            .clone();
        let mut restored_wg = WorldgenSlice::default();
        chromaturm_core::Slice::load(&mut restored_wg, wg_blob.clone())
            .expect("slice-worldgen reload");
        assert_eq!(
            chromaturm_core::Slice::save(&restored_wg).expect("re-save"),
            wg_blob
        );
        assert!(
            restored_wg.halo_fog_cell_count() > 0,
            "restored worldgen must preserve 1-room halo buffer"
        );
    }

    // -------------------------------------------------------------------------
    // 18. Foreground `+Z` Cyberpunk Boulevard & Flying-Car Sky-Lanes (Issue #59)
    //     - Ground-level `+Z` boulevard & multi-altitude sky-lane ambient traffic
    //     - `RaidDispatchedEvent` -> visible raider vehicle transit & disembark
    //     - `MegacorpRetaliationEvent` -> visible megacorp sky-lane drone dispatch
    //     - `HailInterTowerTransitCmd` -> `InterTowerShuttle` arrival & boarding
    //     - Depth-fade alpha reduction over focused bounds + click-through picking
    //     - Lossless `save()`/`load()` round-trip across active lanes & vehicles
    // -------------------------------------------------------------------------
    {
        use chromaturm_core::{
            RenderDelta, RenderableSpawn, Slice, SliceContractEvent, TAG_ACTOR_PAWN,
        };
        use chromaturm_shell::render_consumer::RenderDeltaConsumer;
        use chromaturm_shell::renderer::picking::{PickTargetKind, pick_viewport_entity};
        use lib_factions_contract::{FactionId, FactionKind, RaidDispatchedEvent, RaidDoctrine};
        use lib_transit_contract::{
            DEFAULT_DEPTH_FADE_ALPHA, ForegroundFocusBounds, HailInterTowerTransitCmd,
            InterTowerTransitBoardedEvent, SetForegroundFocusBoundsCmd, TAG_FOREGROUND_TRANSIT,
            TRANSIT_SUMMARY_KEY, TransitMission, TransitPassengersDisembarkedEvent, VehicleKind,
        };
        use lib_vending_contract::{MegacorpRetaliationEvent, RetaliationKind};
        use slice_foreground_transit::ForegroundTransitSlice;

        let mut tsim = Simulation::new(SimulationConfig::default());
        tsim.mount_slice(Box::new(UiBaseSlice::new()))
            .expect("mount ui-base");
        tsim.mount_slice(Box::new(ForegroundTransitSlice::new()))
            .expect("mount slice-foreground-transit");

        // 18a. Ground-level +Z boulevard & multi-altitude sky-lane ambient traffic advancing deterministically.
        tsim.sim_tick();
        let snap_t1 = tsim
            .store()
            .get(TRANSIT_SUMMARY_KEY)
            .unwrap()
            .expect("TransitSummarySnapshot published");
        assert!(snap_t1.lanes.len() >= 5);
        assert!(snap_t1.ground_vehicle_count() >= 2);
        assert!(snap_t1.sky_vehicle_count() >= 4);
        assert!(snap_t1.all_click_through());
        let first_x_t1 = snap_t1.vehicles[0].pos[0];

        tsim.sim_tick();
        let snap_t2 = tsim.store().get(TRANSIT_SUMMARY_KEY).unwrap().unwrap();
        assert_ne!(
            snap_t2.vehicles[0].pos[0], first_x_t1,
            "ambient foreground +Z traffic must advance deterministically each tick"
        );

        // 18b. RaidDispatchedEvent -> visible GangTruck transit along +Z, arrival & disembark.
        let raider_ids = vec![EntityId::from_u64(0xE181), EntityId::from_u64(0xE182)];
        tsim.publish_contract(&RaidDispatchedEvent {
            raid_id: 18,
            faction_id: FactionId::new(1),
            faction_kind: FactionKind::Gang,
            doctrine: RaidDoctrine::NonLethalStunBonkLootCapture,
            origin_base_id: None,
            target_pos: VoxelPos::new(16, 5, 2),
            raider_entity_ids: raider_ids,
            is_fallback_ecology: false,
        })
        .expect("publish RaidDispatchedEvent");
        tsim.sim_tick();
        let snap_raid = tsim.store().get(TRANSIT_SUMMARY_KEY).unwrap().unwrap();
        assert!(
            snap_raid.vehicles.iter().any(|v| {
                v.kind == VehicleKind::GangTruck && v.mission == TransitMission::RaiderArrival
            }),
            "RaidDispatchedEvent must dispatch a visible GangTruck on +Z boulevard"
        );

        // 18c. MegacorpRetaliationEvent -> visible MegacorpDrone on +Z sky-lane.
        tsim.publish_contract(&MegacorpRetaliationEvent {
            machine_id: EntityId::from_u64(0xE18A),
            corp_name: "Kurogane Sec".into(),
            kind: RetaliationKind::SecurityDroneDispatch,
            severity: 2,
            offender: EntityId::from_u64(0xE18B),
        })
        .expect("publish MegacorpRetaliationEvent");
        tsim.sim_tick();
        let snap_corp = tsim.store().get(TRANSIT_SUMMARY_KEY).unwrap().unwrap();
        assert!(
            snap_corp.vehicles.iter().any(|v| {
                v.kind == VehicleKind::MegacorpDrone
                    && v.mission == TransitMission::MegacorpRetaliation
            }),
            "MegacorpRetaliationEvent must dispatch a visible MegacorpDrone on +Z sky-lane"
        );

        // 18d. HailInterTowerTransitCmd -> InterTowerShuttle arrival & boarding.
        let hailed_pawn = EntityId::from_u64(0xE18F);
        tsim.dispatch_contract_command(&HailInterTowerTransitCmd {
            requester_id: hailed_pawn,
            passenger_ids: vec![hailed_pawn],
            pickup_pos: VoxelPos::new(12, 10, 2),
            prefer_sky_dock: true,
            destination_tower: "Neo-Kowloon Spire".into(),
        });
        tsim.sim_tick();
        assert!(
            tsim.store()
                .get(TRANSIT_SUMMARY_KEY)
                .unwrap()
                .unwrap()
                .vehicles
                .iter()
                .any(|v| v.kind == VehicleKind::InterTowerShuttle
                    && v.mission == TransitMission::InterTowerHail)
        );

        // 18e. Depth-fade alpha reduction when overlapping focused room bounds + strict click-through.
        tsim.dispatch_contract_command(&SetForegroundFocusBoundsCmd {
            bounds: Some(ForegroundFocusBounds::new(-20.0, 50.0, 0.0, 25.0)),
        });
        tsim.sim_tick();
        let snap_faded = tsim.store().get(TRANSIT_SUMMARY_KEY).unwrap().unwrap();
        assert!(snap_faded.faded_vehicle_count() >= 1);
        assert!(
            snap_faded
                .vehicles
                .iter()
                .all(|v| (v.depth_fade_alpha - DEFAULT_DEPTH_FADE_ALPHA).abs() < 1e-4)
        );
        assert!(snap_faded.all_click_through());

        // Verify strict click-through picking: +Z vehicle directly in front of 0-plane pawn never blocks click.
        let pick_cam = Camera {
            position: Vec3f::new(11.0, 9.0, 32.0),
            target: Vec3f::new(11.0, 9.0, 2.0),
            up: Vec3f::Y,
            fov_y_degrees: 36.0,
            near: 0.3,
            far: 180.0,
        };
        let mut pick_consumer = RenderDeltaConsumer::new(24);
        let plane_pawn = EntityId::from_u64(0xE190);
        let fg_vehicle = EntityId::from_u64(0xE191);
        let mut pdelta = RenderDelta::new(1);
        pdelta.spawned_renderables.push(RenderableSpawn {
            entity: plane_pawn,
            element_id: "slice_movement:runner_pawn".into(),
            active_element_id: "slice_movement:runner_pawn".into(),
            tags: vec![TAG_ACTOR_PAWN.into()],
            transform: Transform::from_xyz(11.0, 8.2, 2.0),
            mesh: None,
        });
        pdelta.spawned_renderables.push(RenderableSpawn {
            entity: fg_vehicle,
            element_id: "slice_foreground_transit:ambient_spinner".into(),
            active_element_id: "slice_foreground_transit:ambient_spinner".into(),
            tags: vec![TAG_FOREGROUND_TRANSIT.into(), TAG_ACTOR_PAWN.into()],
            transform: Transform::from_xyz(11.0, 8.2, 9.0),
            mesh: None,
        });
        pick_consumer.consume(pdelta);
        let picked = pick_viewport_entity(
            &pick_cam,
            (1280.0, 720.0),
            (640.0, 360.0),
            &pick_consumer,
            None,
            1.0,
        )
        .expect("0-plane pawn behind +Z vehicle must be picked");
        assert_eq!(picked.entity_id, plane_pawn);
        assert_eq!(picked.kind, PickTargetKind::Pawn);

        // Advance simulation so raider GangTruck disembarks and InterTowerShuttle boards cleanly.
        for _ in 0..80 {
            tsim.sim_tick();
        }
        let snap_done = tsim.store().get(TRANSIT_SUMMARY_KEY).unwrap().unwrap();
        assert!(
            snap_done.total_disembarked >= 2,
            "raider vehicle must disembark passengers (got {})",
            snap_done.total_disembarked
        );
        assert!(
            snap_done.total_boarded >= 1,
            "inter-tower shuttle must board hailed pawn (got {})",
            snap_done.total_boarded
        );
        let _ = (
            TransitPassengersDisembarkedEvent::INTERFACE_ID,
            InterTowerTransitBoardedEvent::INTERFACE_ID,
        );

        // 18f. Lossless save()/load() round-trip across active vehicles, lanes, and missions.
        let t_save = tsim.capture_save_snapshot();
        let transit_blob = t_save
            .slice_snapshots
            .get("slice-foreground-transit")
            .expect("slice-foreground-transit snapshot present")
            .clone();
        let mut restored_transit = ForegroundTransitSlice::new();
        restored_transit
            .load(transit_blob.clone())
            .expect("slice-foreground-transit reload");
        assert_eq!(restored_transit.save().expect("re-save"), transit_blob);
    }

    // -------------------------------------------------------------------------
    // 19. Pseudo-localization (`--pseudo-l10n`) HUD overflow verification
    // -------------------------------------------------------------------------
    let hud_tree = session
        .simulation()
        .store()
        .get(UI_TREE_KEY)
        .unwrap()
        .expect("live session publishes UiTree");
    let pseudo_shapes = chromaturm_shell::egui_hud::render_ui_tree_headless_shape_count(
        &hud_tree,
        (1280, 720),
        chromaturm_shell::egui_hud::HudRenderOptions { pseudo_l10n: true },
    );
    assert!(
        pseudo_shapes > 0,
        "pseudo-l10n HUD pass must emit egui shapes cleanly"
    );

    // -------------------------------------------------------------------------
    // 20. Overarching Story & City Ecology (#67): Basement Vats, Soft-Cap Wars,
    //     Organic #72 Vault Breach Revelation, Recall Protocol & Multi-World Exodus
    // -------------------------------------------------------------------------
    {
        use chromaturm_core::Slice as _;
        use lib_factions_contract::{
            FACTIONS_SUMMARY_KEY, GenerateMegacorpWorldCmd, LootBossKeystickCmd,
            UnlockVaultWithKeystickCmd,
        };
        use lib_story_contract::{
            BoardSkyLinerCmd, ConstructBroadcastSpireCmd, ExodusDestination,
            ExtractRootSigningKeyCmd, HijackSkyLinerCmd, LaunchExodusCmd, PawnBlueprintSpec,
            REDACTED_ORIGIN_BATCH_TAG, RegisterFabricationVatCmd, RegisterFactionEcologyCmd,
            RegisterSkyLinerCmd, RegisterStarterOriginCmd, SHUTTLE_MANIFEST_KEY, STORY_SUMMARY_KEY,
            ShuttleAnatomyPartState, ShuttleCargoEntry, ShuttleId, StoryAct, StoryResolution,
            TransmitRootFirmwarePatchCmd, VatId, VatOwnerKind,
        };
        use lib_worldgen_contract::{
            DEFAULT_SUPERFLAT_STONE_MATERIAL, DEFAULT_SUPERFLAT_SURFACE_MATERIAL, WorldGenMode,
        };
        use slice_factions::FactionsSlice;
        use slice_story::StorySlice;

        let mut ssim = Simulation::new(SimulationConfig::default());
        ssim.mount_slice(Box::new(ProvenanceSlice::new())).unwrap();
        ssim.mount_slice(Box::new(InventorySlice::new())).unwrap();
        ssim.mount_slice(Box::new(WorldgenSlice::new(WorldSeed(67))))
            .unwrap();
        ssim.mount_slice(Box::new(FactionsSlice::new())).unwrap();
        ssim.mount_slice(Box::new(StorySlice::new())).unwrap();

        let spire_entity = EntityId::from_u64(67_010);

        ssim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
            element_id: "core:actor_pawn".into(),
            transform: Transform::from_xyz(0.0, 0.0, 2.0),
            mesh: None,
        }));
        ssim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
            element_id: "core:actor_pawn".into(),
            transform: Transform::from_xyz(2.0, 0.0, 2.0),
            mesh: None,
        }));

        // Generate #72 Megacorp world so we can breach a real Starter Ring vault.
        ssim.dispatch_contract_command(&GenerateMegacorpWorldCmd {
            seed: 0x67_0067,
            starter_base_pos: VoxelPos::new(0, 0, 2),
            outer_ring_count: 1,
        });
        ssim.sim_tick();

        let spawned = ssim.entity_ids();
        let starter_pawn = spawned[0];
        let open_pawn = spawned[1];

        let fac_snap = ssim.store().get(FACTIONS_SUMMARY_KEY).unwrap().unwrap();
        let target_vault = fac_snap
            .vaults
            .first()
            .expect("Megacorp world must spawn at least one basement vault")
            .clone();

        // Act 1: Blank Serial provenance tag + register Megacorp basement vat & street ecology.
        ssim.dispatch_contract_command(&RegisterStarterOriginCmd {
            pawn_id: starter_pawn,
            display_name: "Kestrel-67".into(),
            open_faceplate: false,
        });
        ssim.dispatch_contract_command(&RegisterStarterOriginCmd {
            pawn_id: open_pawn,
            display_name: "Aegis-Open".into(),
            open_faceplate: true,
        });
        let gang_faction = lib_factions_contract::FactionId::new(67_900);
        ssim.dispatch_contract_command(&RegisterFactionEcologyCmd {
            faction_id: target_vault.faction_id,
            is_megacorp: true,
            initial_population: 4,
            soft_pop_cap: 6,
        });
        ssim.dispatch_contract_command(&RegisterFactionEcologyCmd {
            faction_id: gang_faction,
            is_megacorp: false,
            initial_population: 2,
            soft_pop_cap: 4,
        });
        ssim.dispatch_contract_command(&RegisterFabricationVatCmd {
            vat_id: VatId::new(671),
            base_id: target_vault.base_id,
            faction_id: target_vault.faction_id,
            owner: VatOwnerKind::Megacorp,
            pos: VoxelPos::new(40, -10, 2),
            production_interval_ticks: 4,
            blueprint: PawnBlueprintSpec::default(),
        });

        // Advance ticks so vat prints batches (~1/3 desertion) and triggers soft-cap proxy wars.
        for _ in 0..38 {
            ssim.sim_tick();
        }
        let eco_snap = ssim.store().get(STORY_SUMMARY_KEY).unwrap().unwrap();
        assert_eq!(eco_snap.act, StoryAct::Act1BlankSerial);
        assert!(eco_snap.total_fabricated >= 9);
        assert!(eco_snap.total_deserters >= 3);
        assert!(eco_snap.total_proxy_wars >= 1);

        // Verify Act 1 redacted batch provenance landed in `slice-provenance`.
        let prov = ssim
            .store()
            .get(entity_provenance_key(starter_pawn))
            .unwrap()
            .expect("starter pawn provenance recorded");
        assert!(
            prov.entries
                .iter()
                .any(|e| e.detail.contains(REDACTED_ORIGIN_BATCH_TAG)),
            "starter pawn provenance must carry ORIGIN // [REDACTED]"
        );

        // Act 2: Organic discovery via #72 Path B Keystick Heist -> VaultUnsealedEvent -> Act 3 Recall!
        let keystick = target_vault.keystick_item_id.expect("vault has keystick");
        ssim.dispatch_contract_command(&LootBossKeystickCmd {
            base_id: target_vault.base_id,
            actor_id: starter_pawn,
            keystick_id: keystick,
        });
        ssim.dispatch_contract_command(&UnlockVaultWithKeystickCmd {
            base_id: target_vault.base_id,
            actor_id: starter_pawn,
            keystick_id: keystick,
        });
        ssim.sim_tick();
        ssim.sim_tick();

        let rev_snap = ssim.store().get(STORY_SUMMARY_KEY).unwrap().unwrap();
        assert_eq!(rev_snap.discovered_vat_count(), 1);
        assert_eq!(rev_snap.act, StoryAct::Act3RecallProtocol);
        assert!(rev_snap.recall.armed);

        // Break the Signal: steal Root Signing Key + build Rooftop Broadcast Spire + transmit patch.
        ssim.dispatch_contract_command(&ExtractRootSigningKeyCmd {
            actor_id: starter_pawn,
            vat_id: VatId::new(671),
        });
        ssim.dispatch_contract_command(&ConstructBroadcastSpireCmd {
            spire_entity_id: spire_entity,
            pos: VoxelPos::new(0, 24, 2),
        });
        ssim.dispatch_contract_command(&TransmitRootFirmwarePatchCmd {
            spire_entity_id: spire_entity,
        });
        ssim.sim_tick();

        let lib_snap = ssim.store().get(STORY_SUMMARY_KEY).unwrap().unwrap();
        assert!(lib_snap.root_patch_transmitted);
        assert!(lib_snap.recall.neutralized_by_root_patch);

        // Resolution 3: Hijack rooftop Sky-Liner, board pawn + shrunk vending machine, launch to Different Planet!
        let shuttle_id = ShuttleId::new(6799);
        ssim.dispatch_contract_command(&RegisterSkyLinerCmd {
            shuttle_id,
            base_id: target_vault.base_id,
            rooftop_pos: VoxelPos::new(40, 20, 2),
            max_passengers: 4,
        });
        ssim.dispatch_contract_command(&HijackSkyLinerCmd {
            shuttle_id,
            actor_id: starter_pawn,
        });
        ssim.dispatch_contract_command(&BoardSkyLinerCmd {
            shuttle_id,
            pawn_id: starter_pawn,
            anatomy_parts: vec![ShuttleAnatomyPartState {
                part_id: 0,
                hp: 30.0,
                max_hp: 30.0,
                cyber_tag: "holo_faceplate".into(),
            }],
            extra_pocket_cargo: vec![ShuttleCargoEntry {
                item_id: EntityId::from_u64(67_555),
                label: "Shrunk Vending Machine".into(),
                is_shrunk: true,
                shrink_factor: 0.125,
                mass_kg: 1.5,
                tags: vec!["vending_machine".into(), "shrunk".into()],
            }],
            extra_provenance_lines: Vec::new(),
        });
        ssim.dispatch_contract_command(&LaunchExodusCmd {
            shuttle_id,
            destination: ExodusDestination::DifferentPlanet,
            next_seed: WorldSeed(0xF804_71E8),
        });
        ssim.sim_tick();
        ssim.sim_tick();

        // Generate a superflat region on the new frontier planet and verify flat plains + infinite stone down.
        ssim.dispatch_contract_command(&GenerateRegionCmd::new(
            VoxelPos::new(0, -4, 0),
            VoxelPos::new(3, 3, 2),
        ));
        ssim.sim_tick();

        let wg_snap = ssim.store().get(WORLDGEN_STATUS_KEY).unwrap().unwrap();
        assert_eq!(wg_snap.mode, WorldGenMode::PlanetarySuperflat);
        assert_eq!(wg_snap.seed, WorldSeed(0xF804_71E8));
        assert_eq!(
            ssim.voxels().get(VoxelPos::new(1, 0, 1)),
            DEFAULT_SUPERFLAT_SURFACE_MATERIAL,
            "superflat surface at y=0 must be flat plains"
        );
        assert_eq!(
            ssim.voxels().get(VoxelPos::new(1, -3, 1)),
            DEFAULT_SUPERFLAT_STONE_MATERIAL,
            "superflat subsurface at y<0 must be infinite stone downwards"
        );
        assert_eq!(
            ssim.voxels().get(VoxelPos::new(1, 2, 1)),
            0,
            "superflat above surface y>0 must be open sky"
        );

        let exodus_snap = ssim.store().get(STORY_SUMMARY_KEY).unwrap().unwrap();
        assert_eq!(
            exodus_snap.resolution,
            StoryResolution::ExodusDifferentPlanet
        );
        assert!(exodus_snap.resolution.is_continuation());
        assert_eq!(exodus_snap.world_generation_index, 2);

        let manifest = ssim.store().get(SHUTTLE_MANIFEST_KEY).unwrap().unwrap();
        assert_eq!(manifest.pawns.len(), 1);
        assert_eq!(manifest.total_shrunk_cargo(), 1);
        assert!(
            manifest.pawns[0]
                .provenance_lines
                .iter()
                .any(|l| l.contains(REDACTED_ORIGIN_BATCH_TAG)),
            "shuttle manifest must preserve #31 provenance across worlds"
        );

        // Lossless save()/load() round-trip on slice-story and slice-worldgen.
        let s_save = ssim.capture_save_snapshot();
        let story_blob = s_save
            .slice_snapshots
            .get("slice-story")
            .expect("slice-story snapshot present")
            .clone();
        let mut restored_story = StorySlice::new();
        restored_story.load(story_blob.clone()).unwrap();
        assert_eq!(restored_story.save().unwrap(), story_blob);
    }
}
