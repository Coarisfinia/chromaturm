//! End-to-end Step 1b integration tests covering:
//! 1. Real SHA-256 (NIST vectors + file streaming) and on-disk `/slices/` discovery
//!    for both WASM and data-only slices + `slices_lock.toml` round-trip.
//! 2. Tier 4 slice-to-slice typed event contracts (`SliceContractEvent` + `ContractTopic`)
//!    routed through `Simulation` / `EventBus` with runtime `schema_hash` verification.
//! 3. Background async staging (`SliceStageQueue` + `InProcessSliceHost` + `WasiCapabilityScope`)
//!    and atomic tick-barrier hot-swap preserving/restoring dormant entity tombstones.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use chromaturm_core::sdk::fnv1a_64_str;
use chromaturm_core::{
    Capability, CodecError, ContractError, ContractEventEnvelope, ContractTopic, CoreCommand,
    CoreEvent, CorePrimitive, EXPRESSION_PRIORITY_ACUTE, ElementRegistration, EntityId, EventTopic,
    ExpressionId, FallbackChain, HostError, HotReloadError, InProcessSliceHost, RawTypedStore,
    SetExpressionCmd, Simulation, SimulationConfig, Slice, SliceChangeKind, SliceContractEvent,
    SliceError, SliceKind, SliceRuntimeHost, Snapshot, SparkEffectEvent, SpawnEntityCmd,
    StagedSliceOp, TickOutput, ToggleDefault, Transform, TypedKey, TypedStore, Vec3,
    WasiCapabilityScope, WorldQuery, decode_contract_events, discover_slices, load_slices_lock,
    prepare_discovered_slice_op, save_slices_lock, scan_and_diff_slices, sha256_file, sha256_hex,
};

fn temp_test_dir(label: &str) -> PathBuf {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let id = COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "chromaturm_step1b_it_{}_{}_{}",
        std::process::id(),
        id,
        label
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

// ============================================================================
// Tier 4 typed contract matching `crates/lib-slice-sdk/wit/cyberware-api.wit`
// ============================================================================

#[derive(Debug, Clone, PartialEq)]
struct ImplantShortCircuited {
    entity: EntityId,
    severity: u8,
    position: Vec3,
}

impl SliceContractEvent for ImplantShortCircuited {
    const INTERFACE_ID: &'static str = "chromaturm:cyberware/events@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:cyberware/events@0.1.0|ImplantShortCircuited(entity:u64,severity:u8,pos:vec3)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(21);
        out.extend_from_slice(&self.entity.to_u64().to_le_bytes());
        out.push(self.severity);
        out.extend_from_slice(&self.position.x.to_le_bytes());
        out.extend_from_slice(&self.position.y.to_le_bytes());
        out.extend_from_slice(&self.position.z.to_le_bytes());
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        if bytes.len() < 21 {
            return Err(CodecError::UnexpectedEof);
        }
        if bytes.len() > 21 {
            return Err(CodecError::TrailingBytes);
        }
        let mut raw_id = [0u8; 8];
        raw_id.copy_from_slice(&bytes[0..8]);
        let mut fx = [0u8; 4];
        let mut fy = [0u8; 4];
        let mut fz = [0u8; 4];
        fx.copy_from_slice(&bytes[9..13]);
        fy.copy_from_slice(&bytes[13..17]);
        fz.copy_from_slice(&bytes[17..21]);
        Ok(Self {
            entity: EntityId::from_u64(u64::from_le_bytes(raw_id)),
            severity: bytes[8],
            position: Vec3::new(
                f32::from_le_bytes(fx),
                f32::from_le_bytes(fy),
                f32::from_le_bytes(fz),
            ),
        })
    }
}

/// Producer slice emitting a strongly typed Tier 4 `ImplantShortCircuited` event.
#[derive(Debug)]
struct CyberwareProducerSlice {
    runner: Option<EntityId>,
    emitted: bool,
    emit_rogue_mismatch: bool,
}

impl CyberwareProducerSlice {
    fn new(emit_rogue_mismatch: bool) -> Self {
        Self {
            runner: None,
            emitted: false,
            emit_rogue_mismatch,
        }
    }
}

impl Slice for CyberwareProducerSlice {
    fn id(&self) -> &'static str {
        "slice-cyberware"
    }

    fn subscriptions(&self) -> &[EventTopic] {
        &[EventTopic::TickStarted, EventTopic::EntityLifecycle]
    }

    fn published_contracts(&self) -> &[ContractTopic] {
        const PUBLISHED: &[ContractTopic] = &[ContractTopic::of::<ImplantShortCircuited>()];
        PUBLISHED
    }

    fn on_tick(
        &mut self,
        tick: u64,
        events: &[CoreEvent],
        _query: &dyn WorldQuery,
        _store: &mut dyn RawTypedStore,
    ) -> TickOutput {
        let mut out = TickOutput::new();
        let mut saw_tick_started = false;
        for ev in events {
            match ev {
                CoreEvent::TickStarted(_) => saw_tick_started = true,
                CoreEvent::EntitySpawned(spawned) => {
                    self.runner = Some(spawned.entity);
                }
                _ => {}
            }
        }
        if !saw_tick_started {
            return out;
        }
        if tick == 0 {
            out.push_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
                element_id: "core:actor_pawn".into(),
                transform: Transform::from_xyz(5.0, 1.0, 2.0),
                mesh: None,
            }));
        } else if !self.emitted
            && let Some(entity) = self.runner
        {
            self.emitted = true;
            out.push_contract_event(&ImplantShortCircuited {
                entity,
                severity: 90,
                position: Vec3::new(5.0, 1.0, 2.0),
            });
            if self.emit_rogue_mismatch {
                // Tampered schema_hash must be cleanly rejected by EventBus.
                out.push_event(CoreEvent::Contract(ContractEventEnvelope::new(
                    ImplantShortCircuited::INTERFACE_ID,
                    ImplantShortCircuited::SCHEMA_HASH ^ 0xFFFF,
                    vec![1, 2, 3],
                )));
            }
        }
        out
    }
}

const SHORT_CIRCUIT_REACTIONS_KEY: TypedKey<u32> = TypedKey::new("slice_acid_rain", 1);

/// Consumer slice subscribing strictly to `ContractTopic::of::<ImplantShortCircuited>()`.
#[derive(Debug, Default)]
struct AcidRainConsumerSlice;

impl Slice for AcidRainConsumerSlice {
    fn id(&self) -> &'static str {
        "slice-acid-rain"
    }

    fn subscriptions(&self) -> &[EventTopic] {
        &[]
    }

    fn contract_subscriptions(&self) -> &[ContractTopic] {
        const SUBS: &[ContractTopic] = &[ContractTopic::of::<ImplantShortCircuited>()];
        SUBS
    }

    fn on_tick(
        &mut self,
        _tick: u64,
        events: &[CoreEvent],
        _query: &dyn WorldQuery,
        store: &mut dyn RawTypedStore,
    ) -> TickOutput {
        let mut out = TickOutput::new();
        for decoded in decode_contract_events::<ImplantShortCircuited>(events) {
            let ev = decoded.expect("EventBus guarantees schema_hash matches ContractTopic");
            let count = store.get(SHORT_CIRCUIT_REACTIONS_KEY).unwrap().unwrap_or(0) + 1;
            store.set(SHORT_CIRCUIT_REACTIONS_KEY, &count).unwrap();

            out.push_command(CoreCommand::EmitSpark(SparkEffectEvent {
                position: ev.position,
                intensity: f32::from(ev.severity) / 100.0,
            }));
            out.push_command(CoreCommand::SetExpression(SetExpressionCmd::new(
                ev.entity,
                ExpressionId::CyberpsychosisTwitch,
                EXPRESSION_PRIORITY_ACUTE,
                4,
                self.id(),
            )));
        }
        out
    }
}

/// Outdated consumer declaring a conflicting `schema_hash` for the same WIT interface.
#[derive(Debug, Default)]
struct StaleSchemaConsumerSlice;

impl Slice for StaleSchemaConsumerSlice {
    fn id(&self) -> &'static str {
        "slice-stale-consumer"
    }

    fn subscriptions(&self) -> &[EventTopic] {
        &[]
    }

    fn contract_subscriptions(&self) -> &[ContractTopic] {
        const STALE: &[ContractTopic] = &[ContractTopic::new(
            ImplantShortCircuited::INTERFACE_ID,
            0x0BAD_C0DE_u64,
        )];
        STALE
    }

    fn on_tick(
        &mut self,
        _tick: u64,
        _events: &[CoreEvent],
        _query: &dyn WorldQuery,
        _store: &mut dyn RawTypedStore,
    ) -> TickOutput {
        TickOutput::new()
    }
}

#[test]
fn tier4_typed_contracts_route_across_slices_and_reject_schema_mismatches() {
    let mut sim = Simulation::new(SimulationConfig::default());
    sim.mount_slice(Box::new(CyberwareProducerSlice::new(true)))
        .unwrap();
    sim.mount_slice(Box::new(AcidRainConsumerSlice)).unwrap();

    // Mounting a slice with a conflicting schema_hash for the same interface is rejected cleanly.
    let err = sim
        .mount_slice(Box::new(StaleSchemaConsumerSlice))
        .unwrap_err();
    assert!(err.0.contains("schema hash mismatch"));

    // Tick 0: CyberwareProducerSlice spawns pawn (and receives EntitySpawned within Tick 0).
    sim.sim_tick();

    // Tick 1: CyberwareProducerSlice emits 1 valid Tier 4 event + 1 rogue mismatched envelope.
    // Bounded intra-tick sub-pass delivers ONLY the valid event to AcidRainConsumerSlice in Tick 1!
    let delta1 = sim.sim_tick();
    assert_eq!(sim.last_contract_errors().len(), 1);
    assert!(matches!(
        &sim.last_contract_errors()[0],
        ContractError::SchemaMismatch { interface_id, .. }
            if interface_id == ImplantShortCircuited::INTERFACE_ID
    ));
    assert_eq!(delta1.spark_effects.len(), 1);
    assert_eq!(delta1.spark_effects[0].position, Vec3::new(5.0, 1.0, 2.0));
    assert_eq!(delta1.expression_updates.len(), 1);
    assert_eq!(
        delta1.expression_updates[0].expression,
        ExpressionId::CyberpsychosisTwitch
    );
    assert_eq!(
        sim.store().get(SHORT_CIRCUIT_REACTIONS_KEY).unwrap(),
        Some(1)
    );
}

// ============================================================================
// Async background staging + atomic tick-barrier hot-swap + tombstone restore
// ============================================================================

#[derive(Debug)]
struct HotSwappableCyberSlice {
    version: u8,
    ticks_seen: u32,
    fail_on_load: bool,
}

impl HotSwappableCyberSlice {
    fn new(version: u8) -> Self {
        Self {
            version,
            ticks_seen: 0,
            fail_on_load: false,
        }
    }
}

impl Slice for HotSwappableCyberSlice {
    fn id(&self) -> &'static str {
        "slice-chrome-clinic"
    }

    fn subscriptions(&self) -> &[EventTopic] {
        &[EventTopic::TickStarted]
    }

    fn registered_elements(&self) -> Vec<ElementRegistration> {
        vec![
            ElementRegistration::new(
                "slice_chrome_clinic:ripper_chair",
                FallbackChain::builder()
                    .prefer_tag("tag:medical_seat")
                    .floor(CorePrimitive::PropStatic),
            )
            .with_tag("medical_seat"),
        ]
    }

    fn on_load(&mut self, _store: &mut dyn RawTypedStore) -> Result<(), SliceError> {
        if self.fail_on_load {
            return Err(SliceError::new("simulated load failure"));
        }
        Ok(())
    }

    fn on_tick(
        &mut self,
        _tick: u64,
        _events: &[CoreEvent],
        query: &dyn WorldQuery,
        store: &mut dyn RawTypedStore,
    ) -> TickOutput {
        self.ticks_seen += 1;
        let version_key = TypedKey::<u32>::new("slice_chrome_clinic", 1);
        let ticks_key = TypedKey::<u32>::new("slice_chrome_clinic", 2);
        store.set(version_key, &u32::from(self.version)).unwrap();
        store.set(ticks_key, &self.ticks_seen).unwrap();
        let mut out = TickOutput::new();
        for entity in query.entities_with_tag("medical_seat") {
            out.push_command(CoreCommand::SetExpression(SetExpressionCmd::new(
                entity,
                ExpressionId::Happy,
                EXPRESSION_PRIORITY_ACUTE,
                0,
                self.id(),
            )));
        }
        out
    }

    fn save(&self) -> Result<Snapshot, SliceError> {
        Ok(Snapshot::new(1, self.ticks_seen.to_le_bytes().to_vec()))
    }

    fn load(&mut self, snapshot: Snapshot) -> Result<(), SliceError> {
        if snapshot.payload.len() == 4 {
            let mut arr = [0u8; 4];
            arr.copy_from_slice(&snapshot.payload);
            self.ticks_seen = u32::from_le_bytes(arr);
        }
        Ok(())
    }
}

#[test]
fn end_to_end_disk_discovery_async_staging_and_atomic_tick_barrier_hot_swap() {
    let root = temp_test_dir("hot_swap_e2e");
    let slices_dir = root.join("slices");
    let lock_path = root.join("slices_lock.toml");
    let isolated_root = root.join("isolated");

    // 1. Create on-disk WASM slice + data-only fallback slice.
    let clinic_dir = slices_dir.join("slice-chrome-clinic");
    fs::create_dir_all(&clinic_dir).unwrap();
    fs::write(
        clinic_dir.join("manifest.toml"),
        r#"
id = "slice-chrome-clinic"
version = "0.1.0"
description = "Ripperdoc chair slice"
wasm = "slice.wasm"
capabilities = ["fs:isolated", "network:domains(clinic.local:443)"]

[[elements]]
id = "slice_chrome_clinic:ripper_chair"
tags = ["medical_seat"]
naming_pool = "clinic"
fallbacks = ["tag:medical_seat", "core:prop_static"]

[naming.pools.clinic]
roots = ["Neon"]
"#,
    )
    .unwrap();
    let wasm_v1 = b"\0asm\x01\0\0\0chrome-clinic-v1";
    fs::write(clinic_dir.join("slice.wasm"), wasm_v1).unwrap();
    assert_eq!(
        sha256_file(&clinic_dir.join("slice.wasm")).unwrap(),
        sha256_hex(wasm_v1)
    );

    let data_dir = slices_dir.join("slice-med-props");
    fs::create_dir_all(data_dir.join("assets/meshes")).unwrap();
    fs::write(
        data_dir.join("manifest.toml"),
        r#"
id = "slice-med-props"
version = "0.1.0"
description = "Data-only medical furniture pack"
capabilities = ["fs:isolated"]

[[elements]]
id = "slice_med_props:clinic_stool"
tags = ["medical_seat"]
fallbacks = ["core:prop_static"]
"#,
    )
    .unwrap();
    fs::write(data_dir.join("assets/meshes/stool.ron"), "(voxel: true)").unwrap();

    // 2. Scan /slices/ and verify risk-tiered defaults (elevated = OFF, data-only = ON).
    let (_, diff0) = scan_and_diff_slices(&slices_dir, &lock_path).unwrap();
    assert_eq!(
        diff0
            .get("slice-chrome-clinic")
            .unwrap()
            .risk
            .toggle_default,
        ToggleDefault::Off
    );
    assert_eq!(
        diff0.get("slice-med-props").unwrap().risk.toggle_default,
        ToggleDefault::On
    );
    assert_eq!(
        diff0
            .get("slice-med-props")
            .unwrap()
            .discovered
            .as_ref()
            .unwrap()
            .kind,
        SliceKind::DataOnly
    );

    // Explicitly approve slice-chrome-clinic (along with its network:domains capability) and save lockfile.
    let mut decisions = BTreeMap::new();
    decisions.insert("slice-chrome-clinic".to_string(), true);
    let lock1 = diff0.build_updated_lock(&decisions);
    save_slices_lock(&lock_path, &lock1).unwrap();
    assert_eq!(load_slices_lock(&lock_path).unwrap(), lock1);

    // 3. Stage both slices asynchronously off the main tick thread using InProcessSliceHost.
    let host = Arc::new(InProcessSliceHost::new());
    host.register_factory("slice-chrome-clinic", |scope| {
        scope.check_network("clinic.local:443")?;
        Ok(Box::new(HotSwappableCyberSlice::new(1)))
    });

    let mut sim = Simulation::new(SimulationConfig::default());
    let queue = sim.stage_queue();

    let h1 = queue.stage_discovered_async(
        diff0
            .get("slice-chrome-clinic")
            .unwrap()
            .discovered
            .clone()
            .unwrap(),
        lock1.get("slice-chrome-clinic").unwrap().clone(),
        isolated_root.clone(),
        Arc::clone(&host) as Arc<dyn SliceRuntimeHost>,
    );
    let h2 = queue.stage_discovered_async(
        diff0
            .get("slice-med-props")
            .unwrap()
            .discovered
            .clone()
            .unwrap(),
        lock1.get("slice-med-props").unwrap().clone(),
        isolated_root.clone(),
        Arc::clone(&host) as Arc<dyn SliceRuntimeHost>,
    );
    h1.join().unwrap().unwrap();
    h2.join().unwrap().unwrap();
    assert_eq!(queue.pending_count(), 2);

    // Spawn a ripper chair entity; tick 0 mounts both slices atomically at the tick barrier.
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "slice_chrome_clinic:ripper_chair".into(),
        transform: Transform::from_xyz(1.0, 0.0, 1.0),
        mesh: None,
    }));
    sim.sim_tick();
    assert!(queue.is_empty());
    assert_eq!(sim.last_swap_reports().len(), 2);
    assert_eq!(
        sim.element_metadata("slice_chrome_clinic:ripper_chair")
            .naming_pool
            .as_deref(),
        Some("clinic")
    );
    assert_eq!(sim.naming_pool("clinic").unwrap().roots, ["Neon"]);
    assert!(
        sim.capability_scope("slice-chrome-clinic")
            .unwrap()
            .permits_domain("clinic.local:443")
    );
    assert!(
        !sim.capability_scope("slice-chrome-clinic")
            .unwrap()
            .permits_domain("rogue.example:443")
    );

    // Run 2 more ticks so slice-chrome-clinic ticks_seen reaches 3.
    sim.sim_tick();
    sim.sim_tick();
    assert_eq!(
        sim.store()
            .get(TypedKey::<u32>::new("slice_chrome_clinic", 2))
            .unwrap(),
        Some(3)
    );

    // 4. Unmount slice-chrome-clinic at tick barrier -> entity tombstones and falls back to data-only tag:medical_seat!
    queue.stage_unmount("slice-chrome-clinic");
    sim.sim_tick();
    let chair = sim.entities().iter().next().unwrap();
    assert_eq!(chair.element_id, "slice_chrome_clinic:ripper_chair");
    assert_eq!(chair.active_element_id, "slice_med_props:clinic_stool");
    assert!(chair.tombstone.is_some());

    // 5. Update slice.wasm on disk -> scan detects UpdatedIdenticalPermissions (PreservePrior(true)).
    let wasm_v2 = b"\0asm\x01\0\0\0chrome-clinic-v2";
    fs::write(clinic_dir.join("slice.wasm"), wasm_v2).unwrap();
    let (_, diff2) = scan_and_diff_slices(&slices_dir, &lock_path).unwrap();
    assert_eq!(
        diff2.get("slice-chrome-clinic").unwrap().risk.change_kind,
        SliceChangeKind::UpdatedIdenticalPermissions
    );
    assert_eq!(
        diff2
            .get("slice-chrome-clinic")
            .unwrap()
            .risk
            .toggle_default,
        ToggleDefault::PreservePrior(true)
    );

    // Attempting to stage v2 against the stale v1 lockfile fails with Sha256Mismatch!
    let mismatch_err = queue
        .stage_discovered_sync(
            diff2
                .get("slice-chrome-clinic")
                .unwrap()
                .discovered
                .as_ref()
                .unwrap(),
            lock1.get("slice-chrome-clinic").unwrap(),
            &isolated_root,
            host.as_ref(),
        )
        .unwrap_err();
    assert!(matches!(
        mismatch_err,
        HotReloadError::Sha256Mismatch { .. }
    ));

    // Persist updated lockfile and stage v2 asynchronously!
    let lock2 = diff2.build_updated_lock(&BTreeMap::new());
    save_slices_lock(&lock_path, &lock2).unwrap();
    host.register_factory("slice-chrome-clinic", |_| {
        Ok(Box::new(HotSwappableCyberSlice::new(2)))
    });

    queue
        .stage_discovered_async(
            diff2
                .get("slice-chrome-clinic")
                .unwrap()
                .discovered
                .clone()
                .unwrap(),
            lock2.get("slice-chrome-clinic").unwrap().clone(),
            isolated_root.clone(),
            Arc::clone(&host) as Arc<dyn SliceRuntimeHost>,
        )
        .join()
        .unwrap()
        .unwrap();

    // Tick barrier mounts v2, restores dormant snapshot (ticks_seen = 3 -> 4), and restores tombstone!
    sim.sim_tick();
    let chair_restored = sim.entities().iter().next().unwrap();
    assert_eq!(
        chair_restored.active_element_id,
        "slice_chrome_clinic:ripper_chair"
    );
    assert!(chair_restored.tombstone.is_none());
    assert_eq!(
        sim.store()
            .get(TypedKey::<u32>::new("slice_chrome_clinic", 1))
            .unwrap(),
        Some(2)
    );
    assert_eq!(
        sim.store()
            .get(TypedKey::<u32>::new("slice_chrome_clinic", 2))
            .unwrap(),
        Some(4)
    );

    // 6. Verify atomic rollback if a hot-reload v3 fails `on_load()`: v2 remains active intact!
    let mut manifest_v3 = diff2
        .get("slice-chrome-clinic")
        .unwrap()
        .discovered
        .as_ref()
        .unwrap()
        .manifest
        .clone();
    manifest_v3.naming_pools.clear();
    let lock_v3 = lock2.get("slice-chrome-clinic").unwrap().clone();
    let sha_v3 = lock_v3.sha256.clone();

    queue
        .stage_mount_async(manifest_v3, sha_v3, lock_v3, isolated_root, |_scope| {
            let mut broken = HotSwappableCyberSlice::new(3);
            broken.fail_on_load = true;
            Ok(Box::new(broken))
        })
        .join()
        .unwrap()
        .unwrap();

    sim.sim_tick();
    assert_eq!(sim.last_swap_reports()[0].errors.len(), 1);
    assert_eq!(sim.naming_pool("clinic").unwrap().roots, ["Neon"]);
    assert_eq!(
        sim.store()
            .get(TypedKey::<u32>::new("slice_chrome_clinic", 1))
            .unwrap(),
        Some(2)
    );
    assert_eq!(
        sim.store()
            .get(TypedKey::<u32>::new("slice_chrome_clinic", 2))
            .unwrap(),
        Some(5)
    );

    // Verify HostError::InvalidWasmBinary if slice.wasm lacks `\0asm` magic.
    fs::write(clinic_dir.join("slice.wasm"), b"corrupt-not-wasm").unwrap();
    let (_, diff_bad) = scan_and_diff_slices(&slices_dir, &lock_path).unwrap();
    let lock_bad = diff_bad.build_updated_lock(&BTreeMap::new());
    let bad_res = queue.stage_discovered_sync(
        diff_bad
            .get("slice-chrome-clinic")
            .unwrap()
            .discovered
            .as_ref()
            .unwrap(),
        lock_bad.get("slice-chrome-clinic").unwrap(),
        &root.join("isolated"),
        host.as_ref(),
    );
    assert!(matches!(
        bad_res,
        Err(HotReloadError::Host(HostError::InvalidWasmBinary { .. }))
    ));

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn prepare_discovered_slice_op_closes_toctou_sha256_gap_before_compilation() {
    let root = temp_test_dir("toctou_sha256");
    let slices_dir = root.join("slices");
    let lock_path = root.join("slices_lock.toml");
    let slice_dir = slices_dir.join("slice-toctou");
    fs::create_dir_all(&slice_dir).unwrap();
    fs::write(
        slice_dir.join("manifest.toml"),
        "id = \"slice-toctou\"\nversion = \"0.1.0\"\nwasm = \"slice.wasm\"\ncapabilities = [\"fs:isolated\"]\n",
    )
    .unwrap();
    let original_wasm = b"\0asm\x01\0\0\0clean-approved-binary";
    fs::write(slice_dir.join("slice.wasm"), original_wasm).unwrap();

    // Discover and lock the clean binary.
    let (_, diff) = scan_and_diff_slices(&slices_dir, &lock_path).unwrap();
    let lock = diff.build_updated_lock(&BTreeMap::new());
    let discovered = discover_slices(&slices_dir).unwrap().remove(0);
    let lock_entry = lock.get("slice-toctou").unwrap();

    // Tamper with `slice.wasm` on disk AFTER `discover_slices()` ran (TOCTOU attack).
    let tampered_wasm = b"\0asm\x01\0\0\0tampered-evil-binary!";
    fs::write(slice_dir.join("slice.wasm"), tampered_wasm).unwrap();

    let host = InProcessSliceHost::new();
    let err = prepare_discovered_slice_op(&discovered, lock_entry, &root.join("isolated"), &host)
        .unwrap_err();

    assert_eq!(
        err,
        HotReloadError::Sha256Mismatch {
            slice_id: "slice-toctou".into(),
            expected: sha256_hex(original_wasm),
            found: sha256_hex(tampered_wasm),
        }
    );
    // Must reject before invoking the host's factory/instantiation.
    assert!(host.instantiated_scopes().is_empty());

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn staged_swap_validates_slice_id_and_transitions_cleanly_between_data_only_and_wasm() {
    let mut sim = Simulation::new(SimulationConfig::default());
    let queue = sim.stage_queue();
    let scope = WasiCapabilityScope::from_approved(
        "slice-chrome-clinic",
        PathBuf::from("/tmp/iso/slice-chrome-clinic"),
        &std::collections::BTreeSet::from([Capability::FsIsolated]),
    );

    // 1. Mismatched `slice.id()` vs `StagedSliceOp::Mount.slice_id` is rejected cleanly.
    queue.stage_swap(vec![StagedSliceOp::Mount {
        manifest: None,
        slice_id: "slice-impostor".into(),
        sha256: "abc".into(),
        scope: scope.clone(),
        slice: Box::new(HotSwappableCyberSlice::new(1)),
    }]);
    sim.sim_tick();
    assert_eq!(sim.last_swap_reports().len(), 1);
    assert!(sim.last_swap_reports()[0].mounted.is_empty());
    assert_eq!(sim.last_swap_reports()[0].errors.len(), 1);
    assert!(sim.active_slice_ids().is_empty());
    assert!(sim.capability_scope("slice-impostor").is_none());

    // 2. Mount `slice-chrome-clinic` initially as a DataOnly slice.
    let data_elem = ElementRegistration::new(
        "slice_chrome_clinic:ripper_chair",
        FallbackChain::builder().floor(CorePrimitive::PropStatic),
    );
    queue.stage_swap(vec![StagedSliceOp::MountDataOnly {
        naming: Default::default(),
        text_assets: Default::default(),
        slice_id: "slice-chrome-clinic".into(),
        sha256: "data-v1".into(),
        elements: vec![data_elem.clone()],
    }]);
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "slice_chrome_clinic:ripper_chair".into(),
        transform: Transform::from_xyz(0.0, 0.0, 0.0),
        mesh: None,
    }));
    sim.sim_tick();
    assert!(sim.active_slice_ids().is_empty());
    assert_eq!(
        sim.active_data_only_slice_ids(),
        vec!["slice-chrome-clinic"]
    );
    assert_eq!(
        sim.entities().iter().next().unwrap().active_element_id,
        "slice_chrome_clinic:ripper_chair"
    );

    // 3. Hot-reload same slice ID from DataOnly -> Wasm: clears data_only_elements and starts ticking!
    queue.stage_swap(vec![StagedSliceOp::Mount {
        manifest: None,
        slice_id: "slice-chrome-clinic".into(),
        sha256: "wasm-v1".into(),
        scope,
        slice: Box::new(HotSwappableCyberSlice::new(1)),
    }]);
    sim.sim_tick();
    assert_eq!(sim.active_slice_ids(), vec!["slice-chrome-clinic"]);
    assert!(sim.active_data_only_slice_ids().is_empty());
    assert!(sim.capability_scope("slice-chrome-clinic").is_some());
    assert_eq!(
        sim.store()
            .get(TypedKey::<u32>::new("slice_chrome_clinic", 2))
            .unwrap(),
        Some(1)
    );
    assert_eq!(
        sim.entities().iter().next().unwrap().expression,
        ExpressionId::Happy
    );

    // 4. Hot-reload same slice ID from Wasm -> DataOnly: unmounts executable slice, drops scope,
    // clears persistent expression slots, stops ticking, and keeps matching element live.
    queue.stage_swap(vec![StagedSliceOp::MountDataOnly {
        naming: Default::default(),
        text_assets: Default::default(),
        slice_id: "slice-chrome-clinic".into(),
        sha256: "data-v2".into(),
        elements: vec![data_elem],
    }]);
    let data_only_delta = sim.sim_tick();
    assert!(sim.active_slice_ids().is_empty());
    assert_eq!(
        sim.active_data_only_slice_ids(),
        vec!["slice-chrome-clinic"]
    );
    assert!(sim.capability_scope("slice-chrome-clinic").is_none());
    // Ticks seen did NOT increment because executable slice was cleanly unmounted!
    assert_eq!(
        sim.store()
            .get(TypedKey::<u32>::new("slice_chrome_clinic", 2))
            .unwrap(),
        Some(1)
    );
    let chair = sim.entities().iter().next().unwrap();
    assert_eq!(chair.active_element_id, "slice_chrome_clinic:ripper_chair");
    assert!(chair.tombstone.is_none());
    assert!(chair.expression_slots.is_empty());
    assert_eq!(chair.expression, ExpressionId::Neutral);
    assert!(
        data_only_delta
            .expression_updates
            .iter()
            .any(|u| { u.entity == chair.id && u.expression == ExpressionId::Neutral })
    );
}
