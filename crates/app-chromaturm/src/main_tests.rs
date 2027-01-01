use super::*;

fn parse(raw: &[&str]) -> Result<CliOptions, String> {
    parse_cli_args_from(raw.iter().map(|s| (*s).to_string()))
}

#[test]
fn cli_defaults_to_software_and_parses_wgpu_and_windowed_flags() {
    let default_opts = parse(&[]).expect("empty args valid");
    assert_eq!(default_opts.backend, BackendChoice::Software);
    assert!(!default_opts.windowed);
    assert_eq!(default_opts.window.auto_close_frames, Some(1));

    let wgpu_opts = parse(&[
        "--backend",
        "wgpu",
        "--acid-rain",
        "--stress-200",
        "--camera",
        "closeup",
        "--cutaway-y",
        "4",
        "--auto-close-frames",
        "3",
    ])
    .expect("wgpu args valid");
    assert_eq!(wgpu_opts.backend, BackendChoice::Wgpu);
    assert!(wgpu_opts.acid_rain);
    assert!(wgpu_opts.stress_200);
    assert_eq!(wgpu_opts.camera_preset, CameraPreset::Closeup);
    assert_eq!(wgpu_opts.cutaway_y, 4);
    assert_eq!(wgpu_opts.window.auto_close_frames, Some(3));

    let windowed_opts = parse(&["--windowed", "--auto-close-frames", "2"])
        .expect("windowed defaults to wgpu backend");
    assert!(windowed_opts.windowed);
    assert_eq!(windowed_opts.backend, BackendChoice::Wgpu);

    assert!(
        parse(&["--backend", "software", "--windowed"]).is_err(),
        "--windowed must reject --backend software"
    );
    assert!(parse(&["--backend", "bogus"]).is_err());

    let tower_opts = parse(&["--tower-25d", "--acid-rain"]).expect("tower-25d defaults valid");
    assert!(tower_opts.tower_25d);
    assert!(tower_opts.acid_rain);
    assert_eq!(tower_opts.camera_preset, CameraPreset::SideMacro);
    assert_eq!(tower_opts.cutaway_y, 24);

    let room_opts = parse(&["--tower-25d", "--camera", "side-room", "--pseudo-l10n"])
        .expect("tower-25d side-room pseudo-l10n valid");
    assert_eq!(room_opts.camera_preset, CameraPreset::SideRoom);
    assert!(room_opts.window.pseudo_l10n);
}

#[test]
fn city_defaults_to_headless_wgpu_and_rejects_mixed_scenarios() {
    let opts = parse(&["--stress-city"]).unwrap();
    assert!(opts.stress_city && !opts.windowed);
    assert!(parse(&["--stress-city", "--cutaway-y", "-1"]).is_err());
    assert_eq!(opts.backend, BackendChoice::Wgpu);
    for other in ["--stress-200", "--tower-25d", "--windowed", "--acid-rain"] {
        assert!(parse(&["--stress-city", other]).is_err());
    }
    assert_eq!(
        parse(&["--stress-city", "--backend", "software"])
            .unwrap()
            .backend,
        BackendChoice::Software
    );
}
