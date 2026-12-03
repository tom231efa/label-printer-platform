//! Cross-stack schema v3 contract tests: validates every generated valid v3
//! fixture, asserts exact `extract_unified_asset_references` parity with the
//! frontend manifest, and verifies every invalid v3 fixture is rejected.
use label_printer_platform::editor_store_unified::{
    extract_unified_asset_references, validate_unified_document,
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Deserialize)]
struct V3Manifest {
    schema_version: i64,
    count: usize,
    fixtures: Vec<V3FixtureEntry>,
}

#[derive(Deserialize)]
struct V3FixtureEntry {
    file: String,
    source_kind: String,
    transform: String,
    color_mode: String,
    object_count: usize,
    group_count: usize,
    asset_references: Vec<String>,
}

#[derive(Deserialize)]
struct V3InvalidManifest {
    schema_version: i64,
    count: usize,
    fixtures: Vec<V3InvalidEntry>,
}

#[derive(Deserialize)]
struct V3InvalidEntry {
    id: String,
    file: String,
    reason: String,
}

fn fixture_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join("unified-editor")
}

fn collect_json_files(root: &Path, dir: &Path, out: &mut Vec<String>) {
    let mut entries: Vec<_> = fs::read_dir(dir)
        .unwrap_or_else(|e| panic!("failed to read {}: {e}", dir.display()))
        .map(|res| res.expect("dir entry"))
        .collect();
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let path = entry.path();
        if path.is_dir() {
            collect_json_files(root, &path, out);
        } else if path.extension().and_then(|s| s.to_str()) == Some("json") {
            let rel = path
                .strip_prefix(root)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            out.push(rel);
        }
    }
}

#[test]
fn all_generated_v3_contract_fixtures_pass_backend_validation_and_asset_extraction() {
    let v3_dir = fixture_root().join("v3");
    let manifest_raw =
        fs::read_to_string(v3_dir.join("manifest.json")).expect("read v3/manifest.json");
    let manifest: V3Manifest = serde_json::from_str(&manifest_raw).expect("parse v3/manifest.json");

    assert_eq!(manifest.schema_version, 3);
    assert_eq!(manifest.fixtures.len(), manifest.count);
    assert!(manifest.count >= 150, "expected >= 150 v3 fixtures");

    let mut disk_files = Vec::new();
    collect_json_files(&v3_dir, &v3_dir, &mut disk_files);
    disk_files.retain(|f| f != "manifest.json");
    disk_files.sort();

    let mut manifest_files: Vec<String> =
        manifest.fixtures.iter().map(|e| e.file.clone()).collect();
    manifest_files.sort();
    assert_eq!(
        disk_files, manifest_files,
        "unindexed or missing v3 JSON files"
    );

    let mut total_with_assets = 0usize;
    let mut saw_mono_converted_sticker = false;
    for entry in &manifest.fixtures {
        let raw = fs::read_to_string(v3_dir.join(&entry.file))
            .unwrap_or_else(|e| panic!("failed reading {}: {e}", entry.file));
        let doc: Value = serde_json::from_str(&raw)
            .unwrap_or_else(|e| panic!("failed parsing {}: {e}", entry.file));

        let summary = validate_unified_document(&doc).unwrap_or_else(|e| {
            panic!(
                "valid v3 fixture {} ({}/{}) rejected by backend: {e:#}",
                entry.file, entry.source_kind, entry.transform
            )
        });
        assert_eq!(summary["schema_version"], 3, "{}", entry.file);
        assert_eq!(summary["color_mode"], entry.color_mode, "{}", entry.file);
        assert_eq!(summary["objects"], entry.object_count, "{}", entry.file);
        assert_eq!(summary["groups"], entry.group_count, "{}", entry.file);

        let refs = extract_unified_asset_references(&doc);
        assert_eq!(
            refs, entry.asset_references,
            "asset_references drift in {}",
            entry.file
        );
        if !refs.is_empty() {
            total_with_assets += 1;
        }
        if entry.color_mode == "monochrome"
            && doc["objects"]
                .as_array()
                .is_some_and(|arr| arr.iter().any(|o| o["type"] == "sticker"))
        {
            saw_mono_converted_sticker = true;
        }
    }

    assert!(
        total_with_assets >= 10,
        "expected >= 10 fixtures with asset refs"
    );
    assert!(
        saw_mono_converted_sticker,
        "expected monochrome-converted sticker fixture coverage"
    );
}

#[test]
fn all_invalid_v3_contract_fixtures_are_rejected_by_backend() {
    let invalid_dir = fixture_root().join("v3-invalid");
    let manifest_raw = fs::read_to_string(invalid_dir.join("manifest.json"))
        .expect("read v3-invalid/manifest.json");
    let manifest: V3InvalidManifest =
        serde_json::from_str(&manifest_raw).expect("parse v3-invalid/manifest.json");

    assert_eq!(manifest.schema_version, 3);
    assert_eq!(manifest.fixtures.len(), manifest.count);
    assert!(manifest.count >= 40, "expected >= 40 invalid v3 fixtures");

    let mut disk_files = Vec::new();
    collect_json_files(&invalid_dir, &invalid_dir, &mut disk_files);
    disk_files.retain(|f| f != "manifest.json");
    disk_files.sort();

    let mut manifest_files: Vec<String> =
        manifest.fixtures.iter().map(|e| e.file.clone()).collect();
    manifest_files.sort();
    assert_eq!(
        disk_files, manifest_files,
        "unindexed or missing v3-invalid JSON files"
    );

    for entry in &manifest.fixtures {
        let raw = fs::read_to_string(invalid_dir.join(&entry.file))
            .unwrap_or_else(|e| panic!("failed reading {}: {e}", entry.file));
        let doc: Value = serde_json::from_str(&raw)
            .unwrap_or_else(|e| panic!("failed parsing {}: {e}", entry.file));

        assert!(
            validate_unified_document(&doc).is_err(),
            "invalid v3 fixture {} ({}) unexpectedly PASSED backend validation: {}",
            entry.id,
            entry.file,
            entry.reason
        );
    }
}

#[test]
fn unknown_extra_fields_are_ignored_and_unknown_symbol_id_is_rejected_by_catalog() {
    let sample_path = fixture_root().join("v3/synthetic/full-contract-v3.json");
    let raw = fs::read_to_string(&sample_path).expect("read synthetic/full-contract-v3.json");
    let mut doc: Value = serde_json::from_str(&raw).expect("parse synthetic fixture");

    // Forward-compatibility: unknown fields are ignored on both frontend and backend.
    doc["future_top_level_flag"] = json!(true);
    doc["canvas"]["future_canvas_hint"] = json!("v4");
    doc["objects"][0]["future_object_meta"] = json!({"tag": "experimental"});
    assert!(validate_unified_document(&doc).is_ok());

    // Server catalog layering: unknown symbol_id passes client syntax but is rejected on server.
    let sym = doc["objects"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|o| o["type"] == "symbol")
        .expect("synthetic fixture has symbol object");
    sym["symbol_id"] = json!("nonexistent-custom-symbol");
    assert!(validate_unified_document(&doc).is_err());
}

#[test]
fn shape_legacy_star_stroke_flag_is_optional_boolean() {
    let sample_path = fixture_root().join("v3/synthetic/full-contract-v3.json");
    let raw = fs::read_to_string(&sample_path).expect("read synthetic/full-contract-v3.json");
    let mut doc: Value = serde_json::from_str(&raw).expect("parse synthetic fixture");

    let shape_idx = doc["objects"]
        .as_array()
        .unwrap()
        .iter()
        .position(|o| o["type"] == "shape")
        .expect("synthetic fixture has shape object");

    doc["objects"][shape_idx]["legacy_star_stroke"] = json!(true);
    assert!(validate_unified_document(&doc).is_ok());

    doc["objects"][shape_idx]["legacy_star_stroke"] = json!(false);
    assert!(validate_unified_document(&doc).is_ok());

    doc["objects"][shape_idx]["legacy_star_stroke"] = json!("yes");
    assert!(validate_unified_document(&doc).is_err());

    doc["objects"][shape_idx]["legacy_star_stroke"] = Value::Null;
    assert!(validate_unified_document(&doc).is_err());
}

#[test]
fn text_and_datetime_auto_fit_flag_is_optional_boolean() {
    let sample_path = fixture_root().join("v3/synthetic/full-contract-v3.json");
    let raw = fs::read_to_string(&sample_path).expect("read synthetic/full-contract-v3.json");

    for target_type in ["text", "datetime"] {
        let mut doc: Value = serde_json::from_str(&raw).expect("parse synthetic fixture");
        let idx = doc["objects"]
            .as_array()
            .unwrap()
            .iter()
            .position(|o| o["type"] == target_type)
            .unwrap_or_else(|| panic!("synthetic fixture missing {target_type} object"));

        doc["objects"][idx]
            .as_object_mut()
            .unwrap()
            .remove("auto_fit");
        assert!(validate_unified_document(&doc).is_ok());

        doc["objects"][idx]["auto_fit"] = json!(true);
        assert!(validate_unified_document(&doc).is_ok());

        doc["objects"][idx]["auto_fit"] = json!(false);
        assert!(validate_unified_document(&doc).is_ok());

        for bad in [json!("yes"), json!(1), Value::Null, json!({})] {
            doc["objects"][idx]["auto_fit"] = bad;
            assert!(
                validate_unified_document(&doc).is_err(),
                "expected {target_type} invalid auto_fit to fail"
            );
        }

        doc["objects"][idx]["auto_fit"] = json!(true);
        doc["objects"][idx]["auto_fit_anchor"] = Value::Null;
        assert!(validate_unified_document(&doc).is_ok());

        doc["objects"][idx]["auto_fit_anchor"] = json!({"x_mm": 38.045, "y_mm": 10.0});
        assert!(validate_unified_document(&doc).is_ok());

        for bad_anchor in [
            json!("center"),
            json!(12),
            json!({"x_mm": 10.0}),
            json!({"x_mm": "10", "y_mm": 5.0}),
            json!({"x_mm": 20000.0, "y_mm": 5.0}),
        ] {
            doc["objects"][idx]["auto_fit_anchor"] = bad_anchor;
            assert!(
                validate_unified_document(&doc).is_err(),
                "expected {target_type} invalid auto_fit_anchor to fail"
            );
        }
    }
}
