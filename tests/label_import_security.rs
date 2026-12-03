//! Security and robustness tests for official label file import:
//! ZIP bombs, path traversal, encryption flags, XML DTD/PI/entity/depth limits,
//! corrupt/malicious binary LEB/LEA streams, bogus archive counts, and object limits.
use image::{DynamicImage, ImageFormat, Rgb, RgbImage};
use label_printer_platform::label_import;
use std::io::{Cursor, Write};
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

fn tiny_bmp() -> Vec<u8> {
    let img = RgbImage::from_fn(8, 8, |_, _| Rgb([255, 255, 255]));
    let mut cur = Cursor::new(Vec::new());
    DynamicImage::ImageRgb8(img)
        .write_to(&mut cur, ImageFormat::Bmp)
        .unwrap();
    cur.into_inner()
}

fn zip_with(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut cur = Cursor::new(Vec::new());
    {
        let mut zw = ZipWriter::new(&mut cur);
        let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        for (name, data) in entries {
            zw.start_file(*name, opts).unwrap();
            zw.write_all(data).unwrap();
        }
        zw.finish().unwrap();
    }
    cur.into_inner()
}

#[test]
fn lbx_zip_rejects_path_traversal_duplicates_entry_flood_encryption_and_bombs() {
    // 1. Path traversal entry name
    let traversal = zip_with(&[("../evil.xml", b"<x/>"), ("label.xml", b"<x/>")]);
    assert!(label_import::identify("trav.lbx", &traversal).is_err());

    // 2. Duplicate normalized entry names
    let dup = zip_with(&[("label.xml", b"<x/>"), ("./label.xml", b"<x/>")]);
    assert!(label_import::identify("dup.lbx", &dup).is_err());

    // 3. Too many entries (>500)
    let mut cur = Cursor::new(Vec::new());
    {
        let mut zw = ZipWriter::new(&mut cur);
        let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
        for i in 0..505 {
            zw.start_file(format!("f{i}.txt"), opts).unwrap();
            zw.write_all(b"x").unwrap();
        }
        zw.finish().unwrap();
    }
    assert!(label_import::identify("many.lbx", &cur.into_inner()).is_err());

    // 4. Single entry > 16 MiB (highly compressible zeros -> tiny ZIP, huge expanded size)
    let big_entry = vec![b'0'; 17 * 1024 * 1024];
    let single_bomb = zip_with(&[("label.xml", &big_entry)]);
    assert!(single_bomb.len() < 1024 * 1024);
    assert!(label_import::identify("bomb1.lbx", &single_bomb).is_err());

    // 5. Total expanded > 32 MiB across 3 entries of 12 MiB each
    let chunk = vec![b'A'; 12 * 1024 * 1024];
    let total_bomb = zip_with(&[("a.bin", &chunk), ("b.bin", &chunk), ("c.bin", &chunk)]);
    assert!(total_bomb.len() < 1024 * 1024);
    assert!(label_import::identify("bomb32.lbx", &total_bomb).is_err());

    // 6. Encrypted ZIP general-purpose bit 0 set in local & central headers
    let mut encrypted = zip_with(&[("label.xml", b"<x/>")]);
    encrypted[6] |= 0x01; // local header bit 0 (encrypted)
    if let Some(cd_pos) = encrypted.windows(4).position(|w| w == b"PK\x01\x02") {
        encrypted[cd_pos + 8] |= 0x01;
    }
    assert!(label_import::identify("enc.lbx", &encrypted).is_err());
}

#[test]
fn lbx_xml_rejects_dtd_processing_instructions_custom_entities_and_deep_nesting() {
    let ns = "http://schemas.brother.info/ptouch/2007/lbx/main";

    let with_dtd = format!(
        r#"<?xml version="1.0"?><!DOCTYPE pt:document [<!ENTITY x SYSTEM "file:///etc/passwd">]><pt:document xmlns:pt="{ns}"/>"#
    );
    assert!(label_import::identify("dtd.xml", with_dtd.as_bytes()).is_err());

    let with_pi = format!(r#"<?xml version="1.0"?><?evil cmd?><pt:document xmlns:pt="{ns}"/>"#);
    assert!(label_import::identify("pi.xml", with_pi.as_bytes()).is_err());

    let with_entity =
        format!(r#"<?xml version="1.0"?><pt:document xmlns:pt="{ns}">&custom;</pt:document>"#);
    assert!(label_import::identify("ent.xml", with_entity.as_bytes()).is_err());

    // Deep nesting > 64 levels
    let mut deep = format!(r#"<?xml version="1.0"?><pt:document xmlns:pt="{ns}">"#);
    for _ in 0..70 {
        deep.push_str("<a:b>");
    }
    for _ in 0..70 {
        deep.push_str("</a:b>");
    }
    deep.push_str("</pt:document>");
    assert!(label_import::identify("deep.xml", deep.as_bytes()).is_err());

    // >200 objects rejected
    let mut many = format!(
        r#"<?xml version="1.0"?><pt:document xmlns:pt="{ns}" xmlns:style="http://schemas.brother.info/ptouch/2007/lbx/style" xmlns:text="http://schemas.brother.info/ptouch/2007/lbx/text"><pt:body><style:sheet name="S"><style:paper width="68pt" height="140pt" orientation="landscape"/><pt:objects>"#
    );
    for i in 0..205 {
        many.push_str(&format!(
            r#"<text:text><pt:objectStyle x="1pt" y="1pt" width="10pt" height="5pt" angle="0"/><pt:data>{i}</pt:data></text:text>"#
        ));
    }
    many.push_str("</pt:objects></style:sheet></pt:body></pt:document>");
    assert!(label_import::identify("many_objs.xml", many.as_bytes()).is_err());
}

#[test]
fn corrupt_or_malicious_leb_and_lea_never_fall_back_to_bitmap_and_never_panic() {
    let marker: Vec<u8> = "Label Editor D for Windows"
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect();
    let mut hdr = vec![0u8; 0x80];
    hdr[..marker.len()].copy_from_slice(&marker);

    // Case A: valid BMP + valid 128B version header + absurd n_fonts (0x7FFF_FFFF)
    let mut bogus_fonts = tiny_bmp();
    bogus_fonts.extend_from_slice(&hdr);
    bogus_fonts.extend_from_slice(&1u32.to_le_bytes());
    bogus_fonts.extend_from_slice(&0x7FFF_FFFFu32.to_le_bytes());

    // Case B: valid BMP + valid header + truncated TapeSetup
    let mut truncated = tiny_bmp();
    truncated.extend_from_slice(&hdr);
    truncated.extend_from_slice(&1u32.to_le_bytes());
    truncated.extend_from_slice(&0u32.to_le_bytes());
    truncated.extend_from_slice(&[0u8; 16]);

    // Case C: valid BMP + bogus huge bmp_size offset in BMP header
    let mut bad_offset = tiny_bmp();
    bad_offset[2..6].copy_from_slice(&0xFFFF_FFFFu32.to_le_bytes());
    bad_offset.extend_from_slice(&marker);

    // Case D: valid BMP + bogus CString length 0xFFFF / 0x01000000
    let mut bogus_cstr = tiny_bmp();
    bogus_cstr.extend_from_slice(&hdr);
    bogus_cstr.extend_from_slice(&1u32.to_le_bytes());
    bogus_cstr.extend_from_slice(&1u32.to_le_bytes());
    bogus_cstr.extend_from_slice(&[0xFF, 0xFE, 0xFF, 0xFF, 0xFF, 0xFF]);
    bogus_cstr.extend_from_slice(&0x0100_0000u32.to_le_bytes());

    // Case E: valid BMP + NaN double in TapeSetup tape_width_mm
    let mut nan_tape = tiny_bmp();
    nan_tape.extend_from_slice(&hdr);
    nan_tape.extend_from_slice(&1u32.to_le_bytes());
    nan_tape.extend_from_slice(&0u32.to_le_bytes());
    nan_tape.extend_from_slice(&0u16.to_le_bytes());
    nan_tape.push(0); // empty tape_name
    nan_tape.extend_from_slice(&0u32.to_le_bytes());
    nan_tape.push(0); // empty tape_type
    nan_tape.extend_from_slice(&f64::NAN.to_le_bytes());

    for (name, bytes) in [
        ("bogus_fonts.leb", bogus_fonts),
        ("truncated.leb", truncated),
        ("bad_offset.lea", bad_offset),
        ("bogus_cstr.lea", bogus_cstr),
        ("nan_tape.leb", nan_tape),
    ] {
        let res = label_import::identify(name, &bytes).unwrap();
        assert_eq!(res["editable"], false, "{name} must not be editable");
        assert_eq!(res["supported"], false, "{name} must not be supported");
        assert!(res["document"].is_null(), "{name} must have null document");
        assert!(
            res.get("width_px").is_none(),
            "{name} must NEVER fall back to printable bitmap"
        );
    }
}

#[test]
fn oversize_filename_and_payload_are_rejected() {
    let long_name = format!("{}.lbx", "a".repeat(505));
    assert!(label_import::identify(&long_name, b"PK\x03\x04").is_err());
    assert!(label_import::identify("empty.lbx", &[]).is_err());
    let over_20m = vec![0u8; 20 * 1024 * 1024 + 1];
    assert!(label_import::identify("huge.leb", &over_20m).is_err());
}
