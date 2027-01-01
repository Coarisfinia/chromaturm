use super::*;
use crate::permissions::{Capability, SliceManifest};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

#[test]
fn resource_limits_match_architecture_section_7a_defaults() {
    let limits = SliceResourceLimits::default();
    assert_eq!(limits.fuel_per_tick, 10_000_000);
    assert_eq!(limits.epoch_timeout_ms, 4);
    assert_eq!(limits.max_memory_bytes, 64 * 1024 * 1024);
    assert_eq!(limits.max_memory_opt_in_bytes, 256 * 1024 * 1024);
    assert_eq!(limits.max_table_elements, 10_000);
    assert_eq!(limits.max_instances, 16);
    assert_eq!(limits.effective_memory_limit_bytes(), 64 * 1024 * 1024);

    // Opt-in memory is clamped to 256 MiB ceiling.
    let opted = limits.with_opt_in_memory(512 * 1024 * 1024);
    assert_eq!(opted.effective_memory_limit_bytes(), 256 * 1024 * 1024);

    // ResourceLimiter directly enforces memory, table, and instance bounds.
    let mut limiter = SliceResourceLimiter::new(limits);
    assert!(limiter.memory_growing(0, 64 * 1024 * 1024, None).unwrap());
    assert!(
        !limiter
            .memory_growing(64 * 1024 * 1024, 65 * 1024 * 1024, None)
            .unwrap()
    );
    assert_eq!(limiter.memory_denied_bytes(), Some(65 * 1024 * 1024));
    assert!(limiter.table_growing(0, 10_000, None).unwrap());
    assert!(!limiter.table_growing(10_000, 10_001, None).unwrap());
    assert_eq!(limiter.table_denied_elements(), Some(10_001));
    assert_eq!(limiter.instances(), 16);
}

#[test]
fn capability_scope_enforces_all_six_wasi_capabilities() {
    let mut approved = BTreeSet::new();
    approved.insert(Capability::FsIsolated);
    approved.insert(Capability::NetworkDomains(vec![
        "telemetry.local:443".into(),
    ]));
    approved.insert(Capability::FsRead("/srv/chromaturm/audio".into()));
    approved.insert(Capability::FsWrite("/srv/chromaturm/exports".into()));

    let scope = WasiCapabilityScope::from_approved(
        "slice-telemetry",
        PathBuf::from("/tmp/isolated/slice-telemetry"),
        &approved,
    );

    // 1. fs:isolated
    assert!(
        scope
            .resolve_isolated_path(Path::new("cache/state.bin"))
            .is_ok()
    );
    assert!(scope.resolve_isolated_path(Path::new("../escape")).is_err());
    assert!(
        scope
            .resolve_isolated_path(Path::new("/etc/passwd"))
            .is_err()
    );

    // 2 & 3. network:domains vs network:full
    assert!(scope.permits_domain("telemetry.local:443"));
    assert!(scope.check_network("telemetry.local:443").is_ok());
    assert!(!scope.permits_domain("evil.example:443"));
    assert!(scope.check_network("evil.example:443").is_err());

    // 4. fs:read
    assert!(
        scope
            .check_host_read(Path::new("/srv/chromaturm/audio/rain.ogg"))
            .is_ok()
    );
    assert!(
        scope
            .check_host_read(Path::new("/srv/chromaturm/audio/../secret"))
            .is_err()
    );
    assert!(scope.check_host_read(Path::new("/etc/shadow")).is_err());

    // 5. fs:write
    assert!(
        scope
            .check_host_write(Path::new("/srv/chromaturm/exports/shot.png"))
            .is_ok()
    );
    assert!(
        scope
            .check_host_write(Path::new("/srv/chromaturm/audio/overwrite.ogg"))
            .is_err()
    );

    // 6. host:privileged_events
    assert!(!scope.permits_privileged_events());
    assert!(scope.check_privileged_events().is_err());
}

#[test]
fn validate_manifest_request_rejects_unapproved_elevated_capabilities() {
    let manifest = SliceManifest {
        id: "slice-net".into(),
        version: "0.1.0".into(),
        description: String::new(),
        wasm_entry: Some("slice.wasm".into()),
        capabilities: vec![
            Capability::FsIsolated,
            Capability::NetworkFull,
            Capability::HostPrivilegedEvents,
        ],
        elements: Vec::new(),
        naming_pools: Default::default(),
        projection_only: false,
        text_assets: Default::default(),
    };

    let mut approved = BTreeSet::new();
    approved.insert(Capability::FsIsolated);

    let err = WasiCapabilityScope::validate_manifest_request(
        &manifest,
        PathBuf::from("/tmp/iso"),
        &approved,
    )
    .unwrap_err();
    assert_eq!(err.capability, "network:full");

    approved.insert(Capability::NetworkFull);
    approved.insert(Capability::HostPrivilegedEvents);
    let scope = WasiCapabilityScope::validate_manifest_request(
        &manifest,
        PathBuf::from("/tmp/iso"),
        &approved,
    )
    .unwrap();
    assert!(scope.permits_domain("any.example:443"));
    assert!(scope.check_privileged_events().is_ok());
}

#[test]
fn wasmtime_scaffold_validates_wasm_magic_and_reports_activation_instructions() {
    let host = WasmtimeHostScaffold::new();
    let manifest = SliceManifest {
        id: "slice-demo".into(),
        version: "0.1.0".into(),
        description: String::new(),
        wasm_entry: Some("slice.wasm".into()),
        capabilities: vec![Capability::FsIsolated],
        elements: Vec::new(),
        naming_pools: Default::default(),
        projection_only: false,
        text_assets: Default::default(),
    };

    // Invalid header rejected.
    assert!(matches!(
        host.compile_slice(&manifest, Some(b"not-wasm-bytes"), "abc"),
        Err(HostError::InvalidWasmBinary { .. })
    ));

    // Valid WASM header compiles cleanly, instantiation yields explicit online steps.
    let artifact = host
        .compile_slice(&manifest, Some(b"\0asm\x0d\x00\x01\x00"), "abc")
        .unwrap();
    let scope = WasiCapabilityScope::from_approved(
        "slice-demo",
        PathBuf::from("/tmp/iso/slice-demo"),
        &BTreeSet::new(),
    );
    let err = host.instantiate_slice(&artifact, scope).unwrap_err();
    assert!(matches!(
        err,
        HostError::RuntimeUnavailable {
            target: "wasm32-wasip3",
            ..
        }
    ));
}

#[test]
fn rejects_dot_and_empty_capability_roots_preventing_wildcard_host_fs_bypass() {
    let mut approved = BTreeSet::new();
    approved.insert(Capability::FsRead(".".into()));
    approved.insert(Capability::FsWrite("./.".into()));

    // Even if constructed directly via `from_approved` with empty or `.` roots,
    // arbitrary host paths like `/etc/shadow` must NEVER be permitted.
    let scope_dot = WasiCapabilityScope::from_approved("slice-dot", PathBuf::from("."), &approved);
    assert!(!scope_dot.permits_host_read(Path::new("/etc/shadow")));
    assert!(!scope_dot.permits_host_write(Path::new("/etc/shadow")));
    assert!(!scope_dot.permits_host_read(Path::new("relative/file.txt")));
    assert!(
        scope_dot
            .resolve_isolated_path(Path::new("cache.bin"))
            .is_err()
    );

    let scope_empty = WasiCapabilityScope::from_approved("slice-empty", PathBuf::new(), &approved);
    assert!(!scope_empty.permits_host_read(Path::new("/etc/shadow")));
    assert!(!scope_empty.permits_host_write(Path::new("/etc/shadow")));
    assert!(
        scope_empty
            .resolve_isolated_path(Path::new("cache.bin"))
            .is_err()
    );

    // `validate_manifest_request` explicitly rejects `.` in fs:read / fs:write and empty isolated_dir.
    let manifest_dot_read = SliceManifest {
        id: "slice-dot".into(),
        version: "0.1.0".into(),
        description: String::new(),
        wasm_entry: Some("slice.wasm".into()),
        capabilities: vec![Capability::FsRead(".".into())],
        elements: Vec::new(),
        naming_pools: Default::default(),
        projection_only: false,
        text_assets: Default::default(),
    };
    assert!(
        WasiCapabilityScope::validate_manifest_request(
            &manifest_dot_read,
            PathBuf::from("/tmp/iso/slice-dot"),
            &approved,
        )
        .is_err()
    );

    let manifest_dot_write = SliceManifest {
        capabilities: vec![Capability::FsWrite(".".into())],
        ..manifest_dot_read.clone()
    };
    assert!(
        WasiCapabilityScope::validate_manifest_request(
            &manifest_dot_write,
            PathBuf::from("/tmp/iso/slice-dot"),
            &approved,
        )
        .is_err()
    );

    let manifest_safe = SliceManifest {
        capabilities: vec![Capability::FsIsolated],
        ..manifest_dot_read
    };
    assert!(
        WasiCapabilityScope::validate_manifest_request(
            &manifest_safe,
            PathBuf::new(),
            &BTreeSet::new(),
        )
        .is_err()
    );
}

#[test]
fn linear_memory_sums_multiple_memories_and_rolls_back_failed_growth() {
    let mut limiter = SliceResourceLimiter::new(SliceResourceLimits::default());
    assert!(limiter.memory_growing(0, 65536, None).unwrap());
    assert!(limiter.memory_growing(0, 131072, None).unwrap());
    assert!(limiter.memory_growing(65536, 131072, None).unwrap());
    assert_eq!(limiter.current_memory_bytes(), 262144);
    limiter
        .memory_grow_failed(wasmtime::Error::msg("allocation failed"))
        .unwrap();
    assert_eq!(limiter.current_memory_bytes(), 196608);
    assert!(!limiter.memory_growing(65536, 131072, Some(65536)).unwrap());
    assert_eq!(limiter.current_memory_bytes(), 196608);
}
