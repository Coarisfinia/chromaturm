use super::*;
use chromaturm_core::VoxelPos;
use chromaturm_shell::{
    app_session::{ShellAppSession, ShellSessionConfig},
    ui::UiClick,
};

#[test]
fn packaged_roots_must_exist_and_contain_valid_components() {
    let dir = env::temp_dir().join(format!("chromaturm-empty-{}", std::process::id()));
    assert!(
        packaged(&dir)
            .unwrap_err()
            .to_string()
            .contains("CHROMATURM_SLICES")
    );
    fs::create_dir_all(dir.join("invalid")).unwrap();
    assert!(
        packaged(&dir)
            .unwrap_err()
            .to_string()
            .contains("no manifests")
    );
    fs::write(dir.join("invalid/manifest.toml"), "malformed").unwrap();
    assert!(
        packaged(&dir)
            .unwrap_err()
            .to_string()
            .contains("manifest.toml")
    );
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn workspace_and_packaged_setup_end_before_first_player_tick() {
    let workspace = packages()
        .unwrap()
        .into_iter()
        .find(|p| p.manifest.id == "slice-voxel-build")
        .unwrap();
    let dir = env::temp_dir().join(format!("chromaturm-staged-{}", std::process::id()));
    let provider = dir.join("build");
    fs::create_dir_all(&provider).unwrap();
    fs::copy(&workspace.manifest_path, provider.join("manifest.toml")).unwrap();
    fs::copy(
        workspace.wasm_path.as_ref().unwrap(),
        provider.join("slice.wasm"),
    )
    .unwrap();
    for candidates in [vec![workspace], packaged(&dir).unwrap()] {
        // One fuel unit cannot even complete Describe. A successful mount followed
        // by a denied placement proves the transition on the first player tick.
        for (fuel, placed) in [(1, 0), (10_000_000, 1)] {
            let limits = SliceResourceLimits::default()
                .with_epoch_timeout_ms(200)
                .with_fuel_per_tick(fuel);
            let host = WasmtimeSliceHost::with_limits(limits).unwrap();
            let catalog = assemble(candidates.clone(), "enclave", false, host).unwrap();
            let count = catalog.materials.len();
            let mut session = ShellAppSession::launch(ShellSessionConfig::default(), catalog);
            session.click(UiClick::StartNewEnclave).unwrap();
            session.click(UiClick::ConfirmSliceModal).unwrap();
            assert!(session.catalog().setup_guard.is_none());
            assert!(session.material_palette().len() > count);
            session
                .click(UiClick::BuildVoxel {
                    pos: VoxelPos::new(1, 0, 1),
                    material: 3,
                })
                .unwrap();
            session
                .click(UiClick::StepFrames {
                    frames: 1,
                    dt_seconds: 0.05,
                })
                .unwrap();
            assert_eq!(session.render_consumer().solid_voxel_count(), placed);
        }
    }
    fs::remove_dir_all(dir).unwrap();
}
