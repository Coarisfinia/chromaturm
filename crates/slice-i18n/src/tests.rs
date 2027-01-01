use super::*;
use chromaturm_core::{Simulation, SliceManifest, StagedSliceOp};
use chromaturm_slice_sdk::{SliceContractCommand, wasi_protocol::MountedAssets};
use lib_i18n_contract::{LocalizedText as Text, SetActiveLocaleCmd};
use lib_ui_contract::UiTree;

#[test]
fn fallback_order_arguments_plurals_and_overrides() {
    let mut assets = MountedAssets::default();
    for (id, lang, raw) in [
        ("z", "en", "[messages]\nbase='final'"),
        ("a", "en", "[messages]\nbase='first'\nother='English'"),
        ("b", "fr", "[messages]\nother='français'"),
        (
            "c",
            "de",
            "fallback='fr'\n[messages]\norder='{door} öffnet {pawn}'\nitems='{count, plural, one {# Tür} other {# Türen}}'",
        ),
    ] {
        assets
            .0
            .insert((id.into(), format!("locales/{lang}.toml")), raw.into());
    }
    let catalog = state::Catalog::load(&assets);
    let resolve = |t| catalog.resolve("de", t);
    assert_eq!(
        resolve(Text::key("order").arg("pawn", "{door}").arg("door", "A")),
        "A öffnet {door}"
    );
    assert_eq!(resolve(Text::key("items").arg("count", 1)), "1 Tür");
    assert_eq!(resolve(Text::key("items").arg("count", 2)), "2 Türen");
    assert_eq!(resolve(Text::key("other")), "français");
    assert_eq!(resolve(Text::key("base")), "final");
    assert_eq!(resolve(Text::key("missing")), "missing");
    assert_eq!(resolve(Text::Literal("Tür".into())), "Tür");
}

#[test]
fn native_display_isolated_from_save_and_tracks_mounts() {
    let mut sim = Simulation::new(Default::default());
    let mut manifest = SliceManifest::parse_toml(include_str!("../manifest.toml")).unwrap();
    manifest.text_assets.insert(
        "locales/en.toml".into(),
        include_str!("../assets/locales/en.toml").into(),
    );
    let scope = chromaturm_core::WasiCapabilityScope::validate_manifest_request(
        &manifest,
        std::env::temp_dir(),
        &Default::default(),
    )
    .unwrap();
    sim.stage_queue().stage_swap(vec![StagedSliceOp::Mount {
        slice_id: SLICE_ID.into(),
        sha256: String::new(),
        scope,
        manifest: Some(Box::new(manifest)),
        slice: Box::<I18nSlice>::default(),
    }]);
    let mut pack =
        SliceManifest::parse_toml(include_str!("../../slice-locale-de/manifest.toml")).unwrap();
    pack.text_assets.insert(
        "locales/de.toml".into(),
        include_str!("../../slice-locale-de/assets/locales/de.toml").into(),
    );
    sim.stage_queue()
        .stage_swap(vec![StagedSliceOp::data_only(&pack, String::new())]);
    sim.sim_tick();
    sim.store_mut()
        .set(
            UI_TREE_KEY,
            &UiTree {
                top_bar_title: Text::key("language").wire(),
                ..Default::default()
            },
        )
        .unwrap();
    let before = sim.capture_save_snapshot().encode();
    let cmd = SetActiveLocaleCmd("de".into()).to_envelope();
    assert_eq!(
        sim.project(UI_TREE_KEY, Some(&cmd))
            .unwrap()
            .unwrap()
            .top_bar_title,
        "Sprache"
    );
    assert_eq!(before, sim.capture_save_snapshot().encode());
    sim.restore_save_bytes(&before).unwrap();
    assert_eq!(
        sim.project(UI_TREE_KEY, None)
            .unwrap()
            .unwrap()
            .top_bar_title,
        "Sprache"
    );
    sim.queue_unmount_slice(pack.id);
    sim.sim_tick();
    assert_eq!(
        sim.project(UI_TREE_KEY, None)
            .unwrap()
            .unwrap()
            .top_bar_title,
        "Language"
    );
    assert!(sim.capability_scope(SLICE_ID).is_some());
    assert!(sim.display_store().get(CATALOG_KEY).unwrap().is_some());
    sim.queue_unmount_slice(SLICE_ID);
    sim.sim_tick();
    assert!(sim.capability_scope(SLICE_ID).is_none());
    assert!(sim.display_store().get(CATALOG_KEY).unwrap().is_none());
}

#[test]
fn oversized_language_lists_and_names_preserve_decodable_tree() {
    use chromaturm_slice_sdk::SchemaTyped;
    use lib_ui_contract::{MAX_PANEL_NODES, MAX_TEXT_LEN};
    let mut assets = MountedAssets::default();
    for n in 0..=MAX_PANEL_NODES {
        assets.0.insert(
            ("pack".into(), format!("locales/lang{n}.toml")),
            "[messages]".into(),
        );
    }
    assets.0.insert(
        ("pack".into(), "locales/en.toml".into()),
        format!(
            "display_name='{}'\n[messages]",
            "ü".repeat(MAX_TEXT_LEN / 2)
        ),
    );
    let catalog = state::Catalog::load(&assets);
    assert_eq!(catalog.available["en"], "en");
    let summary = lib_i18n_contract::I18nCatalogSummary {
        available: catalog.available.clone(),
        active: "en".into(),
    };
    let mut tree = UiTree::default();
    ui::project(&mut tree, &catalog, &summary);
    assert_eq!(tree.panels[0].nodes.len(), MAX_PANEL_NODES);
    assert_eq!(UiTree::decode(&tree.encode()).unwrap(), tree);
}
