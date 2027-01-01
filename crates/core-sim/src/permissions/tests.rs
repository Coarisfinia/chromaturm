use super::*;
use std::collections::BTreeSet;

fn sample_manifest(caps: Vec<Capability>) -> SliceManifest {
    SliceManifest {
        id: "slice-weather".into(),
        version: "0.1.0".into(),
        description: "Acid rain".into(),
        wasm_entry: Some("slice.wasm".into()),
        capabilities: caps,
        elements: Vec::new(),
        naming_pools: Default::default(),
        projection_only: false,
        text_assets: Default::default(),
    }
}

#[test]
fn risk_tiered_defaults_match_section_7_matrix() {
    // 1. New, zero extra permissions -> ON
    let m_safe = sample_manifest(vec![Capability::FsIsolated]);
    let a1 = assess_slice_change(&m_safe, "sha_v1", None);
    assert_eq!(a1.toggle_default, ToggleDefault::On);
    assert!(a1.toggle_default.initial_checked());

    // 2. Updated binary, identical permissions -> PreservePrior
    let prior_enabled = LockedSliceEntry {
        id: "slice-weather".into(),
        version: "0.1.0".into(),
        sha256: "sha_v1".into(),
        enabled: true,
        approved_capabilities: BTreeSet::new(),
    };
    let a2 = assess_slice_change(&m_safe, "sha_v2", Some(&prior_enabled));
    assert_eq!(a2.toggle_default, ToggleDefault::PreservePrior(true));
    assert_eq!(a2.badge, Some("Updated (no new permissions)"));

    // 3a. New with elevated capabilities -> OFF
    let m_net = sample_manifest(vec![Capability::NetworkDomains(vec![
        "api.chromaturm.example:443".into(),
    ])]);
    let a3 = assess_slice_change(&m_net, "sha_v1", None);
    assert_eq!(a3.toggle_default, ToggleDefault::Off);
    assert!(!a3.toggle_default.initial_checked());
    assert_eq!(a3.permission_diff.added.len(), 1);

    // 3b. Updated with newly added elevated capability -> OFF
    let a4 = assess_slice_change(&m_net, "sha_v2", Some(&prior_enabled));
    assert_eq!(a4.toggle_default, ToggleDefault::Off);
    assert_eq!(
        a4.change_kind,
        SliceChangeKind::UpdatedWithElevatedCapabilities
    );
    assert_eq!(a4.permission_diff.added.len(), 1);
}

#[test]
fn slices_lock_toml_roundtrip() {
    let mut lock = SlicesLock::new();
    let mut caps = BTreeSet::new();
    caps.insert(Capability::FsIsolated);
    caps.insert(Capability::NetworkDomains(vec!["cdn.local:443".into()]));

    lock.upsert(LockedSliceEntry {
        id: "slice-needs".into(),
        version: "0.1.0".into(),
        sha256: "deadbeef".into(),
        enabled: true,
        approved_capabilities: caps,
    });

    let encoded = lock.to_toml_string();
    let decoded = SlicesLock::parse_toml(&encoded).expect("valid slices_lock.toml");
    assert_eq!(decoded, lock);
}

#[test]
fn manifest_rejects_unsafe_or_path_traversal_slice_ids() {
    for bad_id in ["", "/", ".", "..", "../escape", "a/b", r"a\b", "bad id"] {
        let toml = format!("id = \"{bad_id}\"\nversion = \"0.1.0\"\n");
        let err = SliceManifest::parse_toml(&toml).unwrap_err();
        assert!(
            err.contains("invalid slice id"),
            "expected invalid slice id error for '{bad_id}', got: {err}"
        );
    }

    let valid = SliceManifest::parse_toml("id = \"slice_ok-01\"\nversion = \"0.1.0\"\n");
    assert!(valid.is_ok());
}
