use super::*;
use crate::barcodes::{
    databar::{encode_omn_modules, encode_stacked_modules, encode_stacked_omn_modules},
    databar_expanded::{
        build_expanded_bitstream, encode_expanded_modules, encode_expanded_stacked_modules,
    },
    databar_limited::encode_limited_modules,
};

fn bits_to_str(bits: &[bool]) -> String {
    bits.iter().map(|&b| if b { '1' } else { '0' }).collect()
}

#[test]
fn databar_14_variants_match_iso_24724_figures_and_roundtrip_via_rxing() {
    // ISO/IEC 24724:2011 Figure 1: Omnidirectional (01)20012345678909
    assert_eq!(
        bits_to_str(&encode_omn_modules(2001234567890)),
        "010100011101000001001111111000010100110110111110110000010010100101100000000111000110110110001101"
    );
    // ISO/IEC 24724:2011 Figure 4: Truncated (01)00012345678905
    assert_eq!(
        bits_to_str(&encode_omn_modules(1234567890)),
        "010101001000000001001111111000010111001011011110111001010110000101111111000111001100111101110101"
    );
    // ISO/IEC 24724:2011 Figure 5: Stacked (01)00012345678905
    let stacked = encode_stacked_modules(1234567890);
    assert_eq!(
        stacked.iter().map(|r| bits_to_str(r)).collect::<String>(),
        concat!(
            "01010100100000000100111111100001011100101101111010",
            "00001010101011111010000000111010100011010010000000",
            "10111001010110000101111111000111001100111101110101"
        )
    );
    // ISO/IEC 24724:2011 Figure 6: Stacked Omnidirectional (01)00034567890125
    let stacked_omn = encode_stacked_omn_modules(3456789012);
    assert_eq!(
        stacked_omn
            .iter()
            .map(|r| bits_to_str(r))
            .collect::<String>(),
        concat!(
            "01010100100000000100111110000001010011100110011010",
            "00001011011111111010000001010100101100011001100000",
            "00000101010101010101010101010101010101010101010000",
            "00001000100010111010010101010000111101001101110000",
            "10110111011101000101100000000111000010110010001101"
        )
    );
    // Special case: bottom finder value 3 (ISO/IEC 24724 5.3.2.2)
    let finder3 = encode_stacked_omn_modules(1238000000000);
    assert_eq!(
        finder3.iter().map(|r| bits_to_str(r)).collect::<String>(),
        concat!(
            "01011101001000000100010000000001010000001101011010",
            "00000010110111111010101010101010101111110010100000",
            "00000101010101010101010101010101010101010101010000",
            "00001101100011001010000000000100101100111011110000",
            "10100010011100110101111111110111010011000100001101"
        )
    );

    let cases = [
        (
            "GS1_DATABAR_OMNIDIRECTIONAL",
            "2001234567890",
            "20012345678909",
            false,
        ),
        (
            "GS1_DATABAR_OMNIDIRECTIONAL",
            "0120012345678909",
            "20012345678909",
            true,
        ),
        (
            "GS1_DATABAR_TRUNCATED",
            "00012345678905",
            "00012345678905",
            true,
        ),
        (
            "GS1_DATABAR_STACKED",
            "0001234567890",
            "00012345678905",
            false,
        ),
        (
            "GS1_DATABAR_STACKED_OMNIDIRECTIONAL",
            "00034567890125",
            "00034567890125",
            true,
        ),
    ];
    for (sym, input_text, expected_gtin14, include_text) in cases {
        let out = generate_detailed(&BarcodeInput {
            symbology: sym.into(),
            text: input_text.into(),
            scale: Some(3),
            include_text,
            prepend_ai01: Some(!input_text.starts_with("01") || input_text.len() <= 14),
            ..Default::default()
        })
        .unwrap_or_else(|e| panic!("{sym} encode failed: {e}"));
        let decoded = decode(&out.png).unwrap();
        let results = decoded["results"].as_array().unwrap();
        assert!(
            results
                .iter()
                .any(|r| r["symbology"] == "RSS_14" && r["text"] == expected_gtin14),
            "{sym} roundtrip mismatch: {decoded}"
        );
    }

    let omn = generate_detailed(&BarcodeInput {
        symbology: "GS1_DATABAR_OMNIDIRECTIONAL".into(),
        text: "2001234567890".into(),
        scale: Some(2),
        ..Default::default()
    })
    .unwrap();
    let trunc = generate_detailed(&BarcodeInput {
        symbology: "GS1_DATABAR_TRUNCATED".into(),
        text: "2001234567890".into(),
        scale: Some(2),
        ..Default::default()
    })
    .unwrap();
    assert_eq!(omn.effective_height, 66);
    assert_eq!(trunc.effective_height, 26);
    assert!(omn.height > trunc.height);
}

#[test]
fn databar_limited_matches_iso_24724_vectors_and_rejects_first_digit_above_one() {
    // rxing 0.9.4 has no DataBar Limited decoder; verify exact ISO/IEC 24724:2011 bit patterns
    // and boundary checksums (Figure 7, Figure 8, Figure F.2, min=0, max=1999999999999).
    let vectors: &[(u64, &str)] = &[
        (
            1501234567890,
            "0100011001100011011010100111010010101101001101001001011000110111001100110100000",
        ),
        (
            31234567890,
            "0101010000010010001000010111001010110110100101011000001010010010110000010100000",
        ),
        (
            9876543210,
            "0101010010010011000011000001010110100101100101000100010100010000010010010100000",
        ),
        (
            0,
            "0101010101010000001000000111010111010100100101010101010100000010000001110100000",
        ),
        (
            1999999999999,
            "0100111100110110101101111101010101101011000101010000101110001101011110010100000",
        ),
    ];
    for &(val, expected) in vectors {
        let (modules, check_idx) = encode_limited_modules(val);
        assert_eq!(modules.len(), 79);
        assert!(check_idx < 89);
        assert_eq!(bits_to_str(&modules), expected, "val={val}");
    }

    let ok = generate_detailed(&BarcodeInput {
        symbology: "GS1_DATABAR_LIMITED".into(),
        text: "15012345678907".into(),
        scale: Some(3),
        include_text: true,
        prepend_ai01: Some(true),
        ..Default::default()
    })
    .unwrap();
    assert_eq!(ok.hri_text.as_deref(), Some("(01)15012345678907"));
    let luma = image::load_from_memory(&ok.png).unwrap().to_luma8();
    assert!(luma.as_raw().iter().all(|v| matches!(v, 0 | 255)));

    assert!(
        generate(&BarcodeInput {
            symbology: "GS1_DATABAR_LIMITED".into(),
            text: "2001234567890".into(),
            ..Default::default()
        })
        .is_err()
    );
    assert!(
        generate(&BarcodeInput {
            symbology: "GS1_DATABAR_LIMITED".into(),
            text: "15012345678900".into(),
            ..Default::default()
        })
        .is_err()
    );
}

#[test]
fn databar_expanded_and_stacked_match_iso_24724_figures_and_roundtrip_via_rxing() {
    // ISO/IEC 24724:2011 Figure 11 (Method 3: 01+3103)
    assert_eq!(
        bits_to_str(&encode_expanded_modules(b"01900123456789083103001750").unwrap()),
        "0101110010000010011011111111000010111000010011000101011110111001100010111100000011100101110001110111011110101111000110001111110000101011000010011111010"
    );
    // ISO/IEC 24724:2011 Figure 10 (Method 12: 01+3202+15)
    assert_eq!(
        bits_to_str(&encode_expanded_modules(b"0198898765432106320201234515991231").unwrap()),
        "01001000011000110110111111110000101110000110010100011010000001100010101111110000111010011100000010010100111110111001100011111100001011101100000100100100011110010110001011111111001110001101111010000101"
    );
    // ISO/IEC 24724:2011 Figure F.3 (Method 2: Any AI)
    assert_eq!(
        bits_to_str(&encode_expanded_modules(b"1012A").unwrap()),
        "010100000110100000101111111100001010001000000010110101111100100111001011110000000010011101111111010101"
    );
    // ISO/IEC 24724:2011 Figure 12 (Expanded Stacked, 4 segments/row)
    let (w, stacked_rows) =
        encode_expanded_stacked_modules(b"0198898765432106320201234515991231", 4).unwrap();
    assert_eq!(w, 102);
    assert_eq!(stacked_rows.len(), 5);
    assert_eq!(
        stacked_rows
            .iter()
            .map(|r| bits_to_str(r))
            .collect::<String>(),
        concat!(
            "010010000110001101101111111100001011100001100101000110100000011000101011111100001110100111000000100101",
            "000001111001110010010000000010100100011110011010111001011111100111010100000010100001011000111111010000",
            "000001010101010101010101010101010101010101010101010101010101010101010101010101010101010101010101010000",
            "000011101000010011100001000000001011100101100001110110110111110010001001010000001010011000100000110000",
            "101000010111101100011100111111110100011010011110001001001000001101110100001111110001100111011111001010"
        )
    );
    // GS1 General Specifications Figure 5.5.2.3.2-1 (special case bottom row)
    let (w2, stacked_rows2) =
        encode_expanded_stacked_modules(b"01906141410000153202000150", 4).unwrap();
    assert_eq!(w2, 102);
    assert_eq!(
        stacked_rows2
            .iter()
            .map(|r| bits_to_str(r))
            .collect::<String>(),
        concat!(
            "010110001100110000101111111100001010010001000011110111001110001010001011110000001110011101011111101101",
            "000001110011001111010000000010100101101110111100001000110001110101110100001010100001100010100000010000",
            "000001010101010101010101010101010101010101010101010101010101010101010101010101010101010101010101010000",
            "000001011111011111001010000001010010111111011100100000000000000000000000000000000000000000000000000000",
            "001010100000100000110001111110000101000000100011010010000000000000000000000000000000000000000000000000"
        )
    );

    // ISO/IEC 24724 §7.2.5.5.2: FNC1 in Alphanumeric mode ("01111") implies latch back to Numeric.
    // Note: rxing 0.9.4's GeneralAppIdDecoder has an upstream bug where parseAlphaBlock does not
    // reset state to Numeric on FNC1, so verify the exact ISO bitstream directly for that case.
    let alpha_fnc1_bits = bits_to_str(&build_expanded_bitstream(b"10LOT12\x1d21SER99", 0).unwrap());
    // Header "00010" (linkage=0, method 00, var=10 for 9 sym chars) + "0010011" (10) + "0000" (to alpha)
    // + L(101011) O(101110) T(110011) 1(00110) 2(00111) + FNC1(01111 -> numeric) + "0011111" (21)
    assert!(
        alpha_fnc1_bits.starts_with("00010001001100001010111011101100110011000111011110011111")
    );

    let roundtrips = [
        (
            "GS1_DATABAR_EXPANDED",
            "01900123456789083103001750",
            false,
            None,
            "(01)90012345678908(3103)001750",
        ),
        (
            "GS1_DATABAR_EXPANDED",
            "900123456789083103001750",
            true,
            None,
            "(01)90012345678908(3103)001750",
        ),
        (
            "GS1_DATABAR_EXPANDED",
            "01095011015300031714070410AB-123",
            false,
            None,
            "(01)09501101530003(17)140704(10)AB-123",
        ),
        (
            "GS1_DATABAR_EXPANDED",
            "101234<GS>21SER99",
            false,
            None,
            "(10)1234(21)SER99",
        ),
        (
            "GS1_DATABAR_EXPANDED",
            "25595011015340010123456789<GS>3900000",
            false,
            None,
            "(255)95011015340010123456789(3900)000",
        ),
        (
            "GS1_DATABAR_EXPANDED_STACKED",
            "0198898765432106320201234515991231",
            false,
            Some(4),
            "(01)98898765432106(3202)012345(15)991231",
        ),
        (
            "GS1_DATABAR_EXPANDED_STACKED",
            "01095011015300031714070410AB-123",
            false,
            Some(6),
            "(01)09501101530003(17)140704(10)AB-123",
        ),
    ];
    for (sym, text, prepend, segs, expected) in roundtrips {
        let out = generate_detailed(&BarcodeInput {
            symbology: sym.into(),
            text: text.into(),
            scale: Some(2),
            prepend_ai01: Some(prepend),
            stacked_segments: segs,
            include_text: true,
            ..Default::default()
        })
        .unwrap_or_else(|e| panic!("{sym}({text}) failed: {e}"));
        let decoded = decode(&out.png).unwrap();
        let results = decoded["results"].as_array().unwrap();
        assert!(
            results
                .iter()
                .any(|r| r["symbology"] == "RSS_EXPANDED" && r["text"] == expected),
            "{sym}({text}) roundtrip mismatch: {decoded}"
        );
    }
}
