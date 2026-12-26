//! Single Canonical End-to-End Click-Through User Journey for Chromaturm.
//!
//! Per `AGENTS.md` Testing Strategy, this file contains **EXACTLY ONE** `#[test]`
//! function driving `ShellAppSession` from Title launch to clean Quit strictly
//! via typed [`UiClick`] interactions flowing through the Thin Core, Central
//! Event Bus, Tier 3 `TypedStore`, and typed `RenderDelta` stream.

use chromaturm_core::{
    Capability, ExpressionId, NeedKind, SliceChangeKind, SliceManifest, SlicesLock, TypedStore,
    Vec3, VoxelPos,
};
use chromaturm_shell::app_session::{
    ClickOutcome, SessionError, ShellAppSession, ShellSessionConfig, WORKSPACE_SLICE_IDS,
};
use chromaturm_shell::ui::{AppScreen, UiClick};
use chromaturm_shell::window::VisualScale;
use slice_acid_rain::{AcidRainConfig, WEATHER_STATE_KEY, WeatherPhase};
use slice_faulty_vending::VENDING_MALFUNCTIONS_KEY;
use slice_needs::AVERAGE_MOOD_KEY;
use slice_voxel_build::{BUILT_VOXEL_COUNT_KEY, MAT_CATWALK_GRATE, MAT_NEON_CONCRETE};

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

    let config = ShellSessionConfig {
        // Deterministic 100% malfunction roll for reproducible E2E verification.
        vending_seed: 0x2077_E2E1,
        vending_malfunction_percent: 100,
        // Compact deterministic weather cycle so Steps 3-4 stay Clear and Step 5 enters AcidDownpour.
        acid_rain: AcidRainConfig {
            seed: 0xAC1D_E2E0,
            clear_ticks: 6,
            drizzle_ticks: 3,
            downpour_ticks: 6,
            phase_jitter_ticks: 0,
            exposed_mood_penalty: 5.0,
            spark_interval_ticks: 2,
        },
        extra_candidate_manifests: vec![privileged_manifest],
        ..ShellSessionConfig::default()
    };

    let mut session = ShellAppSession::launch(config);
    assert_eq!(session.screen(), AppScreen::Title);
    assert_eq!(session.visual_scale(), VisualScale::TacticalVoxel);
    assert_eq!(session.render_consumer().cutaway_y(), 16);

    let opened = session
        .click(UiClick::StartNewEnclave)
        .expect("Start New Enclave click succeeds from Title");
    assert_eq!(opened, ClickOutcome::OpenedSliceModal { row_count: 6 });
    assert_eq!(session.screen(), AppScreen::SliceChangesModal);

    // -------------------------------------------------------------------------
    // 2. Slice Changes Modal -> verify Risk-Tiered defaults, toggle privileged
    //    slice explicitly, and click OK
    // -------------------------------------------------------------------------
    {
        let modal = session.slice_modal();
        assert_eq!(modal.rows.len(), 6);

        // All 5 sandboxed workspace slices default ON (checked = true).
        for slice_id in WORKSPACE_SLICE_IDS {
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

        // Extra simulated privileged slice defaults OFF (checked = false) with permission diff.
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

    // Explicitly opt in by clicking the privileged slice toggle.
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

    // Click OK -> mounts all 5 uniform workspace slices, persists SlicesLock, seeds rooftop enclave.
    let started = session
        .click(UiClick::ConfirmSliceModal)
        .expect("confirming Slice Changes Modal enters InGameHud");
    let actors = match started {
        ClickOutcome::EnclaveStarted {
            mounted_slices,
            actors,
        } => {
            assert_eq!(mounted_slices, WORKSPACE_SLICE_IDS);
            actors
        }
        other => panic!("expected EnclaveStarted, got {other:?}"),
    };
    assert_eq!(session.screen(), AppScreen::InGameHud);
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
    // 4x3 rooftop floor at y = 0 (12 voxels: concrete deck + catwalk edge at x = 3).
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
    // 3x3 overhead shelter canopy at y = 3 covering Runner A at (1, 1, 1) (9 voxels).
    // Column x = 3 remains open sky so Runner B and the vending machine stay exposed.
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

    // No backdoor mutation: voxels are not placed until simulation ticks run `slice-voxel-build`.
    assert_eq!(session.simulation().voxels().solid_voxel_count(), 0);

    // Step 2 frames @ 50ms (20 Hz fixed-timestep = 2 ticks):
    // Tick 1 places all 21 voxels via `slice-voxel-build`; Tick 2 propagates `VoxelChanged`
    // to `slice-voxel-build` (`BUILT_VOXEL_COUNT_KEY`) and `slice-acid-rain` shelter map.
    let build_step = match session
        .click(UiClick::StepFrames {
            frames: 2,
            dt_seconds: 0.05,
        })
        .expect("step frames after build clicks")
    {
        ClickOutcome::FramesStepped(summary) => summary,
        other => panic!("expected FramesStepped, got {other:?}"),
    };
    assert_eq!(build_step.ticks_executed, 2);
    assert_eq!(session.simulation().voxels().solid_voxel_count(), 21);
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
        "voxel placements mark rooftop chunk dirty for Binary Greedy Meshing"
    );

    // -------------------------------------------------------------------------
    // 4. Dispense synth-noodles at vending machine -> step frames -> verify
    //    Event Bus -> `slice-faulty-vending` (Spark + Annoyed + Mood -20)
    //    and `slice-needs` telemetry (`AVERAGE_MOOD_KEY`)
    // -------------------------------------------------------------------------
    session
        .click(UiClick::DispenseSynthNoodles {
            dispenser: actors.vending_machine,
            recipient: actors.runner_b,
        })
        .expect("click Dispense Synth-Noodles");

    // Step 3 frames @ 50ms:
    // - Tick 3: Core applies `DispenseItem` -> emits `CoreEvent::ItemDispensed`
    // - Tick 4: `FaultyVendingSlice` reacts -> `ModifyNeed(Mood, -20)`, `EmitSpark`, `SetExpression(Annoyed)`
    // - Tick 5: `NeedsSlice` ingests `NeedChanged(Mood, 80.0)` and updates `AVERAGE_MOOD_KEY = 90.0`
    let dispense_step = match session
        .click(UiClick::StepFrames {
            frames: 3,
            dt_seconds: 0.05,
        })
        .expect("step frames after dispensing synth-noodles")
    {
        ClickOutcome::FramesStepped(summary) => summary,
        other => panic!("expected FramesStepped, got {other:?}"),
    };
    assert_eq!(dispense_step.ticks_executed, 3);

    let vending_pos = Vec3::new(3.0, 1.0, 2.0);
    let vending_sparks: Vec<_> = dispense_step
        .deltas_consumed
        .iter()
        .flat_map(|d| d.spark_effects.iter())
        .collect();
    assert_eq!(
        vending_sparks.len(),
        1,
        "faulty vending malfunction must emit exactly one SparkEffect"
    );
    assert_eq!(vending_sparks[0].position, vending_pos);

    let runner_b_post_vending = session
        .simulation()
        .entities()
        .get(actors.runner_b)
        .expect("Runner B alive");
    assert_eq!(
        runner_b_post_vending.needs.get(&NeedKind::Mood),
        Some(&80.0),
        "FaultyVendingSlice drops Runner B mood by -20"
    );
    assert_eq!(runner_b_post_vending.expression, ExpressionId::Annoyed);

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
        "slice-needs must reflect Runner A (100) + Runner B (80) = 90.0 average mood"
    );

    // Record sheltered Runner A's calm pre-rain state before weather shifts.
    let runner_a_expr_before_rain = session
        .render_consumer()
        .renderable(actors.runner_a)
        .expect("Runner A renderable")
        .expression;
    assert_ne!(runner_a_expr_before_rain, ExpressionId::Annoyed);

    // -------------------------------------------------------------------------
    // 5. Step frames into `AcidDownpour` via `slice-acid-rain` -> verify:
    //    - Sheltered Runner A stays dry & unaffected
    //    - Exposed Runner B reacts (Mood drops further + Annoyed)
    //    - Exposed Vending Machine sparks under acid rain
    // -------------------------------------------------------------------------
    // Step 3 frames into `NeonDrizzle` (Ticks 6..=8).
    session
        .click(UiClick::StepFrames {
            frames: 3,
            dt_seconds: 0.05,
        })
        .expect("step into NeonDrizzle");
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

    // Step 4 frames into `AcidDownpour` (Ticks 9..=12).
    let downpour_step = match session
        .click(UiClick::StepFrames {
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

    // Roof-sheltered Runner A stays completely dry & unaffected by acid rain.
    let runner_a_rec = session
        .simulation()
        .entities()
        .get(actors.runner_a)
        .expect("Runner A alive");
    assert_eq!(
        runner_a_rec.needs.get(&NeedKind::Mood),
        None,
        "sheltered Runner A must receive zero Mood penalties during AcidDownpour"
    );
    assert!(
        runner_a_rec
            .needs
            .get(&NeedKind::Hunger)
            .is_some_and(|&h| h < 100.0),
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

    // Exposed Runner B loses further Mood (80.0 -> 60.0 across 4 downpour ticks @ -5.0) and reacts Annoyed.
    let runner_b_post_rain = session
        .simulation()
        .entities()
        .get(actors.runner_b)
        .expect("Runner B alive");
    assert_eq!(runner_b_post_rain.needs.get(&NeedKind::Mood), Some(&60.0));
    assert_eq!(runner_b_post_rain.expression, ExpressionId::Annoyed);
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

    // Exposed Synth-Noodle Vending Machine emits periodic rain sparks + neon light deltas.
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
        "acid-rain sparks emit dynamic LightDelta packets for Clustered Forward+"
    );

    // -------------------------------------------------------------------------
    // 6. Click Cutaway Floor slider and Optical Zoom control -> verify
    //    `cutaway_y` and `VisualScale::OpticalPbr` transitions (zero remeshing)
    // -------------------------------------------------------------------------
    let cutaway_outcome = session
        .click(UiClick::SetCutawayFloor(2))
        .expect("click Cutaway Floor slider");
    assert_eq!(cutaway_outcome, ClickOutcome::CutawayUpdated { cutaway_y: 2 });
    assert_eq!(session.render_consumer().cutaway_y(), 2);
    assert!(
        session.render_consumer_mut().drain_remesh_queue().is_empty(),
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
    assert_eq!(hud.built_voxel_count, 21);
    assert_eq!(hud.vending_malfunctions, 1);
    assert_eq!(hud.weather.unwrap().phase, WeatherPhase::AcidDownpour);

    // -------------------------------------------------------------------------
    // 7. Click Quit -> verify clean exit state, persisted `SlicesLock` snapshot,
    //    and zero errors
    // -------------------------------------------------------------------------
    let exit_report = match session.click(UiClick::Quit).expect("clean Quit succeeds") {
        ClickOutcome::Exited(report) => report,
        other => panic!("expected Exited report, got {other:?}"),
    };

    assert_eq!(session.screen(), AppScreen::Exited);
    assert_eq!(exit_report.final_screen, AppScreen::Exited);
    assert_eq!(exit_report.active_slices, WORKSPACE_SLICE_IDS);
    assert_eq!(exit_report.solid_voxel_count, 21);
    assert_eq!(exit_report.renderable_count, 3);
    assert_eq!(exit_report.final_cutaway_y, 2);
    assert_eq!(exit_report.final_visual_scale, VisualScale::OpticalPbr);
    assert_eq!(exit_report.total_frames, 12);
    assert_eq!(exit_report.total_ticks, 13); // 1 initial spawn tick + 12 stepped ticks
    assert_eq!(exit_report.total_deltas_consumed, 13);

    // Verify persisted `slices_lock.toml` snapshot round-trips losslessly.
    let reparsed_lock = SlicesLock::parse_toml(&exit_report.slices_lock_toml)
        .expect("persisted slices_lock.toml must parse cleanly");
    assert_eq!(reparsed_lock, exit_report.slices_lock);
    assert_eq!(reparsed_lock.entries.len(), 6);

    for slice_id in WORKSPACE_SLICE_IDS {
        let entry = reparsed_lock
            .get(slice_id)
            .unwrap_or_else(|| panic!("SlicesLock missing {slice_id}"));
        assert!(entry.enabled);
        assert_eq!(entry.sha256.len(), 64);
    }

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

    // Post-quit actions return clean typed errors rather than panicking.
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
}
