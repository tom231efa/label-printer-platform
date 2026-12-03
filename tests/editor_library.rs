//! Symbol and frame objects: the backend accepts only identifiers of the built-in library, and the
//! embedded pack list matches the files beside the web client.
use label_printer_platform::{
    editor_library::{FRAME_IDS, SYMBOL_PACKS, symbol_ids},
    editor_store::{ResourceKind, validate_resource},
};
use serde_json::{Value, json};
use std::{collections::BTreeSet, fs};

fn template(object: Value) -> Value {
    let mut item =
        json!({"id": "o1", "x_mm": 1, "y_mm": 1, "width_mm": 8, "height_mm": 8, "rotation": 0});
    item.as_object_mut()
        .unwrap()
        .extend(object.as_object().unwrap().clone());
    json!({"schema_version": 1, "width_mm": 60, "height_mm": 12, "dpi": 360, "objects": [item]})
}

#[test]
fn every_symbol_pack_on_disk_is_embedded() {
    let on_disk: BTreeSet<String> = fs::read_dir("web")
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .filter_map(|name| {
            name.strip_prefix("symbols-")
                .and_then(|rest| rest.strip_suffix(".json"))
                .map(str::to_owned)
        })
        .collect();
    let embedded: BTreeSet<String> = SYMBOL_PACKS
        .iter()
        .map(|(name, _)| (*name).to_owned())
        .collect();
    assert_eq!(embedded, on_disk);
    assert!((120..=160).contains(&symbol_ids().len()));
    assert!((16..=20).contains(&FRAME_IDS.len()));
}

#[test]
fn symbol_objects_must_name_a_library_symbol() {
    for id in ["high-voltage", "ethernet-port", "circle-9"] {
        assert!(symbol_ids().contains(id));
        validate_resource(
            ResourceKind::Template,
            &template(json!({"type": "symbol", "symbol_id": id})),
        )
        .unwrap();
    }
    for bad in [
        json!({"type": "symbol", "symbol_id": "no-such-symbol"}),
        json!({"type": "symbol", "symbol_id": 3}),
        json!({"type": "symbol"}),
    ] {
        assert!(validate_resource(ResourceKind::Template, &template(bad)).is_err());
    }
}

#[test]
fn frame_objects_must_name_a_style_and_keep_sizes_in_range() {
    for id in FRAME_IDS {
        validate_resource(
            ResourceKind::Template,
            &template(json!({"type": "frame", "frame_id": id, "stroke_mm": 0.4, "corner_mm": 2})),
        )
        .unwrap();
    }
    validate_resource(
        ResourceKind::Template,
        &template(json!({"type": "frame", "frame_id": "single"})),
    )
    .unwrap();
    for bad in [
        json!({"type": "frame", "frame_id": "no-such-frame"}),
        json!({"type": "frame"}),
        json!({"type": "frame", "frame_id": "single", "stroke_mm": 5}),
        json!({"type": "frame", "frame_id": "single", "corner_mm": 0.1}),
        json!({"type": "frame", "frame_id": "single", "stroke_mm": "thin"}),
    ] {
        assert!(validate_resource(ResourceKind::Template, &template(bad)).is_err());
    }
}

#[test]
fn documents_without_library_objects_are_unchanged() {
    validate_resource(
        ResourceKind::Template,
        &template(json!({"type": "rect", "stroke_mm": 0.3})),
    )
    .unwrap();
    validate_resource(
        ResourceKind::Template,
        &template(json!({"type": "text", "text": "★"})),
    )
    .unwrap();
}
