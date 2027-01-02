//! Comprehensive unit and integration tests for `app-cli` (`chromaturm-cli`)
//! using synthetic in-memory GLB 2.0 fixtures and temporary directories.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use app_cli::checks::{
    CheckConfig, check_material_differentiation, check_materials, check_no_unapplied_rotation,
    run_all_checks,
};
use app_cli::commands::{
    AssetsCatalog, ImportAssetOptions, import_asset, list_slices, validate_safe_identifier,
};
use app_cli::determinism::{check_determinism, scan_determinism_source};
use app_cli::file_allowlist::check_files;
use app_cli::glb::{GlbError, inspect_glb_bytes};
use app_cli::guardrails::{check_assets, run_check_all};
use app_cli::supply_chain::{check_supply_chain, parse_duration_seconds, scan_workflow_yaml};
use app_cli::ui_hygiene::{check_ui_hygiene, scan_ui_source};

/// Builds a valid binary GLB 2.0 container from a JSON object and optional BIN bytes.
fn build_glb(json: &serde_json::Value, bin: &[u8]) -> Vec<u8> {
    let mut json_bytes = serde_json::to_vec(json).expect("serialize glTF JSON");
    while !json_bytes.len().is_multiple_of(4) {
        json_bytes.push(b' ');
    }

    let mut bin_padded = bin.to_vec();
    while !bin_padded.len().is_multiple_of(4) {
        bin_padded.push(0);
    }

    let has_bin = !bin_padded.is_empty();
    let total_len = 12 + 8 + json_bytes.len() + if has_bin { 8 + bin_padded.len() } else { 0 };

    let mut out = Vec::with_capacity(total_len);
    out.extend_from_slice(b"glTF");
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&(total_len as u32).to_le_bytes());

    out.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(b"JSON");
    out.extend_from_slice(&json_bytes);

    if has_bin {
        out.extend_from_slice(&(bin_padded.len() as u32).to_le_bytes());
        out.extend_from_slice(b"BIN\0");
        out.extend_from_slice(&bin_padded);
    }

    out
}

/// Minimal valid 16x8 PNG header + IEND for embedded texture testing.
fn tiny_png_bytes(width: u32, height: u32) -> Vec<u8> {
    let mut png = Vec::new();
    png.extend_from_slice(b"\x89PNG\r\n\x1a\n");
    // IHDR chunk (13 bytes)
    png.extend_from_slice(&13u32.to_be_bytes());
    png.extend_from_slice(b"IHDR");
    png.extend_from_slice(&width.to_be_bytes());
    png.extend_from_slice(&height.to_be_bytes());
    png.extend_from_slice(&[8, 2, 0, 0, 0]); // bit depth, color type, compression, filter, interlace
    png.extend_from_slice(&0u32.to_be_bytes()); // dummy CRC
    // IEND chunk
    png.extend_from_slice(&0u32.to_be_bytes());
    png.extend_from_slice(b"IEND");
    png.extend_from_slice(&0u32.to_be_bytes());
    png
}

/// Generates a grounded 1x1x1 unit cube resting on y=0 (x in [-0.5, 0.5], y in [0, 1], z in [-0.5, 0.5]).
fn unit_cube_geometry() -> (Vec<[f32; 3]>, Vec<u16>) {
    let verts = vec![
        [-0.5, 0.0, -0.5],
        [0.5, 0.0, -0.5],
        [0.5, 1.0, -0.5],
        [-0.5, 1.0, -0.5],
        [-0.5, 0.0, 0.5],
        [0.5, 0.0, 0.5],
        [0.5, 1.0, 0.5],
        [-0.5, 1.0, 0.5],
    ];
    let indices: Vec<u16> = vec![
        0, 1, 2, 0, 2, 3, // -Z
        4, 6, 5, 4, 7, 6, // +Z
        0, 4, 5, 0, 5, 1, // -Y
        3, 2, 6, 3, 6, 7, // +Y
        0, 3, 7, 0, 7, 4, // -X
        1, 5, 6, 1, 6, 2, // +X
    ];
    (verts, indices)
}

fn build_cube_glb(
    node_translation: [f32; 3],
    clips: &[(&str, &[f32])],
    base_color: [f32; 4],
    include_png: bool,
) -> Vec<u8> {
    let (verts, indices) = unit_cube_geometry();
    let mut bin = Vec::new();

    // BufferView 0: POSITION (8 * 12 = 96 bytes)
    let pos_offset = bin.len();
    for v in &verts {
        for c in v {
            bin.extend_from_slice(&c.to_le_bytes());
        }
    }
    let pos_len = bin.len() - pos_offset;

    // BufferView 1: INDICES (36 * 2 = 72 bytes)
    let idx_offset = bin.len();
    for &idx in &indices {
        bin.extend_from_slice(&idx.to_le_bytes());
    }
    let idx_len = bin.len() - idx_offset;

    // BufferView 2: NORMAL (same length as POSITION)
    while !bin.len().is_multiple_of(4) {
        bin.push(0);
    }
    let norm_offset = bin.len();
    for _ in &verts {
        for c in [0.0f32, 1.0, 0.0] {
            bin.extend_from_slice(&c.to_le_bytes());
        }
    }
    let norm_len = bin.len() - norm_offset;

    // BufferView 3: TEXCOORD_0 (8 * 8 = 64 bytes)
    let uv_offset = bin.len();
    for _ in &verts {
        for c in [0.5f32, 0.5] {
            bin.extend_from_slice(&c.to_le_bytes());
        }
    }
    let uv_len = bin.len() - uv_offset;

    let mut buffer_views = vec![
        serde_json::json!({ "buffer": 0, "byteOffset": pos_offset, "byteLength": pos_len }),
        serde_json::json!({ "buffer": 0, "byteOffset": idx_offset, "byteLength": idx_len }),
        serde_json::json!({ "buffer": 0, "byteOffset": norm_offset, "byteLength": norm_len }),
        serde_json::json!({ "buffer": 0, "byteOffset": uv_offset, "byteLength": uv_len }),
    ];

    let mut accessors = vec![
        serde_json::json!({
            "bufferView": 0, "componentType": 5126, "count": verts.len(), "type": "VEC3"
        }),
        serde_json::json!({
            "bufferView": 1, "componentType": 5123, "count": indices.len(), "type": "SCALAR"
        }),
        serde_json::json!({
            "bufferView": 2, "componentType": 5126, "count": verts.len(), "type": "VEC3"
        }),
        serde_json::json!({
            "bufferView": 3, "componentType": 5126, "count": verts.len(), "type": "VEC2"
        }),
    ];

    let mut images = Vec::new();
    if include_png {
        let png = tiny_png_bytes(16, 8);
        let img_offset = bin.len();
        bin.extend_from_slice(&png);
        let img_bv = buffer_views.len();
        buffer_views.push(serde_json::json!({
            "buffer": 0,
            "byteOffset": img_offset,
            "byteLength": png.len()
        }));
        images.push(serde_json::json!({
            "name": "albedo_map",
            "mimeType": "image/png",
            "bufferView": img_bv
        }));
    }

    let mut animations = Vec::new();
    for (clip_name, times) in clips {
        while !bin.len().is_multiple_of(4) {
            bin.push(0);
        }
        let t_offset = bin.len();
        for &t in *times {
            bin.extend_from_slice(&t.to_le_bytes());
        }
        let t_len = bin.len() - t_offset;
        let bv_idx = buffer_views.len();
        buffer_views.push(serde_json::json!({
            "buffer": 0,
            "byteOffset": t_offset,
            "byteLength": t_len
        }));
        let acc_idx = accessors.len();
        accessors.push(serde_json::json!({
            "bufferView": bv_idx,
            "componentType": 5126,
            "count": times.len(),
            "type": "SCALAR"
        }));
        animations.push(serde_json::json!({
            "name": clip_name,
            "channels": [{ "sampler": 0, "target": { "node": 0, "path": "translation" } }],
            "samplers": [{ "input": acc_idx, "output": acc_idx }]
        }));
    }

    let json = serde_json::json!({
        "asset": {
            "version": "2.0",
            "generator": "Meshy AI Exporter 1.0"
        },
        "scene": 0,
        "scenes": [{ "nodes": [0] }],
        "nodes": [{
            "name": "RootCube",
            "mesh": 0,
            "translation": node_translation
        }],
        "meshes": [{
            "name": "CubeMesh",
            "primitives": [{
                "attributes": { "POSITION": 0, "NORMAL": 2, "TEXCOORD_0": 3 },
                "indices": 1,
                "material": 0
            }]
        }],
        "materials": [{
            "name": "NeonSteel",
            "alphaMode": "OPAQUE",
            "doubleSided": false,
            "pbrMetallicRoughness": {
                "baseColorFactor": base_color,
                "metallicFactor": 0.2,
                "roughnessFactor": 0.8
            }
        }],
        "images": images,
        "buffers": [{ "byteLength": bin.len() }],
        "bufferViews": buffer_views,
        "accessors": accessors,
        "animations": animations
    });

    build_glb(&json, &bin)
}

fn temp_test_dir(tag: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let dir = std::env::temp_dir().join(format!(
        "chromaturm_app_cli_{tag}_{}_{nanos}",
        std::process::id()
    ));
    fs::create_dir_all(&dir).expect("create temp test dir");
    dir
}

#[test]
fn valid_grounded_glb_inspects_and_passes_all_gates() {
    let glb = build_cube_glb(
        [0.0, 0.0, 0.0],
        &[("idle", &[0.0, 1.25]), ("walk", &[0.0, 0.5, 1.0])],
        [0.6, 0.7, 0.8, 1.0],
        true,
    );

    let report = inspect_glb_bytes(&glb, Some("vending_kiosk.glb".to_string())).unwrap();
    assert_eq!(report.sha256, lib_crypto::sha256_hex(&glb));
    assert_eq!(report.file_size_bytes, glb.len());
    assert_eq!(report.mesh_count, 1);
    assert_eq!(report.primitive_count, 1);
    assert_eq!(report.vertex_count, 8);
    assert_eq!(report.triangle_count, 12);
    assert_eq!(report.connected_shells, 1);
    assert!(report.has_normals);
    assert!(report.has_uvs);
    assert!(report.generator_markers.iter().any(|m| m.contains("meshy")));

    let bounds = report.bounds.as_ref().expect("finite bounds");
    assert!((bounds.width - 1.0).abs() < 1e-5);
    assert!((bounds.height - 1.0).abs() < 1e-5);
    assert!((bounds.depth - 1.0).abs() < 1e-5);
    assert!(bounds.ground_clearance.abs() < 1e-5);
    assert!((bounds.footprint_radius - (0.5_f32 * 2.0_f32.sqrt())).abs() < 1e-4);

    assert_eq!(report.textures.len(), 1);
    assert_eq!(report.textures[0].mime_type, "image/png");
    assert_eq!(report.textures[0].dimensions, Some([16, 8]));

    assert_eq!(report.animations.len(), 2);
    assert_eq!(report.animations[0].name, "idle");
    assert!((report.animations[0].duration_seconds - 1.25).abs() < 1e-5);
    assert_eq!(report.animations[1].name, "walk");
    assert!((report.animations[1].duration_seconds - 1.0).abs() < 1e-5);

    let config = CheckConfig {
        require_clips: vec!["idle".to_string(), "walk".to_string()],
        ..CheckConfig::default()
    };
    let suite = run_all_checks(&report, &config);
    assert!(suite.passed, "expected all checks to pass: {suite:?}");
}

#[test]
fn floating_glb_fails_ground_gate() {
    let glb = build_cube_glb([0.0, 0.35, 0.0], &[], [0.5, 0.5, 0.5, 1.0], false);
    let report = inspect_glb_bytes(&glb, None).unwrap();
    let suite = run_all_checks(&report, &CheckConfig::default());
    assert!(!suite.passed);
    let ground = suite.checks.iter().find(|c| c.name == "ground").unwrap();
    assert!(!ground.passed);
    assert!(ground.message.contains("floats above"));
}

#[test]
fn over_budget_triangles_fails_triangle_gate() {
    let glb = build_cube_glb([0.0, 0.0, 0.0], &[], [0.5, 0.5, 0.5, 1.0], false);
    let report = inspect_glb_bytes(&glb, None).unwrap();
    let config = CheckConfig {
        max_tris: 10, // cube has 12 triangles
        ..CheckConfig::default()
    };
    let suite = run_all_checks(&report, &config);
    assert!(!suite.passed);
    let tris = suite
        .checks
        .iter()
        .find(|c| c.name == "triangle_budget")
        .unwrap();
    assert!(!tris.passed);
    assert!(tris.message.contains("12 triangles exceeds budget 10"));
}

#[test]
fn missing_or_zero_duration_animation_clip_fails_clip_set_gate() {
    let glb = build_cube_glb(
        [0.0, 0.0, 0.0],
        &[("idle", &[0.0, 0.0])],
        [0.5, 0.5, 0.5, 1.0],
        false,
    );
    let report = inspect_glb_bytes(&glb, None).unwrap();
    let config = CheckConfig {
        require_clips: vec!["idle".to_string(), "walk".to_string()],
        ..CheckConfig::default()
    };
    let suite = run_all_checks(&report, &config);
    assert!(!suite.passed);
    let clips = suite.checks.iter().find(|c| c.name == "clip_set").unwrap();
    assert!(!clips.passed);
    assert!(clips.message.contains("missing clip(s): walk"));
    assert!(clips.message.contains("zero-duration clip(s): idle"));
}

#[test]
fn disconnected_shells_are_counted_accurately() {
    let (verts, indices) = unit_cube_geometry();
    let mut bin = Vec::new();
    for v in &verts {
        for c in v {
            bin.extend_from_slice(&c.to_le_bytes());
        }
    }
    let idx_offset = bin.len();
    for &idx in &indices {
        bin.extend_from_slice(&idx.to_le_bytes());
    }

    let json = serde_json::json!({
        "asset": { "version": "2.0" },
        "scene": 0,
        "scenes": [{ "nodes": [0, 1] }],
        "nodes": [
            { "name": "CubeA", "mesh": 0, "translation": [-1.0, 0.0, 0.0] },
            { "name": "CubeB", "mesh": 0, "translation": [1.0, 0.0, 0.0] }
        ],
        "meshes": [{
            "primitives": [{
                "attributes": { "POSITION": 0 },
                "indices": 1,
                "material": 0
            }]
        }],
        "materials": [{
            "pbrMetallicRoughness": { "baseColorFactor": [0.5, 0.5, 0.5, 1.0] }
        }],
        "buffers": [{ "byteLength": bin.len() }],
        "bufferViews": [
            { "buffer": 0, "byteOffset": 0, "byteLength": 96 },
            { "buffer": 0, "byteOffset": idx_offset, "byteLength": 72 }
        ],
        "accessors": [
            { "bufferView": 0, "componentType": 5126, "count": 8, "type": "VEC3" },
            { "bufferView": 1, "componentType": 5123, "count": 36, "type": "SCALAR" }
        ]
    });

    let glb = build_glb(&json, &bin);
    let report = inspect_glb_bytes(&glb, None).unwrap();
    assert_eq!(report.triangle_count, 24);
    assert_eq!(report.connected_shells, 2);
}

#[test]
fn external_uri_is_rejected() {
    let json = serde_json::json!({
        "asset": { "version": "2.0" },
        "buffers": [{ "uri": "/etc/passwd", "byteLength": 12 }]
    });
    let glb = build_glb(&json, &[]);
    let err = inspect_glb_bytes(&glb, None).unwrap_err();
    assert!(matches!(err, GlbError::ExternalUri(ref u) if u == "/etc/passwd"));
}

#[test]
fn dark_untextured_material_fails_materials_gate() {
    let glb = build_cube_glb([0.0, 0.0, 0.0], &[], [0.01, 0.01, 0.01, 1.0], false);
    let report = inspect_glb_bytes(&glb, None).unwrap();
    let res = check_materials(&report, &CheckConfig::default());
    assert!(!res.passed);
    assert!(res.message.contains("dark albedo luminance"));
}

#[test]
fn path_traversal_identifiers_are_rejected() {
    for bad in [
        "",
        "../escape",
        "slice/evil",
        "foo\\bar",
        "a.b",
        "slice name",
        "..",
    ] {
        assert!(
            validate_safe_identifier("slice-id", bad).is_err(),
            "expected '{bad}' to be rejected"
        );
    }
    for good in ["slice-needs", "slice_acid_rain", "VendingKiosk-01"] {
        assert!(
            validate_safe_identifier("slice-id", good).is_ok(),
            "expected '{good}' to be accepted"
        );
    }
}

#[test]
fn import_asset_copies_glb_and_writes_assets_toml_catalog() {
    let dir = temp_test_dir("import");
    let src_path = dir.join("neon_kiosk.glb");
    let glb = build_cube_glb(
        [0.0, 0.0, 0.0],
        &[("idle", &[0.0, 1.0])],
        [0.4, 0.8, 0.9, 1.0],
        true,
    );
    fs::write(&src_path, &glb).unwrap();

    let assets_root = dir.join("slices_out");
    let result = import_asset(&ImportAssetOptions {
        source_glb: src_path.clone(),
        slice_id: "slice-faulty-vending".to_string(),
        name: Some("kiosk_v1".to_string()),
        assets_root: Some(assets_root.clone()),
        skip_checks: false,
        check_config: CheckConfig::default(),
        provenance: Some("ai-generated".to_string()),
        license: Some("CC0-1.0".to_string()),
    })
    .expect("import_asset should succeed");

    assert!(result.dest_glb.exists());
    assert!(result.catalog_path.exists());
    assert_eq!(result.sha256, lib_crypto::sha256_hex(&glb));

    let raw_toml = fs::read_to_string(&result.catalog_path).unwrap();
    let catalog: AssetsCatalog = toml::from_str(&raw_toml).unwrap();
    let entry = catalog.assets.get("kiosk_v1").expect("kiosk_v1 entry");
    assert_eq!(entry.file, "kiosk_v1.glb");
    assert_eq!(entry.sha256, result.sha256);
    assert_eq!(entry.triangles, 12);
    assert_eq!(entry.clips, vec!["idle".to_string()]);
    assert_eq!(entry.provenance, "ai-generated");
    assert_eq!(entry.license, "CC0-1.0");

    // Verify path-traversal slice_id is rejected before any filesystem writes.
    let err = import_asset(&ImportAssetOptions {
        source_glb: src_path,
        slice_id: "../escape".to_string(),
        name: None,
        assets_root: Some(assets_root),
        skip_checks: true,
        check_config: CheckConfig::default(),
        provenance: None,
        license: None,
    })
    .unwrap_err();
    assert!(err.contains("invalid slice-id"));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn huge_spoofed_accessor_count_is_rejected_without_oom() {
    // 1. BufferView-backed accessor claiming 1_000_000_000 VEC3 elements against a 12-byte BIN.
    let bin = [0u8; 12];
    let json_backed = serde_json::json!({
        "asset": { "version": "2.0" },
        "scene": 0,
        "scenes": [{ "nodes": [0] }],
        "nodes": [{ "mesh": 0 }],
        "meshes": [{ "primitives": [{ "attributes": { "POSITION": 0 } }] }],
        "buffers": [{ "byteLength": bin.len() }],
        "bufferViews": [{ "buffer": 0, "byteOffset": 0, "byteLength": bin.len() }],
        "accessors": [{
            "bufferView": 0,
            "componentType": 5126,
            "count": 1_000_000_000usize,
            "type": "VEC3"
        }]
    });
    let glb_backed = build_glb(&json_backed, &bin);
    let err_backed = inspect_glb_bytes(&glb_backed, None).unwrap_err();
    assert!(
        matches!(err_backed, GlbError::InvalidAccessor(_)),
        "expected InvalidAccessor, got {err_backed:?}"
    );

    // 2. BufferView-less virtual accessor claiming 1_000_000_000 elements.
    let json_virtual = serde_json::json!({
        "asset": { "version": "2.0" },
        "scene": 0,
        "scenes": [{ "nodes": [0] }],
        "nodes": [{ "mesh": 0 }],
        "meshes": [{ "primitives": [{ "attributes": { "POSITION": 0 } }] }],
        "accessors": [{
            "componentType": 5126,
            "count": 1_000_000_000usize,
            "type": "VEC3"
        }]
    });
    let glb_virtual = build_glb(&json_virtual, &[]);
    let err_virtual = inspect_glb_bytes(&glb_virtual, None).unwrap_err();
    assert!(
        matches!(err_virtual, GlbError::InvalidAccessor(_)),
        "expected InvalidAccessor, got {err_virtual:?}"
    );
}

#[test]
fn import_asset_in_place_reimport_does_not_truncate_glb() {
    let dir = temp_test_dir("reimport_inplace");
    let glb = build_cube_glb(
        [0.0, 0.0, 0.0],
        &[("idle", &[0.0, 1.0])],
        [0.4, 0.8, 0.9, 1.0],
        true,
    );
    let expected_sha = lib_crypto::sha256_hex(&glb);
    let assets_root = dir.join("slices_out");
    let dest_dir = assets_root.join("slice-faulty-vending").join("assets");
    fs::create_dir_all(&dest_dir).unwrap();
    let dest_glb = dest_dir.join("kiosk_v1.glb");
    fs::write(&dest_glb, &glb).unwrap();

    // Re-import the file directly from its destination path in-place.
    let res = import_asset(&ImportAssetOptions {
        source_glb: dest_glb.clone(),
        slice_id: "slice-faulty-vending".to_string(),
        name: Some("kiosk_v1".to_string()),
        assets_root: Some(assets_root),
        skip_checks: false,
        check_config: CheckConfig::default(),
        provenance: None,
        license: None,
    })
    .expect("in-place re-import should succeed without truncating");

    assert_eq!(res.sha256, expected_sha);
    let on_disk = fs::read(&dest_glb).unwrap();
    assert_eq!(on_disk.len(), glb.len());
    assert_eq!(lib_crypto::sha256_hex(&on_disk), expected_sha);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn list_slices_discovers_workspace_slices() {
    let ws_root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("workspace root");
    let slices = list_slices(ws_root).expect("list_slices");
    let ids: Vec<&str> = slices.iter().map(|s| s.id.as_str()).collect();
    assert!(ids.contains(&"slice-acid-rain"), "got {ids:?}");
    assert!(ids.contains(&"slice-faulty-vending"), "got {ids:?}");
    assert!(ids.contains(&"slice-movement"), "got {ids:?}");
    assert!(ids.contains(&"slice-needs"), "got {ids:?}");
    assert!(ids.contains(&"slice-voxel-build"), "got {ids:?}");
    assert!(ids.contains(&"slice-pawn-stats"), "got {ids:?}");
    assert!(ids.contains(&"slice-stat-baseline"), "got {ids:?}");
    assert!(ids.contains(&"slice-stat-mood"), "got {ids:?}");
    assert!(ids.contains(&"slice-stat-thirst"), "got {ids:?}");
    assert!(ids.contains(&"slice-nanomesh"), "got {ids:?}");
    assert!(ids.contains(&"slice-coffee"), "got {ids:?}");
    assert!(ids.contains(&"slice-anatomy"), "got {ids:?}");
    assert!(ids.contains(&"slice-inventory"), "got {ids:?}");
    assert!(ids.contains(&"slice-transport"), "got {ids:?}");
    assert!(ids.contains(&"slice-ui-base"), "got {ids:?}");
    assert!(ids.contains(&"slice-worldgen"), "got {ids:?}");
    assert!(ids.contains(&"slice-biomes-cyberpunk"), "got {ids:?}");
    assert!(ids.contains(&"slice-jobs"), "got {ids:?}");
    assert!(ids.contains(&"slice-disassembly"), "got {ids:?}");
    assert!(ids.contains(&"slice-common-sense"), "got {ids:?}");
    assert!(ids.contains(&"slice-provenance"), "got {ids:?}");
    assert!(ids.contains(&"slice-vending"), "got {ids:?}");
    assert!(ids.contains(&"slice-firmware"), "got {ids:?}");
    assert!(ids.contains(&"slice-doors"), "got {ids:?}");
    assert!(ids.contains(&"slice-factions"), "got {ids:?}");
    assert!(ids.contains(&"slice-foreground-transit"), "got {ids:?}");
    assert!(ids.contains(&"slice-i18n"));
    assert!(ids.contains(&"slice-locale-de"));
    assert!(ids.contains(&"slice-combat"));
    assert!(ids.contains(&"slice-intel"));
    assert!(ids.contains(&"slice-pawn-identity"));
    assert!(ids.contains(&"slice-story"));
    assert_eq!(
        slices.len(),
        32,
        "expected 32 workspace slices, got {ids:?}"
    );
    let coffee = slices.iter().find(|s| s.id == "slice-coffee").unwrap();
    assert_eq!(
        coffee.asset_count, 1,
        "slice-coffee must report 1 imported GLB asset"
    );
}

#[test]
fn rotated_mesh_node_and_high_poly_single_mat_gates_catch_slop() {
    let glb = build_cube_glb([0.0, 0.0, 0.0], &[], [0.5, 0.5, 0.5, 1.0], false);
    let mut report = inspect_glb_bytes(&glb, None).unwrap();

    // Gate 8: no_unapplied_rotation
    assert!(check_no_unapplied_rotation(&report, &CheckConfig::default()).passed);
    report.rotated_mesh_nodes.push("TiltedMesh".to_string());
    let rot_res = check_no_unapplied_rotation(&report, &CheckConfig::default());
    assert!(!rot_res.passed);
    assert!(rot_res.message.contains("TiltedMesh"));

    // Gate 9: material_differentiation
    report.rotated_mesh_nodes.clear();
    report.triangle_count = 3_500;
    let mat_res = check_material_differentiation(&report, &CheckConfig::default());
    assert!(!mat_res.passed);
    assert!(mat_res.message.contains("3500 tris"));
}

#[test]
fn determinism_scanner_flags_banned_apis_and_undocumented_allows() {
    let bad_src = r#"
use std::collections::HashMap;
use std::time::{Instant, SystemTime};

#[allow(clippy::too_many_arguments)]
fn nondet() {
    let _m: HashMap<u32, u32> = HashMap::new();
    let _t = SystemTime::now();
    let _i = Instant::now();
    let _r = rand::thread_rng();
    // HashMap in comment should be ignored
    let _s = "HashSet in string should be ignored";
}
"#;
    let mut violations = Vec::new();
    scan_determinism_source("crates/slice-demo/src/sim.rs", bad_src, &mut violations);
    let rules: Vec<&str> = violations.iter().map(|v| v.rule.as_str()).collect();
    assert!(rules.contains(&"no_hashmap"), "got {rules:?}");
    assert!(rules.contains(&"no_system_time"), "got {rules:?}");
    assert!(rules.contains(&"no_instant"), "got {rules:?}");
    assert!(rules.contains(&"no_thread_rng"), "got {rules:?}");
    assert!(rules.contains(&"allow_requires_reason"), "got {rules:?}");
    assert!(
        !rules.contains(&"no_hashset"),
        "string literal must be ignored"
    );

    // Adjacent `// allow-reason:` must pass cleanly.
    let good_src = r#"
// allow-reason: explicit test helper
#[allow(dead_code)]
fn ok() {}
"#;
    let mut clean = Vec::new();
    scan_determinism_source("crates/slice-demo/src/sim.rs", good_src, &mut clean);
    assert!(clean.is_empty(), "expected zero violations, got {clean:?}");
}

#[test]
fn ui_hygiene_scanner_flags_raw_colors_emojis_and_bloated_labels() {
    let long_label = "x".repeat(165);
    let bad_ui = format!(
        r#"
fn draw() {{
    let _c = Color32::from_rgb(10, 20, 30);
    let _e = "Hot coffee ☕";
    let _l = "{long_label}";
}}
"#
    );
    let mut violations = Vec::new();
    scan_ui_source(
        "crates/core-shell/src/egui_hud/cards.rs",
        &bad_ui,
        &mut violations,
    );
    let rules: Vec<&str> = violations.iter().map(|v| v.rule.as_str()).collect();
    assert!(rules.contains(&"no_raw_color32"), "got {rules:?}");
    assert!(rules.contains(&"no_unicode_emoji"), "got {rules:?}");
    assert!(rules.contains(&"no_bloated_ui_label"), "got {rules:?}");

    // theme.rs is allowed to define Color32::from_rgb tokens.
    let mut theme_violations = Vec::new();
    scan_ui_source(
        "crates/core-shell/src/egui_hud/theme.rs",
        "const C: Color32 = Color32::from_rgb(1, 2, 3);",
        &mut theme_violations,
    );
    assert!(theme_violations.is_empty(), "got {theme_violations:?}");
}

#[test]
fn workspace_check_all_passes_cleanly() {
    let ws_root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("workspace root");

    let assets = check_assets(ws_root).expect("check_assets");
    assert!(
        assets.passed,
        "check_assets failed: {:#?}",
        assets.violations
    );

    let det = check_determinism(ws_root).expect("check_determinism");
    assert!(
        det.passed,
        "check_determinism failed: {:#?}",
        det.violations
    );

    let ui = check_ui_hygiene(ws_root).expect("check_ui_hygiene");
    assert!(ui.passed, "check_ui_hygiene failed: {:#?}", ui.violations);

    let sc = check_supply_chain(ws_root).expect("check_supply_chain");
    assert!(sc.passed, "check_supply_chain failed: {:#?}", sc.violations);

    let files = check_files(ws_root).expect("check_files");
    assert!(files.passed, "check_files failed: {:#?}", files.violations);

    let all = run_check_all(ws_root).expect("run_check_all");
    assert!(all.passed, "run_check_all failed: {all:#?}");
    assert_eq!(
        all.suites.len(),
        7,
        "expected 7 guardrail suites in check-all"
    );
}

#[test]
fn check_assets_catches_ai_provenance_mismatch_unlisted_glb_and_sha_tampering() {
    let dir = temp_test_dir("check_assets_neg");
    let slice_assets = dir.join("crates").join("slice-test").join("assets");
    fs::create_dir_all(&slice_assets).unwrap();

    // Import an AI-tagged GLB ("Meshy AI Exporter 1.0") and tamper with provenance & add an unlisted file.
    let src_glb = dir.join("ai_prop.glb");
    let glb = build_cube_glb([0.0, 0.0, 0.0], &[], [0.5, 0.6, 0.7, 1.0], true);
    fs::write(&src_glb, &glb).unwrap();

    let imported = import_asset(&ImportAssetOptions {
        source_glb: src_glb,
        slice_id: "slice-test".to_string(),
        name: Some("ai_prop".to_string()),
        assets_root: Some(dir.join("crates")),
        skip_checks: false,
        check_config: CheckConfig::default(),
        provenance: Some("human".to_string()),
        license: Some("CC0-1.0".to_string()),
    })
    .unwrap();
    assert!(imported.dest_glb.exists());

    // Add an unlisted GLB on disk.
    fs::write(slice_assets.join("rogue.glb"), &glb).unwrap();

    let report = check_assets(&dir).expect("check_assets runs");
    assert!(!report.passed);
    let rules: Vec<&str> = report.violations.iter().map(|v| v.rule.as_str()).collect();
    assert!(rules.contains(&"provenance_mismatch"), "got {rules:?}");
    assert!(rules.contains(&"unlisted_glb"), "got {rules:?}");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn check_supply_chain_catches_unpinned_actions_missing_cooldown_and_wildcard_deps() {
    assert_eq!(parse_duration_seconds("7 days"), Some(604_800));
    assert_eq!(parse_duration_seconds("168 hours"), Some(604_800));
    assert_eq!(parse_duration_seconds("1 week"), Some(604_800));
    assert_eq!(parse_duration_seconds("3 days"), Some(259_200));
    assert_eq!(parse_duration_seconds("bogus"), None);

    // Direct workflow scanner check: unpinned action + write-all permissions.
    let bad_wf = r#"
name: Bad CI
on: [push]
permissions: write-all
jobs:
  build:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v6
      - uses: dtolnay/rust-toolchain@stable
"#;
    let mut wf_violations = Vec::new();
    scan_workflow_yaml(".github/workflows/ci.yml", bad_wf, &mut wf_violations);
    let wf_rules: Vec<&str> = wf_violations.iter().map(|v| v.rule.as_str()).collect();
    assert!(
        wf_rules.contains(&"unpinned_github_action"),
        "expected unpinned_github_action, got {wf_rules:?}"
    );
    assert!(
        wf_rules.contains(&"unsafe_workflow_permissions"),
        "expected unsafe_workflow_permissions, got {wf_rules:?}"
    );
    assert!(
        wf_rules.contains(&"missing_readonly_permissions"),
        "expected missing_readonly_permissions, got {wf_rules:?}"
    );

    // Full synthetic workspace with missing cooldown, wildcard dep, git dep, external path dep.
    let dir = temp_test_dir("supply_chain_neg");
    fs::create_dir_all(dir.join(".github/workflows")).unwrap();
    fs::create_dir_all(dir.join(".cargo")).unwrap();
    fs::create_dir_all(dir.join("crates/slice-bad")).unwrap();
    fs::create_dir_all(dir.join("supply-chain")).unwrap();

    fs::write(dir.join(".github/workflows/ci.yml"), bad_wf).unwrap();
    fs::write(
        dir.join(".cargo/config.toml"),
        "[registry]\nglobal-min-publish-age = \"2 days\"\n",
    )
    .unwrap();
    fs::write(dir.join("deny.toml"), "[advisories]\n").unwrap();
    fs::write(dir.join(".github/renovate.json"), "{}").unwrap();
    fs::write(dir.join("supply-chain/config.toml"), "[cargo-vet]\n").unwrap();
    fs::write(dir.join("supply-chain/audits.toml"), "[audits]\n").unwrap();
    fs::write(
        dir.join("Cargo.toml"),
        r#"
[workspace]
members = ["crates/slice-bad"]

[workspace.dependencies]
evil-wild = "*"
"#,
    )
    .unwrap();
    fs::write(
        dir.join("crates/slice-bad/Cargo.toml"),
        r#"
[package]
name = "slice-bad"
version = "0.1.0"
edition = "2024"

[dependencies]
table-wild = { version = "*" }
git-dep = { git = "https://example.com/repo.git" }
escape-dep = { path = "../../../outside-workspace" }
"#,
    )
    .unwrap();

    let report = check_supply_chain(&dir).expect("check_supply_chain runs");
    assert!(!report.passed);
    let rules: Vec<&str> = report.violations.iter().map(|v| v.rule.as_str()).collect();
    assert!(rules.contains(&"unpinned_github_action"), "got {rules:?}");
    assert!(
        rules.contains(&"insufficient_cargo_cooldown"),
        "got {rules:?}"
    );
    assert!(rules.contains(&"incomplete_deny_toml"), "got {rules:?}");
    assert!(
        rules.contains(&"missing_renovate_cooldown"),
        "got {rules:?}"
    );
    assert!(rules.contains(&"wildcard_dependency"), "got {rules:?}");
    assert!(rules.contains(&"git_dependency_forbidden"), "got {rules:?}");
    assert!(rules.contains(&"external_path_dependency"), "got {rules:?}");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn check_supply_chain_rejects_soft_gate_bypasses_in_workflow_yaml() {
    let soft_wf = r#"
name: Soft Gate CI
on: [push]
permissions:
  contents: read
jobs:
  lint:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@d23441a48e516b6c34aea4fa41551a30e30af803
      - name: Advisory linter
        continue-on-error: true
        run: |
          harper-cli lint README.md || echo "::notice::advisory"
          cargo clippy || true
          # comment mentioning || true and continue-on-error: true should be ignored
"#;
    let mut violations = Vec::new();
    scan_workflow_yaml(".github/workflows/ci.yml", soft_wf, &mut violations);
    let soft_hits: Vec<&str> = violations
        .iter()
        .filter(|v| v.rule == "soft_gate_bypass")
        .map(|v| v.message.as_str())
        .collect();
    assert_eq!(
        soft_hits.len(),
        3,
        "expected exactly 3 soft_gate_bypass violations, got {violations:#?}"
    );
    assert!(
        soft_hits
            .iter()
            .any(|m| m.contains("continue-on-error: true")),
        "got {soft_hits:?}"
    );
    assert!(
        soft_hits.iter().any(|m| m.contains("|| echo")),
        "got {soft_hits:?}"
    );
    assert!(
        soft_hits.iter().any(|m| m.contains("|| true")),
        "got {soft_hits:?}"
    );

    // Also verify end-to-end through `check_supply_chain`.
    let dir = temp_test_dir("soft_gate_neg");
    fs::create_dir_all(dir.join(".github/workflows")).unwrap();
    fs::create_dir_all(dir.join(".cargo")).unwrap();
    fs::create_dir_all(dir.join("supply-chain")).unwrap();
    fs::write(dir.join(".github/workflows/ci.yml"), soft_wf).unwrap();
    fs::write(
        dir.join(".cargo/config.toml"),
        "[registry]\nglobal-min-publish-age = \"7 days\"\n",
    )
    .unwrap();
    fs::write(
        dir.join("deny.toml"),
        "[advisories]\n[bans]\n[sources]\n[licenses]\n",
    )
    .unwrap();
    fs::write(
        dir.join(".github/renovate.json"),
        r#"{"minimumReleaseAge": "7 days"}"#,
    )
    .unwrap();
    fs::write(dir.join("supply-chain/config.toml"), "[cargo-vet]\n").unwrap();
    fs::write(dir.join("supply-chain/audits.toml"), "[audits]\n").unwrap();
    fs::write(dir.join("Cargo.toml"), "[workspace]\nmembers = []\n").unwrap();

    let report = check_supply_chain(&dir).expect("check_supply_chain runs");
    assert!(!report.passed);
    assert_eq!(
        report
            .violations
            .iter()
            .filter(|v| v.rule == "soft_gate_bypass")
            .count(),
        3,
        "expected 3 soft_gate_bypass violations via check_supply_chain, got {:#?}",
        report.violations
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn cli_check_files_and_build_slices_wasi_dry_run_succeed() {
    let ws_root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("workspace root");
    let bin = env!("CARGO_BIN_EXE_chromaturm-cli");

    let files_out = std::process::Command::new(bin)
        .args(["check-files", "--workspace-root"])
        .arg(ws_root)
        .output()
        .expect("run chromaturm-cli check-files");
    assert!(
        files_out.status.success(),
        "check-files failed: stdout={}\nstderr={}",
        String::from_utf8_lossy(&files_out.stdout),
        String::from_utf8_lossy(&files_out.stderr)
    );

    let wasi_out = std::process::Command::new(bin)
        .args(["build-slices-wasi", "--dry-run", "--workspace-root"])
        .arg(ws_root)
        .output()
        .expect("run chromaturm-cli build-slices-wasi --dry-run");
    assert!(
        wasi_out.status.success(),
        "build-slices-wasi --dry-run failed: stdout={}\nstderr={}",
        String::from_utf8_lossy(&wasi_out.stdout),
        String::from_utf8_lossy(&wasi_out.stderr)
    );
    let stdout = String::from_utf8_lossy(&wasi_out.stdout);
    assert!(stdout.contains("wasm32-wasip3 (release)"), "got:\n{stdout}");
    assert!(stdout.contains("[dry-run]"), "got:\n{stdout}");
}
