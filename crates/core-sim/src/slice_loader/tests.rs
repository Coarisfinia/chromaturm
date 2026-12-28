use super::*;
use crate::permissions::SliceChangeKind;
use crate::permissions::ToggleDefault;
use std::collections::BTreeMap;
use std::fs;
use std::sync::atomic::{AtomicU64, Ordering};

fn unique_temp_dir(label: &str) -> PathBuf {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "chromaturm_slice_loader_test_{}_{}_{}",
        std::process::id(),
        n,
        label
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn sha256_matches_nist_fips_180_4_test_vectors() {
    // Vector 1: empty string ""
    assert_eq!(
        sha256_hex(b""),
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );

    // Vector 2: "abc"
    assert_eq!(
        sha256_hex(b"abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );

    // Vector 3: 448-bit message (exercises block padding boundary at 56 bytes)
    assert_eq!(
        sha256_hex(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
        "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
    );

    // Vector 4: 896-bit message (two blocks)
    assert_eq!(
        sha256_hex(
            b"abcdefghbcdefghicdefghijdefghijkefghijklfghijklmghijklmnhijklmnoijklmnopjklmnopqklmnopqrlmnopqrsmnopqrstnopqrstu"
        ),
        "cf5b16a778af8380036ce59e7b0492370b249b11e8f07a51afac45037afee9d1"
    );

    // Vector 5: 1,000,000 repetitions of 'a' (streaming multi-chunk update)
    let mut hasher = Sha256::new();
    let chunk = [b'a'; 1000];
    for _ in 0..1000 {
        hasher.update(&chunk);
    }
    assert_eq!(
        hasher.finalize_hex(),
        "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0"
    );
}

#[test]
fn discovers_wasm_and_data_only_slices_and_diffs_against_lockfile() {
    let root = unique_temp_dir("discover_and_diff");
    let slices_dir = root.join("slices");
    let lock_path = root.join("slices_lock.toml");

    // 1. WASM slice (safe, zero extra permissions)
    let wasm_slice = slices_dir.join("slice-neon-rain");
    fs::create_dir_all(&wasm_slice).unwrap();
    fs::write(
        wasm_slice.join("manifest.toml"),
        r#"
id = "slice-neon-rain"
version = "0.1.0"
description = "Acid rain weather slice"
wasm = "slice.wasm"
capabilities = ["fs:isolated"]
"#,
    )
    .unwrap();
    let wasm_v1 = b"\0asm\x01\0\0\0v1-bytes";
    fs::write(wasm_slice.join("slice.wasm"), wasm_v1).unwrap();

    // 2. Data-only slice (manifest + assets, no slice.wasm)
    let data_slice = slices_dir.join("slice-ramen-pack");
    fs::create_dir_all(data_slice.join("assets/props")).unwrap();
    fs::write(
        data_slice.join("manifest.toml"),
        r#"
id = "slice-ramen-pack"
version = "1.0.0"
description = "Cyberpunk ramen stall assets"
capabilities = ["fs:isolated"]

[[elements]]
id = "slice_ramen_pack:ramen_stool"
tags = ["seat_1x1"]
fallbacks = ["tag:seat_1x1", "core:prop_static"]
"#,
    )
    .unwrap();
    fs::write(data_slice.join("assets/props/stool.ron"), "(seat: true)").unwrap();

    // Initial scan against non-existent lockfile -> both are NewZeroExtraPermissions (ON).
    let (lock0, diff0) = scan_and_diff_slices(&slices_dir, &lock_path).unwrap();
    assert!(lock0.entries.is_empty());
    assert!(diff0.has_changes());
    assert_eq!(diff0.assessments.len(), 2);

    let rain0 = diff0.get("slice-neon-rain").unwrap();
    assert_eq!(rain0.discovered.as_ref().unwrap().kind, SliceKind::Wasm);
    assert_eq!(
        rain0.discovered.as_ref().unwrap().sha256,
        sha256_hex(wasm_v1)
    );
    assert_eq!(
        rain0.risk.change_kind,
        SliceChangeKind::NewZeroExtraPermissions
    );
    assert_eq!(rain0.risk.toggle_default, ToggleDefault::On);

    let ramen0 = diff0.get("slice-ramen-pack").unwrap();
    assert_eq!(
        ramen0.discovered.as_ref().unwrap().kind,
        SliceKind::DataOnly
    );
    assert_eq!(ramen0.discovered.as_ref().unwrap().asset_files.len(), 1);
    assert_eq!(ramen0.risk.toggle_default, ToggleDefault::On);

    // Save approved lockfile to disk and verify round-trip -> Unchanged.
    let lock1 = diff0.build_updated_lock(&BTreeMap::new());
    save_slices_lock(&lock_path, &lock1).unwrap();
    let (reloaded, diff1) = scan_and_diff_slices(&slices_dir, &lock_path).unwrap();
    assert_eq!(reloaded, lock1);
    assert!(!diff1.has_changes());

    // Mutate WASM binary (same permissions), remove data-only slice, add elevated slice.
    fs::write(wasm_slice.join("slice.wasm"), b"\0asm\x01\0\0\0v2-bytes").unwrap();
    fs::remove_dir_all(&data_slice).unwrap();

    let elevated_slice = slices_dir.join("slice-telemetry");
    fs::create_dir_all(&elevated_slice).unwrap();
    fs::write(
        elevated_slice.join("manifest.toml"),
        r#"
id = "slice-telemetry"
version = "0.2.0"
wasm = "slice.wasm"
capabilities = ["fs:isolated", "network:domains(metrics.local:443)"]
"#,
    )
    .unwrap();
    fs::write(
        elevated_slice.join("slice.wasm"),
        b"\0asm\x01\0\0\0telemetry",
    )
    .unwrap();

    let (_, diff2) = scan_and_diff_slices(&slices_dir, &lock_path).unwrap();
    assert!(diff2.has_changes());
    assert_eq!(
        diff2.get("slice-neon-rain").unwrap().risk.change_kind,
        SliceChangeKind::UpdatedIdenticalPermissions
    );
    assert_eq!(
        diff2.get("slice-neon-rain").unwrap().risk.toggle_default,
        ToggleDefault::PreservePrior(true)
    );
    assert_eq!(
        diff2.get("slice-ramen-pack").unwrap().risk.change_kind,
        SliceChangeKind::Removed
    );
    assert_eq!(
        diff2.get("slice-telemetry").unwrap().risk.change_kind,
        SliceChangeKind::NewWithElevatedCapabilities
    );
    assert_eq!(
        diff2.get("slice-telemetry").unwrap().risk.toggle_default,
        ToggleDefault::Off
    );

    let _ = fs::remove_dir_all(&root);
}
