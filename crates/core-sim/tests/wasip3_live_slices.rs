//! Live WASI 0.3 (`wasm32-wasip3`) + Wasmtime 52+ Headless Integration Tests
//! (Architecture Sections 6 & 7.A).
//!
//! Proves end-to-end execution of real compiled `.wasm` components from disk
//! through `discover_slices`, FIPS 180-4 SHA-256 verification, `WasmtimeSliceHost`
//! Cranelift JIT compilation, scoped `WasiCtx` sandboxing, and `Simulation::sim_tick()`:
//! 1. Real `wasm32-wasip3` slices (`slice-voxel-build` + `slice-faulty-vending`)
//!    execute `on_tick`, `save`, and `load` across the Wasmtime boundary, emitting
//!    typed `CoreCommand`s and updating Tier 3 `TypedStore`.
//! 2. An infinite-loop WAT/WASM component traps cleanly with `WasmHostError::FuelExhausted`
//!    in <50 ms without hanging the host.
//! 3. A memory-bomb WAT/WASM component attempting linear memory growth beyond
//!    `SliceResourceLimits::max_memory_bytes` (`64 MiB`) is cleanly denied by
//!    `SliceResourceLimiter` with `WasmHostError::MemoryLimitExceeded`.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use chromaturm_core::sdk::{ContractCommandEnvelope, ContractEventEnvelope, fnv1a_64_str};
use chromaturm_core::{
    Capability, CoreCommand, CoreEvent, DEFAULT_FUEL_PER_TICK, DEFAULT_MAX_MEMORY_BYTES,
    DispenseItemCmd, EmptyWorldQuery, ExpressionId, InMemoryTypedStore, Simulation,
    SimulationConfig, SliceKind, SliceManifest, SliceResourceLimits, SliceRuntimeHost,
    SpawnEntityCmd, Transform, TypedKey, TypedStore, VoxelPos, WasiCapabilityScope, WasmHostError,
    WasmtimeSliceHost, discover_slices, prepare_discovered_slice_op, save_slices_lock,
    scan_and_diff_slices, sha256_file,
};

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("core-sim lives at <workspace>/crates/core-sim")
        .to_path_buf()
}

fn temp_test_dir(label: &str) -> PathBuf {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "chromaturm_wasip3_live_{}_{}_{}",
        std::process::id(),
        n,
        label
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create temp test dir");
    dir
}

/// Ensures real `wasm32-wasip3` release binaries exist for `slice-voxel-build` and
/// `slice-faulty-vending` (building them offline at most once per test process).
fn ensure_real_wasip3_slices_built() -> PathBuf {
    static BUILT_DIR: OnceLock<PathBuf> = OnceLock::new();
    BUILT_DIR
        .get_or_init(|| {
            let root = workspace_root();
            let target_dir = std::env::var_os("CARGO_TARGET_DIR")
                .map(PathBuf::from)
                .unwrap_or_else(|| root.join("target"));
            let out_dir = target_dir.join("wasm32-wasip3/release");
            let targets = [
                ("slice-voxel-build", "slice_voxel_build"),
                ("slice-faulty-vending", "slice_faulty_vending"),
            ];
            for (pkg, bin) in targets {
                let wasm = out_dir.join(format!("{bin}.wasm"));
                // Always run incremental `cargo build --offline` so tests never execute stale `.wasm` binaries.
                let status = Command::new("cargo")
                    .arg("build")
                    .arg("--manifest-path")
                    .arg(root.join("Cargo.toml"))
                    .arg("--package")
                    .arg(pkg)
                    .arg("--bin")
                    .arg(bin)
                    .arg("--target")
                    .arg("wasm32-wasip3")
                    .arg("--release")
                    .arg("--offline")
                    .status()
                    .unwrap_or_else(|err| {
                        panic!("failed to spawn cargo build for {pkg} ({bin}): {err}")
                    });
                assert!(
                    status.success(),
                    "cargo build --package {pkg} --bin {bin} --target wasm32-wasip3 --release --offline failed"
                );
                assert!(
                    wasm.is_file(),
                    "expected compiled WASI 0.3 component at {}",
                    wasm.display()
                );
            }
            out_dir
        })
        .clone()
}

fn stage_real_slice(
    wasm_dir: &Path,
    crate_dir: &str,
    bin_name: &str,
    slices_root: &Path,
) -> PathBuf {
    let root = workspace_root();
    let dst_dir = slices_root.join(crate_dir);
    fs::create_dir_all(&dst_dir).expect("create staged slice dir");
    fs::copy(
        root.join("crates").join(crate_dir).join("manifest.toml"),
        dst_dir.join("manifest.toml"),
    )
    .expect("copy manifest.toml");
    let dst_wasm = dst_dir.join("slice.wasm");
    fs::copy(wasm_dir.join(format!("{bin_name}.wasm")), &dst_wasm).expect("copy slice.wasm");
    dst_wasm
}

/// Encodes a Tier 4 `DesignateBuild` command envelope matching `slice-voxel-build`
/// without importing the `slice-voxel-build` crate (enforcing hard dependency boundaries).
fn encode_designate_build_envelope(pos: VoxelPos, material: u16) -> ContractCommandEnvelope {
    const IFACE: &str = "chromaturm:voxel-build/designate@0.1.0";
    const HASH: u64 = fnv1a_64_str(
        "chromaturm:voxel-build/designate@0.1.0|DesignateBuild(x:i32,y:i32,z:i32,mat:u16)",
    );
    let mut payload = Vec::with_capacity(14);
    payload.extend_from_slice(&pos.x.to_le_bytes());
    payload.extend_from_slice(&pos.y.to_le_bytes());
    payload.extend_from_slice(&pos.z.to_le_bytes());
    payload.extend_from_slice(&material.to_le_bytes());
    ContractCommandEnvelope::new(IFACE, HASH, payload)
}

#[test]
fn live_wasip3_slices_discover_verify_compile_and_execute_on_tick_save_load() {
    let wasm_dir = ensure_real_wasip3_slices_built();
    let work_dir = temp_test_dir("live_slices");
    let slices_dir = work_dir.join("slices");
    let lock_path = work_dir.join("slices_lock.toml");
    let isolated_root = work_dir.join("isolated");

    let build_wasm_path = stage_real_slice(
        &wasm_dir,
        "slice-voxel-build",
        "slice_voxel_build",
        &slices_dir,
    );
    let vending_wasm_path = stage_real_slice(
        &wasm_dir,
        "slice-faulty-vending",
        "slice_faulty_vending",
        &slices_dir,
    );

    // 1. Discover slices from disk and verify real SHA-256 digests.
    let discovered = discover_slices(&slices_dir).expect("discover slices");
    assert_eq!(discovered.len(), 2);
    for slice in &discovered {
        assert_eq!(slice.kind, SliceKind::Wasm);
        let expected_sha = sha256_file(slice.wasm_path.as_ref().unwrap()).unwrap();
        assert_eq!(slice.sha256, expected_sha);
    }
    assert!(fs::metadata(&build_wasm_path).unwrap().len() > 1024);
    assert!(fs::metadata(&vending_wasm_path).unwrap().len() > 1024);

    // Approve via risk-tiered diff and persist slices_lock.toml.
    let (_prior_lock, diff) = scan_and_diff_slices(&slices_dir, &lock_path).unwrap();
    let lock = diff.build_updated_lock(&BTreeMap::new());
    save_slices_lock(&lock_path, &lock).unwrap();

    // 2. Compile & instantiate both real wasm32-wasip3 components via WasmtimeSliceHost.
    // Give generous epoch headroom under parallel cargo test CPU contention while keeping
    // the Section 7.A 10_000_000 fuel and 64 MiB linear memory caps strictly enforced.
    let limits = SliceResourceLimits::default().with_epoch_timeout_ms(200);
    let mut host = WasmtimeSliceHost::with_limits(limits).expect("init WasmtimeSliceHost");
    assert_eq!(host.backend_name(), "wasmtime-wasip3-cranelift");

    let mut sim = Simulation::new(SimulationConfig::default());
    let stage_queue = sim.stage_queue();
    for disc in &discovered {
        let lock_entry = lock.get(&disc.manifest.id).expect("lock entry");
        let op = prepare_discovered_slice_op(disc, lock_entry, &isolated_root, &host)
            .expect("compile & instantiate real wasm32-wasip3 slice");
        stage_queue.stage_swap(vec![op]);
    }

    // Tick 0: Atomic tick-barrier mount of both WASI 0.3 slices + spawn pawn & kiosk.
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "slice_faulty_vending:synth_noodle_vender".into(),
        transform: Transform::from_xyz(3.0, 1.0, 2.0),
        mesh: None,
    }));
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "core:actor_pawn".into(),
        transform: Transform::from_xyz(4.0, 1.0, 2.0),
        mesh: None,
    }));
    let _delta0 = sim.sim_tick();
    let perf = sim.perf_snapshot();
    let fuel = |id| {
        perf.slices
            .iter()
            .find(|s| s.slice_id == id)
            .unwrap()
            .fuel_used
    };
    assert_eq!(fuel("slice-faulty-vending"), 0);
    assert!(fuel("slice-voxel-build") > 0);
    assert_eq!(
        sim.active_slice_ids(),
        vec!["slice-faulty-vending", "slice-voxel-build"]
    );
    // Verify isolated sandbox directories were preopened on disk.
    assert!(isolated_root.join("slice-voxel-build").is_dir());
    assert!(isolated_root.join("slice-faulty-vending").is_dir());

    // 3. Dispatch Tier 4 DesignateBuild contract to real WASI 0.3 `slice-voxel-build`.
    let target_pos = VoxelPos::new(4, 2, 7);
    let cyan_mat: u16 = 3;
    sim.enqueue_command(CoreCommand::DispatchContract(
        encode_designate_build_envelope(target_pos, cyan_mat),
    ));
    let delta1 = sim.sim_tick();
    assert_eq!(
        sim.voxels().get(target_pos),
        cyan_mat,
        "real wasm32-wasip3 slice-voxel-build must emit CoreCommand::SetVoxel across Wasmtime boundary"
    );
    assert!(
        !delta1.dirty_chunks.is_empty(),
        "voxel placement from WASM slice must emit dirty chunk snapshot in RenderDelta"
    );

    // Tick 2: Verify VoxelChanged reactive update wrote BUILT_VOXEL_COUNT_KEY via mid-tick TypedStore RPC.
    let built_key: TypedKey<u64> = TypedKey::new("slice_voxel_build", 1);
    assert_eq!(sim.store().get(built_key).unwrap(), Some(1));

    // 4. Trigger real WASI 0.3 `slice-faulty-vending` via ItemDispensed until deterministic 10% roll fires.
    let entities: Vec<_> = sim.entities().iter().map(|e| e.id).collect();
    assert_eq!(entities.len(), 2);
    let kiosk = entities[0];
    let pawn = entities[1];

    let mut triggered_spark = false;
    let mut triggered_annoyed = false;
    for _attempt in 0..40 {
        sim.enqueue_command(CoreCommand::DispenseItem(DispenseItemCmd {
            dispenser: kiosk,
            recipient: pawn,
            item_element_id: "slice_faulty_vending:synth_noodles".into(),
        }));
        let delta = sim.sim_tick();
        if !delta.spark_effects.is_empty() {
            triggered_spark = true;
        }
        if delta
            .expression_updates
            .iter()
            .any(|e| e.entity == pawn && e.expression == ExpressionId::Annoyed)
        {
            triggered_annoyed = true;
        }
        if triggered_spark && triggered_annoyed {
            break;
        }
    }
    assert!(
        triggered_spark,
        "real wasm32-wasip3 slice-faulty-vending must emit CoreCommand::EmitSpark on malfunction"
    );
    assert!(
        triggered_annoyed,
        "real wasm32-wasip3 slice-faulty-vending must emit CoreCommand::SetExpression(Annoyed)"
    );
    let malfunctions_key: TypedKey<u64> = TypedKey::new("slice_faulty_vending", 1);
    assert!(
        sim.store().get(malfunctions_key).unwrap().unwrap_or(0) >= 1,
        "real wasm32-wasip3 slice-faulty-vending must persist malfunction count via TypedStore RPC"
    );

    // 5. Verify direct save() / load() round-trip through Wasmtime on a live WasmtimeSlice.
    let voxel_disc = discovered
        .iter()
        .find(|d| d.manifest.id == "slice-voxel-build")
        .unwrap();
    let wasm_bytes = fs::read(voxel_disc.wasm_path.as_ref().unwrap()).unwrap();
    let artifact = host
        .compile_slice(&voxel_disc.manifest, Some(&wasm_bytes), &voxel_disc.sha256)
        .unwrap();
    let scope = WasiCapabilityScope::from_approved(
        "slice-voxel-build",
        isolated_root.join("slice-voxel-build-save-test"),
        &BTreeSet::from([Capability::FsIsolated]),
    );
    let mut wasm_slice = host
        .instantiate_wasm_slice(&artifact, scope.clone())
        .unwrap();
    let snap = chromaturm_core::Slice::save(&wasm_slice).expect("guest save() via Wasmtime");
    assert_eq!(snap.schema_version, 2);
    chromaturm_core::Slice::load(&mut wasm_slice, snap).expect("guest load() via Wasmtime");
    // A snapshot omits the transient placement budget. Recreating the guest for
    // every bus pass would place six voxels in tick 1 instead of the allowed four.
    let mut store = InMemoryTypedStore::new();
    let mut scoped = store.scoped("slice-voxel-build");
    for (tick, positions, expected) in [(1, 0..3, 3), (1, 3..6, 1), (2, 0..0, 2)] {
        let events: Vec<_> = positions
            .map(|x| {
                CoreEvent::ContractCommand(encode_designate_build_envelope(
                    VoxelPos::new(x, 1, 2),
                    3,
                ))
            })
            .collect();
        let output = wasm_slice
            .invoke_tick_checked(tick, &events, &EmptyWorldQuery, &mut scoped)
            .unwrap();
        assert_eq!(output.commands.len(), expected);
    }
    assert!(
        wasm_slice.total_fuel_consumed() > 0,
        "real WASI 0.3 execution must consume measurable Wasmtime fuel"
    );

    // Calibrate against identical calls from fresh instances so the test stays
    // independent of guest compiler codegen and the cost of Describe.
    let events = vec![CoreEvent::TickStarted(42); 250];
    let mut reference = host
        .instantiate_wasm_slice(&artifact, scope.clone())
        .unwrap();
    let mut fuel = Vec::new();
    for _ in 0..2 {
        reference
            .invoke_tick_checked(42, &events, &EmptyWorldQuery, &mut scoped)
            .unwrap();
        fuel.push(reference.last_fuel_consumed());
    }
    let ceiling = fuel[0].max(fuel[1]) + fuel[0].min(fuel[1]) / 3;
    assert!(fuel.iter().all(|n| *n < ceiling));
    let setup = host.begin_setup(limits);
    let mut limited = host
        .instantiate_wasm_slice_with_limits(&artifact, scope, limits.with_fuel_per_tick(ceiling))
        .unwrap();
    drop(setup);
    limited
        .invoke_tick_checked(42, &events, &EmptyWorldQuery, &mut scoped)
        .unwrap();
    let pass = limited.invoke_tick_checked(42, &events, &EmptyWorldQuery, &mut scoped);
    assert!(
        matches!(pass, Err(WasmHostError::FuelExhausted { .. })),
        "measured {fuel:?}, ceiling {ceiling}, got {pass:?}"
    );
    let _ = fs::remove_dir_all(&work_dir);
}

#[test]
fn infinite_loop_wasm_component_traps_cleanly_with_fuel_exhausted_under_50ms() {
    let work_dir = temp_test_dir("fuel_exhausted");
    let slices_dir = work_dir.join("slices");
    let slice_dir = slices_dir.join("slice-infinite-loop");
    fs::create_dir_all(&slice_dir).unwrap();

    fs::write(
        slice_dir.join("manifest.toml"),
        r#"
id = "slice-infinite-loop"
version = "0.1.0"
description = "Rogue infinite-loop component for fuel guardrail verification"
wasm = "slice.wasm"
capabilities = ["fs:isolated"]
"#,
    )
    .unwrap();

    // Minimal WebAssembly Component whose exported `run` loops forever.
    let wat_src = r#"
        (component
            (core module $m
                (func (export "spin")
                    (local $i i32)
                    (loop $again
                        (local.set $i (i32.add (local.get $i) (i32.const 1)))
                        (br $again)
                    )
                )
            )
            (core instance $inst (instantiate $m))
            (func (export "run") (canon lift (core func $inst "spin")))
        )
    "#;
    let wasm_bytes = wat::parse_str(wat_src).expect("assemble infinite-loop WAT component");
    fs::write(slice_dir.join("slice.wasm"), &wasm_bytes).unwrap();

    let discovered = discover_slices(&slices_dir).unwrap();
    assert_eq!(discovered.len(), 1);
    let disc = &discovered[0];
    assert_eq!(disc.kind, SliceKind::Wasm);

    // Use Section 7.A default 10_000_000 fuel budget with wide epoch so fuel trips deterministically.
    let limits = SliceResourceLimits::default().with_epoch_timeout_ms(500);
    let host = WasmtimeSliceHost::with_limits(limits).unwrap();
    let artifact = host
        .compile_slice(&disc.manifest, Some(&wasm_bytes), &disc.sha256)
        .unwrap();
    let scope = WasiCapabilityScope::from_approved(
        "slice-infinite-loop",
        work_dir.join("isolated/slice-infinite-loop"),
        &BTreeSet::from([Capability::FsIsolated]),
    );

    let start = Instant::now();
    let err = host
        .execute_component_export(&artifact, &scope, "run", limits)
        .expect_err("infinite loop component MUST trap on fuel exhaustion");
    let elapsed = start.elapsed();

    assert_eq!(
        err,
        WasmHostError::FuelExhausted {
            slice_id: "slice-infinite-loop".into(),
            fuel_limit: DEFAULT_FUEL_PER_TICK,
        }
    );
    assert!(
        elapsed < Duration::from_millis(50),
        "fuel exhaustion trap must complete in <50ms without hanging (took {elapsed:?})"
    );

    // Also prove the Section 7.A 4 ms epoch timeout guardrail traps independently when fuel is huge.
    let epoch_limits = SliceResourceLimits::default().with_fuel_per_tick(u64::MAX / 2);
    let epoch_start = Instant::now();
    let epoch_err = host
        .execute_component_export(&artifact, &scope, "run", epoch_limits)
        .expect_err("infinite loop with huge fuel MUST trap on 4ms epoch timeout");
    let epoch_elapsed = epoch_start.elapsed();
    assert_eq!(
        epoch_err,
        WasmHostError::EpochTimeout {
            slice_id: "slice-infinite-loop".into(),
            timeout_ms: 4,
        }
    );
    assert!(
        epoch_elapsed < Duration::from_millis(50),
        "4ms epoch interruption trap must complete in <50ms (took {epoch_elapsed:?})"
    );

    let _ = fs::remove_dir_all(&work_dir);
}

#[test]
fn memory_bomb_wasm_component_is_denied_by_resource_limiter() {
    let work_dir = temp_test_dir("memory_limit");
    let slices_dir = work_dir.join("slices");
    let slice_dir = slices_dir.join("slice-memory-bomb");
    fs::create_dir_all(&slice_dir).unwrap();

    fs::write(
        slice_dir.join("manifest.toml"),
        r#"
id = "slice-memory-bomb"
version = "0.1.0"
description = "Rogue memory-bomb component attempting >64 MiB linear memory growth"
wasm = "slice.wasm"
capabilities = ["fs:isolated"]
"#,
    )
    .unwrap();

    // Starts with 1 page (64 KiB), attempts to grow by 2048 pages (+128 MiB > 64 MiB default cap).
    let wat_src = r#"
        (component
            (core module $m
                (memory (export "mem") 1)
                (func (export "oom")
                    (if (i32.eq (memory.grow (i32.const 2048)) (i32.const -1))
                        (then (unreachable))
                    )
                )
            )
            (core instance $inst (instantiate $m))
            (func (export "run") (canon lift (core func $inst "oom")))
        )
    "#;
    let wasm_bytes = wat::parse_str(wat_src).expect("assemble memory-bomb WAT component");
    fs::write(slice_dir.join("slice.wasm"), &wasm_bytes).unwrap();

    let discovered = discover_slices(&slices_dir).unwrap();
    assert_eq!(discovered.len(), 1);
    let disc = &discovered[0];

    let default_limits = SliceResourceLimits::default().with_epoch_timeout_ms(200);
    let host = WasmtimeSliceHost::with_limits(default_limits).unwrap();
    let artifact = host
        .compile_slice(&disc.manifest, Some(&wasm_bytes), &disc.sha256)
        .unwrap();
    let scope = WasiCapabilityScope::from_approved(
        "slice-memory-bomb",
        work_dir.join("isolated/slice-memory-bomb"),
        &BTreeSet::from([Capability::FsIsolated]),
    );

    let err = host
        .execute_component_export(&artifact, &scope, "run", default_limits)
        .expect_err("128 MiB linear memory growth MUST be denied by 64 MiB ResourceLimiter");

    match err {
        WasmHostError::MemoryLimitExceeded {
            slice_id,
            limit_bytes,
            attempted_bytes,
        } => {
            assert_eq!(slice_id, "slice-memory-bomb");
            assert_eq!(limit_bytes, DEFAULT_MAX_MEMORY_BYTES);
            assert!(
                attempted_bytes > DEFAULT_MAX_MEMORY_BYTES,
                "attempted_bytes ({attempted_bytes}) must exceed 64 MiB ({DEFAULT_MAX_MEMORY_BYTES})"
            );
        }
        other => panic!("expected WasmHostError::MemoryLimitExceeded, got {other:?}"),
    }

    // Opting in up to 192 MiB (<= 256 MiB ceiling) allows the 128 MiB allocation cleanly.
    let opt_in_limits = default_limits.with_opt_in_memory(192 * 1024 * 1024);
    host.execute_component_export(&artifact, &scope, "run", opt_in_limits)
        .expect("opted-in 192 MiB limit should permit 128 MiB allocation");

    let _ = fs::remove_dir_all(&work_dir);
}

#[test]
fn large_rpc_frame_over_256kib_streams_without_deadlock_and_rejects_slice_id_impersonation() {
    let wasm_dir = ensure_real_wasip3_slices_built();
    let work_dir = temp_test_dir("large_frame_and_id_check");
    let isolated_root = work_dir.join("isolated");

    let wasm_path = wasm_dir.join("slice_voxel_build.wasm");
    let wasm_bytes = fs::read(&wasm_path).expect("read slice_voxel_build.wasm");
    let sha = sha256_file(&wasm_path).unwrap();

    // 1. Verify guest-reported `meta.id` mismatch is rejected during instantiation
    // (prevents a rogue binary from impersonating another slice's KV namespace).
    let limits = SliceResourceLimits::default().with_epoch_timeout_ms(500);
    let host = WasmtimeSliceHost::with_limits(limits).unwrap();
    let spoofed_manifest = SliceManifest {
        id: "slice-impersonated".into(),
        version: "0.1.0".into(),
        description: String::new(),
        wasm_entry: Some("slice.wasm".into()),
        capabilities: vec![Capability::FsIsolated],
        elements: Vec::new(),
        naming_pools: Default::default(),
        projection_only: false,
        text_assets: Default::default(),
    };
    let spoofed_artifact = host
        .compile_slice(&spoofed_manifest, Some(&wasm_bytes), &sha)
        .unwrap();
    let spoofed_scope = WasiCapabilityScope::from_approved(
        "slice-impersonated",
        isolated_root.join("slice-impersonated"),
        &BTreeSet::from([Capability::FsIsolated]),
    );
    let err = host
        .instantiate_slice(&spoofed_artifact, spoofed_scope)
        .expect_err("host MUST reject WASI guest reporting mismatched slice id");
    assert!(
        matches!(err, WasmHostError::InstantiationFailed { ref reason, .. } if reason.contains("mismatched slice id")),
        "expected mismatched slice id error, got {err:?}"
    );

    // 2. Regression test for HIGH-1: stream an RPC frame > 256 KiB (320 KiB event payload)
    // concurrently with guest execution — must complete cleanly with zero pipe deadlock.
    let valid_manifest = SliceManifest {
        id: "slice-voxel-build".into(),
        ..spoofed_manifest
    };
    let artifact = host
        .compile_slice(&valid_manifest, Some(&wasm_bytes), &sha)
        .unwrap();
    let scope = WasiCapabilityScope::from_approved(
        "slice-voxel-build",
        isolated_root.join("slice-voxel-build"),
        &BTreeSet::from([Capability::FsIsolated]),
    );
    let mut wasm_slice = host.instantiate_wasm_slice(&artifact, scope).unwrap();

    let bulk_events = vec![
        CoreEvent::TickStarted(1),
        CoreEvent::Contract(ContractEventEnvelope::new(
            "chromaturm:test/bulk@0.1.0",
            1,
            vec![0xAB; 320 * 1024],
        )),
        CoreEvent::ContractCommand(encode_designate_build_envelope(VoxelPos::new(9, 1, 2), 3)),
    ];

    let start = Instant::now();
    let mut store = InMemoryTypedStore::new();
    let mut scoped = store.scoped("slice-voxel-build");
    let tick_out = wasm_slice
        .invoke_tick_checked(1, &bulk_events, &EmptyWorldQuery, &mut scoped)
        .expect("on_tick with >256 KiB RPC frame must stream concurrently without deadlock");
    assert_eq!(
        tick_out.commands.len(),
        1,
        "slice-voxel-build must still decode and emit SetVoxel after streaming >256 KiB frame"
    );
    assert!(
        start.elapsed() < Duration::from_secs(5),
        "large-frame streaming completed cleanly without hanging"
    );

    // 3. Also test real slice execution directly under default Section 7.A limits (10M fuel, 4ms epoch, 64 MiB).
    let mut default_host = WasmtimeSliceHost::new().expect("default WasmtimeSliceHost");
    assert_eq!(default_host.limits(), SliceResourceLimits::default());
    let def_artifact = default_host
        .compile_slice(&valid_manifest, Some(&wasm_bytes), &sha)
        .unwrap();
    let def_scope = WasiCapabilityScope::from_approved(
        "slice-voxel-build",
        isolated_root.join("slice-voxel-build-default"),
        &BTreeSet::from([Capability::FsIsolated]),
    );
    let setup = default_host.begin_setup(SliceResourceLimits::default().with_epoch_timeout_ms(200));
    let mut def_slice = default_host
        .instantiate_wasm_slice(&def_artifact, def_scope)
        .expect("real wasm32-wasip3 slice must instantiate during setup");
    drop(setup);
    let mut def_store = InMemoryTypedStore::new();
    let mut def_scoped = def_store.scoped("slice-voxel-build");
    def_slice
        .invoke_tick_checked(
            0,
            &[CoreEvent::TickStarted(0)],
            &EmptyWorldQuery,
            &mut def_scoped,
        )
        .expect("real wasm32-wasip3 slice on_tick must complete within default Section 7.A limits");
    assert!(
        def_slice.last_fuel_consumed() > 0
            && def_slice.last_fuel_consumed() < DEFAULT_FUEL_PER_TICK,
        "default tick fuel ({}) must be non-zero and below 10M cap",
        def_slice.last_fuel_consumed()
    );

    let _ = fs::remove_dir_all(&work_dir);
}

#[test]
fn stalled_guest_and_failed_checkpoints_recover_only_committed_state() {
    use chromaturm_core::sdk::{Slice, Snapshot, TickOutput, wasi_protocol::*};
    let root = temp_test_dir("checkpoints");
    let good = Snapshot::new(7, vec![42]);
    let empty = Snapshot::empty(8);
    let mut frames = Vec::new();
    let mut pair = |request: HostToGuest, response: Option<GuestToHost>| {
        write_frame(&mut frames, &request.encode()).unwrap();
        write_frame(
            &mut frames,
            &response.map(|r| r.encode()).unwrap_or_default(),
        )
        .unwrap();
    };
    pair(
        HostToGuest::Describe,
        Some(GuestToHost::Metadata(SliceWireMetadata {
            protocol_version: WIRE_PROTOCOL_VERSION,
            id: "slice-probe".into(),
            subscriptions: vec![],
            published_contracts: vec![],
            contract_subscriptions: vec![],
            handled_contract_commands: vec![],
            registered_elements: vec![],
            initial_snapshot: Snapshot::empty(1),
            visuals: lib_render_desc::Visuals::default().encode().unwrap(),
        })),
    );
    for snapshot in [good.clone(), empty.clone(), Snapshot::empty(99)] {
        let result = if snapshot.schema_version == 99 {
            Err("rejected".into())
        } else {
            Ok(())
        };
        pair(
            HostToGuest::Load {
                state_snapshot: Snapshot::empty(0),
                incoming: snapshot.clone(),
            },
            Some(GuestToHost::LoadResult {
                result,
                state_snapshot: snapshot,
            }),
        );
    }
    let reply = |state_snapshot| {
        Some(GuestToHost::OnTickResult {
            output: TickOutput::new(),
            state_snapshot,
        })
    };
    for (tick, response) in [
        (1, reply(good.clone())),
        (2, None),
        (
            3,
            Some(GuestToHost::CheckpointFailed("cannot serialize".into())),
        ),
        (4, None),
        (5, reply(empty.clone())),
        (6, None),
        (7, reply(good.clone())),
    ] {
        pair(
            HostToGuest::OnTick {
                tick,
                events: vec![],
                state_snapshot: Snapshot::empty(0),
            },
            response,
        );
    }
    let data = root.join("frames");
    fs::write(&data, frames).unwrap();
    let wasm = root.join("probe.wasm");
    assert!(
        Command::new("rustc")
            .args([
                "--edition=2024",
                "--target",
                "wasm32-wasip3",
                "-O",
                "tests/fixtures/probe.rs",
                "-o"
            ])
            .arg(&wasm)
            .env("PROBE_FRAMES", data)
            .status()
            .unwrap()
            .success()
    );
    let host =
        WasmtimeSliceHost::with_limits(SliceResourceLimits::default().with_epoch_timeout_ms(150))
            .unwrap();
    let manifest = SliceManifest::parse_toml("id = \"slice-probe\"\nversion = \"1.0.0\"").unwrap();
    let artifact = host
        .compile_slice(
            &manifest,
            Some(&fs::read(&wasm).unwrap()),
            &sha256_file(&wasm).unwrap(),
        )
        .unwrap();
    let scope =
        WasiCapabilityScope::from_approved("slice-probe", root.join("isolated"), &BTreeSet::new());
    let mut guest = host.instantiate_wasm_slice(&artifact, scope).unwrap();
    let mut store = InMemoryTypedStore::new();
    let mut scoped = store.scoped("slice-probe");
    for tick in 1..=7 {
        let start = Instant::now();
        let result = guest.invoke_tick_checked(tick, &[], &EmptyWorldQuery, &mut scoped);
        assert!(start.elapsed() < Duration::from_secs(2));
        match tick {
            2 | 4 | 6 => assert!(
                matches!(result, Err(WasmHostError::EpochTimeout { .. })),
                "{result:?}"
            ),
            3 => assert!(result.unwrap_err().to_string().contains("cannot serialize")),
            _ => {
                result.unwrap();
            }
        }
        if tick == 1 {
            assert!(guest.load(Snapshot::empty(99)).is_err());
            assert!(guest.is_disabled());
            assert_eq!(guest.save().unwrap(), good);
            guest.re_enable();
            assert!(!guest.is_disabled());
        }
        let expected = if (5..=6).contains(&tick) {
            &empty
        } else {
            &good
        };
        assert_eq!(&guest.save().unwrap(), expected);
        if matches!(tick, 2 | 3 | 4 | 6) {
            assert!(guest.is_disabled());
            guest.re_enable();
            assert!(!guest.is_disabled(), "{:?}", guest.last_error());
            assert_eq!(&guest.save().unwrap(), expected);
        }
    }
    fs::remove_dir_all(root).unwrap();
}
