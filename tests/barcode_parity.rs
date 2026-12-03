//! Fixed-input parity checks for every barcode symbology in the catalog.
//! Ensures dependency updates preserve exact module output and decode round-trips.

use label_printer_platform::barcodes::{self, BarcodeInput};
use sha2::{Digest, Sha256};

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(digest.len() * 2);
    for byte in digest {
        use std::fmt::Write;
        let _ = write!(out, "{byte:02x}");
    }
    out
}

fn input(symbology: &str, text: &str) -> BarcodeInput {
    BarcodeInput {
        symbology: symbology.into(),
        text: text.into(),
        scale: Some(2),
        ..Default::default()
    }
}

fn cases() -> Vec<(&'static str, BarcodeInput, Option<&'static str>)> {
    vec![
        (
            "code_128",
            input("CODE_128", "SN-2026-0001"),
            Some("CODE_128"),
        ),
        (
            "gs1_128",
            input("GS1_128", "010950110153000310AB12<GS>17261231"),
            Some("GS1_128"),
        ),
        ("code_39", input("CODE_39", "LABEL-39"), Some("CODE_39")),
        (
            "code_39_checked",
            BarcodeInput {
                check_digit: Some(true),
                wide_ratio: Some(3.0),
                ..input("CODE_39", "LABEL-39")
            },
            Some("CODE_39"),
        ),
        ("code_93", input("CODE_93", "CODE93-TEST"), Some("CODE_93")),
        ("ean_13", input("EAN_13", "690123456789"), Some("EAN_13")),
        ("ean_8", input("EAN_8", "6901234"), Some("EAN_8")),
        ("upc_a", input("UPC_A", "03600029145"), Some("UPC_A")),
        ("upc_e", input("UPC_E", "0123456"), Some("UPC_E")),
        ("itf", input("ITF", "12345678"), Some("ITF")),
        (
            "codabar",
            BarcodeInput {
                nw7_start_code: Some("A".into()),
                nw7_stop_code: Some("B".into()),
                ..input("CODABAR", "123456")
            },
            Some("CODABAR"),
        ),
        ("telepen", input("TELEPEN", "TELEPEN-1"), Some("TELEPEN")),
        (
            "databar_omni",
            input("GS1_DATABAR_OMNIDIRECTIONAL", "2001234567890"),
            Some("RSS_14"),
        ),
        (
            "databar_trunc",
            input("GS1_DATABAR_TRUNCATED", "2001234567890"),
            Some("RSS_14"),
        ),
        (
            "databar_stacked",
            input("GS1_DATABAR_STACKED", "2001234567890"),
            Some("RSS_14"),
        ),
        (
            "databar_stacked_omni",
            input("GS1_DATABAR_STACKED_OMNIDIRECTIONAL", "2001234567890"),
            Some("RSS_14"),
        ),
        (
            "databar_limited",
            input("GS1_DATABAR_LIMITED", "1001234567890"),
            None,
        ),
        (
            "databar_expanded",
            input("GS1_DATABAR_EXPANDED", "01988987654321063202012345"),
            Some("RSS_EXPANDED"),
        ),
        (
            "databar_expanded_stacked",
            BarcodeInput {
                stacked_segments: Some(4),
                ..input(
                    "GS1_DATABAR_EXPANDED_STACKED",
                    "0198898765432106320201234515991231",
                )
            },
            Some("RSS_EXPANDED"),
        ),
        (
            "qr_utf8",
            input("QR_CODE", "https://example.invalid/label/001"),
            Some("QR_CODE"),
        ),
        (
            "qr_gb2312",
            BarcodeInput {
                qr_ec_level: Some("Q".into()),
                qr_version: Some(4),
                charset: Some("GB2312".into()),
                ..input("QR_CODE", "标签测试-GB2312")
            },
            Some("QR_CODE"),
        ),
        (
            "qr_shift_jis",
            BarcodeInput {
                qr_ec_level: Some("H".into()),
                charset: Some("Shift_JIS".into()),
                ..input("QR_CODE", "ラベル印刷")
            },
            Some("QR_CODE"),
        ),
        (
            "dm_auto",
            input("DATA_MATRIX", "DM-AUTO-2026"),
            Some("DATA_MATRIX"),
        ),
        (
            "dm_square",
            BarcodeInput {
                dm_shape: Some("square".into()),
                ..input("DATA_MATRIX", "DM-SQUARE-2026")
            },
            Some("DATA_MATRIX"),
        ),
        (
            "dm_rect",
            BarcodeInput {
                dm_shape: Some("rectangle".into()),
                ..input("DATA_MATRIX", "DM-RECT-2026")
            },
            Some("DATA_MATRIX"),
        ),
        (
            "pdf417_std",
            BarcodeInput {
                pdf417_ec_level: Some(2),
                ..input("PDF_417", "PDF417-STANDARD-DATA-2026")
            },
            Some("PDF_417"),
        ),
        (
            "pdf417_compact",
            BarcodeInput {
                pdf417_cols: Some(4),
                pdf417_ec_level: Some(3),
                pdf417_compact: Some(true),
                ..input("PDF_417", "PDF417-COMPACT-2026")
            },
            Some("PDF_417"),
        ),
        (
            "aztec",
            input("AZTEC", "AZTEC-LABEL-2026-测试"),
            Some("AZTEC"),
        ),
    ]
}

const EXPECTED: &[(&str, u32, u32, &str)] = &[
    (
        "code_128",
        352,
        68,
        "d24836e678d9e902a6c47d29f5361ab26ec70999066e82335bc8289138c23d49",
    ),
    (
        "gs1_128",
        550,
        68,
        "3c4dd092c3778a37030237f55eb3c7d0a9b15956304bbcb5d018b3a5775e50fd",
    ),
    (
        "code_39",
        298,
        68,
        "b937be89409d3a0d7afe892d7c9b53c1e1517b694b57315a21419114269fb900",
    ),
    (
        "code_39_checked",
        390,
        68,
        "df13377c36c7d3bd4a3e26474ceccf688b220dd7d6bc2a2b35d3e9221768ca05",
    ),
    (
        "code_93",
        312,
        68,
        "5c89ed4c412fc5d438a3d749344dfa604eef02e284dd91d5832064aac79e623c",
    ),
    (
        "ean_13",
        230,
        68,
        "54e9c61de7ba085c4c65557eb585825e4d869ae40eeaeeb2d0a5a5b089f37e22",
    ),
    (
        "ean_8",
        174,
        68,
        "d046f58e31911e94f01f50099e5fc97470714420d8a7ecdf938006a125cace77",
    ),
    (
        "upc_a",
        230,
        68,
        "cfa3e75c8d6e6e8179d3bc72cbac3c1efd9f5aed19bda592e3e43868265676cc",
    ),
    (
        "upc_e",
        142,
        68,
        "f32169b0bbe9f0d56dfd3d86fd8d577434092875db5c9a90b4ceec60bb81ae93",
    ),
    (
        "itf",
        202,
        68,
        "659a6d95a529da4040600ef1b91a5a06fc1b8cadf8c878409f24f91af6e0219e",
    ),
    (
        "codabar",
        202,
        68,
        "cd63882f6c5a9244c1b33f4291c5d0b707becec5479bf1925a1396db70ee1f63",
    ),
    (
        "telepen",
        422,
        68,
        "5703605acd17545a6902260b8a54f497971ffd996b982b2449fe4d91b30e18ec",
    ),
    (
        "databar_omni",
        232,
        74,
        "8311fceb61b3ec1425c89722ce927b0cc67e2da9a04d8a92e252f5d8e306223e",
    ),
    (
        "databar_trunc",
        232,
        34,
        "cc10b4bc4f7f8122df6b3ab818f072d438bec3d70faea8034b7843a11a5b7af3",
    ),
    (
        "databar_stacked",
        140,
        34,
        "3a7e73c59f29098d822a5992b5830d9cd7f2f004c728618654a9de724854fa37",
    ),
    (
        "databar_stacked_omni",
        140,
        146,
        "e1541975203a9d43467c6c8e6cdab6665320f6743b725148ec4370ccd20ef887",
    ),
    (
        "databar_limited",
        198,
        28,
        "e4ec8813a9a0f91b8496a829d0efc009bad1918f991f4d0290b4a0e8882a945f",
    ),
    (
        "databar_expanded",
        440,
        76,
        "3776c3d2a5593ff66276363dcfcbb6993bb078d85ffd5ce1bd0939670ef15500",
    ),
    (
        "databar_expanded_stacked",
        244,
        150,
        "ea06eefc555e53a7d2e552316e07f298ba7711c96f0f314e9aba1ff90e599190",
    ),
    (
        "qr_utf8",
        74,
        74,
        "704a786a00b81ef20adfa2e50e9e1a05cb039adb0790ba681d62b1ba50f9075c",
    ),
    (
        "qr_gb2312",
        82,
        82,
        "ab47ea419d6e4cc87056e54a4bd83dcc7aebeea6e8a25b0e53c80cbd80efb61d",
    ),
    (
        "qr_shift_jis",
        66,
        66,
        "1f5ee299d4891296585345e39ea1d610e0ce3002bb070aa71c9b2e192fe3fc19",
    ),
    (
        "dm_auto",
        68,
        20,
        "2c8a87ddf8b015c42c15fcfc34dedf0b7caa943cd231e93bced8c50add8429a3",
    ),
    (
        "dm_square",
        36,
        36,
        "ddccdce3e5d168b62b567e96d2e75a8a62681a67f7e8cb3faa8ff248d6b9f9ff",
    ),
    (
        "dm_rect",
        68,
        20,
        "5860a39a06c2e7d4cc241cd49cf02588566eb7503fb684f0845170c0578a9975",
    ),
    (
        "pdf417_std",
        282,
        64,
        "1f7c5cee8604d0d58c1e986ead5cb634dc246a3ea250a773aeeae95dabf08d51",
    ),
    (
        "pdf417_compact",
        214,
        72,
        "18bbbd1c9e42956f2dc2d4126a30d63a6ccac514065c07b46ac9ad28f170f957",
    ),
    (
        "aztec",
        50,
        50,
        "e3aa6640d57e4c9d208ac6def745b88909f7b51458c99fa7cb6f152def48729e",
    ),
];

#[test]
fn all_catalog_symbologies_match_baseline_output_and_decode() {
    let items = cases();
    assert_eq!(items.len(), EXPECTED.len());
    for ((name, spec, expected_decode_fmt), &(exp_name, exp_w, exp_h, exp_hash)) in
        items.into_iter().zip(EXPECTED)
    {
        assert_eq!(name, exp_name);
        let (png, width, height) = barcodes::generate(&spec)
            .unwrap_or_else(|err| panic!("generate failed for {name}: {err}"));
        let hash = sha256_hex(&png);
        assert_eq!(
            (width, height, hash.as_str()),
            (exp_w, exp_h, exp_hash),
            "barcode output mismatch for {name}"
        );
        if let Some(expected_fmt) = expected_decode_fmt {
            let decoded = barcodes::decode(&png)
                .unwrap_or_else(|err| panic!("decode failed for {name}: {err}"));
            let results = decoded["results"].as_array().unwrap();
            assert!(
                results.iter().any(|r| r["symbology"] == expected_fmt),
                "expected decoded symbology {expected_fmt} for {name}, got {decoded}"
            );
        }
    }
}
