use super::*;
use crate::ui::UiClick;

#[test]
fn rejects_invalid_screen_transitions_and_bad_inputs() {
    let mut session = ShellAppSession::launch(ShellSessionConfig::default(), SliceCatalog::new());
    assert_eq!(session.screen(), AppScreen::Title);

    assert!(matches!(
        session.click(UiClick::ConfirmSliceModal),
        Err(SessionError::InvalidScreen {
            expected: AppScreen::SliceChangesModal,
            actual: AppScreen::Title,
            ..
        })
    ));
    assert!(matches!(
        session.click(UiClick::SetCutawayFloor(4)),
        Err(SessionError::InvalidScreen {
            expected: AppScreen::InGameHud,
            actual: AppScreen::Title,
            ..
        })
    ));

    session.click(UiClick::Quit).unwrap();
    assert_eq!(session.screen(), AppScreen::Exited);
    assert_eq!(
        session.click(UiClick::Quit),
        Err(SessionError::AlreadyExited)
    );
}

#[test]
fn toggle_perf_analyzer_and_render_perf_flow_into_hud_snapshot() {
    let mut session = ShellAppSession::launch(ShellSessionConfig::default(), SliceCatalog::new());
    session.click(UiClick::StartNewEnclave).unwrap();
    session.click(UiClick::ConfirmSliceModal).unwrap();

    assert!(!session.perf_analyzer_visible());
    assert!(!session.hud_snapshot().perf_analyzer.visible);

    let on = session.click(UiClick::TogglePerfAnalyzer).unwrap();
    assert_eq!(on, ClickOutcome::PerfAnalyzerToggled { visible: true });
    assert!(session.perf_analyzer_visible());

    session.record_remesh_us(720, 2);
    session.record_frame_stats(FrameStats {
        triangles_submitted: 1_234,
        dynamic_entities: 12,
        active_lights: 8,
        remesh_us: 720,
        render_us: 2_400,
        ..FrameStats::default()
    });

    let hud = session.hud_snapshot();
    assert!(hud.perf_analyzer.visible);
    assert_eq!(hud.perf_analyzer.render_perf.last_remesh_us, 720);
    assert_eq!(hud.perf_analyzer.render_perf.last_render_us, 2_400);
    assert_eq!(hud.perf_analyzer.render_perf.total_chunks_remeshed, 2);
    assert_eq!(
        hud.perf_analyzer.render_perf.last_triangles_submitted,
        1_234
    );

    let off = session.click(UiClick::TogglePerfAnalyzer).unwrap();
    assert_eq!(off, ClickOutcome::PerfAnalyzerToggled { visible: false });
    assert!(!session.hud_snapshot().perf_analyzer.visible);
}
