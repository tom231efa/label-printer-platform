//! A decodable thumbnail prefix is not evidence that an editor project is a bitmap.
use image::{DynamicImage, ImageFormat, Rgb, RgbImage};
use label_printer_platform::label_import;
use std::io::Cursor;

fn thumbnail() -> Vec<u8> {
    let image = RgbImage::from_fn(16, 8, |x, _| Rgb([if x < 8 { 0 } else { 255 }; 3]));
    let mut bytes = Cursor::new(Vec::new());
    DynamicImage::ImageRgb8(image)
        .write_to(&mut bytes, ImageFormat::Bmp)
        .unwrap();
    bytes.into_inner()
}

#[test]
fn leb_thumbnail_and_observed_editor_marker_do_not_become_a_printable_bitmap() {
    let mut project = thumbnail();
    // Marker was observed in the provided Epson LEB binary samples. This test
    // deliberately retains a valid BMP prefix followed by a project-like tail.
    project.extend(
        "Label Editor D for Windows"
            .encode_utf16()
            .flat_map(u16::to_le_bytes),
    );
    project.extend_from_slice(b"fixture-native-object-tail");
    assert_eq!(image::guess_format(&project).unwrap(), ImageFormat::Bmp);
    assert!(image::load_from_memory(&project).is_ok());
    let result = label_import::identify("project.leb", &project).unwrap();
    assert_eq!(result["format"], "epson_leb");
    assert_eq!(result["identification"], "observed_binary_signature");
    assert_eq!(result["editable"], false);
    assert_eq!(result["supported"], false);
    assert!(result["document"].is_null());
    assert!(result.get("width_px").is_none());
    assert!(
        result["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|warning| warning.as_str().unwrap().contains("暂不支持 LEB"))
    );
}

#[test]
fn leb_extension_without_editor_marker_stays_unverified_while_real_bmp_is_an_image() {
    let bmp = thumbnail();
    let unverified = label_import::identify("unverified.LEB", &bmp).unwrap();
    assert_eq!(unverified["format"], "epson_leb");
    assert_eq!(unverified["identification"], "extension_only");
    assert_eq!(unverified["supported"], false);
    assert_eq!(unverified["editable"], false);
    let image = label_import::identify("thumbnail.bmp", &bmp).unwrap();
    assert_eq!(image["format"], "bmp");
    assert_eq!(image["supported"], true);
    assert_eq!(image["editable"], false);
    assert_eq!(image["width_px"], 16);
    assert_eq!(image["height_px"], 8);
}
