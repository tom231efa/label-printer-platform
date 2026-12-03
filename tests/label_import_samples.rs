//! Local batch validation over external official label sample directories.
//! Ignored by default; run explicitly with `LABEL_IMPORT_SAMPLE_DIRS` (colon-separated paths)
//! and `-- --ignored --nocapture` to collect import coverage and warning distributions.
use label_printer_platform::{
    editor_store::{ResourceKind, validate_resource},
    label_import,
};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

fn walk_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            walk_files(&path, out);
        } else if path.is_file() {
            out.push(path);
        }
    }
}

fn classify_sample(path: &Path, bytes: &[u8]) -> Option<(&'static str, String)> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("sample")
        .to_owned();
    if ext == "lbx" {
        return Some(("brother_lbx", name));
    }
    if ext == "lbl" {
        return Some(("brother_lbl", name));
    }
    if ext == "leb" {
        return Some(("epson_leb", name));
    }
    if ext == "lea" {
        return Some(("epson_lea", name));
    }
    if ext == "xml" {
        if let Ok(s) = std::str::from_utf8(bytes) {
            if s.contains("http://schemas.brother.info/ptouch/2007/lbx/main") {
                return Some(("brother_lbx_xml", name));
            }
            if s.contains("LWLayoutTemplate") {
                return Some(("epson_layout_xml", name));
            }
        }
        return None;
    }
    // Unpacked archive entries may store LBX packages without a `.lbx` extension.
    if bytes.starts_with(b"PK\x03\x04")
        && let Ok(mut zip) = zip::ZipArchive::new(std::io::Cursor::new(bytes))
        && zip.by_name("label.xml").is_ok()
    {
        return Some(("brother_lbx", format!("{name}.lbx")));
    }
    None
}

#[test]
#[ignore = "requires local sample directories via LABEL_IMPORT_SAMPLE_DIRS"]
fn batch_import_local_samples() {
    let Ok(raw_dirs) = std::env::var("LABEL_IMPORT_SAMPLE_DIRS") else {
        println!("LABEL_IMPORT_SAMPLE_DIRS not set; skipping local sample batch check.");
        return;
    };
    let mut files = Vec::new();
    for part in raw_dirs.split(':').filter(|s| !s.trim().is_empty()) {
        let p = Path::new(part);
        if p.is_dir() {
            walk_files(p, &mut files);
        }
    }
    files.sort();

    let mut per_kind_total: BTreeMap<&str, usize> = BTreeMap::new();
    let mut per_kind_editable: BTreeMap<&str, usize> = BTreeMap::new();
    let mut per_kind_err: BTreeMap<&str, usize> = BTreeMap::new();
    let mut warning_counts: BTreeMap<(&str, String), usize> = BTreeMap::new();
    let mut obj_type_counts: BTreeMap<(&str, String), usize> = BTreeMap::new();
    let mut sample_errors: Vec<(String, String)> = Vec::new();

    for path in files {
        let Ok(bytes) = fs::read(&path) else {
            continue;
        };
        let Some((kind, synth_name)) = classify_sample(&path, &bytes) else {
            continue;
        };
        *per_kind_total.entry(kind).or_default() += 1;
        match label_import::identify(&synth_name, &bytes) {
            Ok(result) => {
                if result["editable"] == true {
                    let doc = &result["document"];
                    if let Err(err) = validate_resource(ResourceKind::Template, doc) {
                        *per_kind_err.entry(kind).or_default() += 1;
                        if sample_errors.len() < 20 {
                            sample_errors.push((synth_name, format!("validate_resource: {err}")));
                        }
                        continue;
                    }
                    *per_kind_editable.entry(kind).or_default() += 1;
                    if let Some(objs) = doc["objects"].as_array() {
                        for o in objs {
                            let t = o["type"].as_str().unwrap_or("unknown").to_owned();
                            *obj_type_counts.entry((kind, t)).or_default() += 1;
                        }
                    }
                }
                if let Some(warns) = result["warnings"].as_array() {
                    for w in warns {
                        if let Some(ws) = w.as_str() {
                            *warning_counts.entry((kind, ws.to_owned())).or_default() += 1;
                        }
                    }
                }
            }
            Err(err) => {
                *per_kind_err.entry(kind).or_default() += 1;
                if sample_errors.len() < 20 {
                    sample_errors.push((synth_name, err.to_string()));
                }
            }
        }
    }

    println!("=== Local Sample Batch Import Summary ===");
    for (kind, total) in &per_kind_total {
        let ok = per_kind_editable.get(kind).copied().unwrap_or(0);
        let err = per_kind_err.get(kind).copied().unwrap_or(0);
        println!("  {kind:20}: total={total:4} editable={ok:4} errors={err:4}");
    }
    println!("=== Imported Object Types ===");
    for ((kind, t), count) in &obj_type_counts {
        println!("  [{kind}] {t}: {count}");
    }
    println!("=== Warning Distribution ===");
    for ((kind, w), count) in &warning_counts {
        println!("  [{kind}] ({count:4}) {w}");
    }
    if !sample_errors.is_empty() {
        println!("=== Sample Errors (up to 20) ===");
        for (name, err) in &sample_errors {
            println!("  {name}: {err}");
        }
    }
    assert!(
        sample_errors.is_empty(),
        "batch import encountered {} errors",
        sample_errors.len()
    );
}
