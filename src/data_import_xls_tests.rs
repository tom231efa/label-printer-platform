use super::*;

fn cfb_workbook(stream: &[u8]) -> Vec<u8> {
    // BIFF8 XLS files use CFB v3; Calamine rejects v4 containers with an empty ministream
    // once the Workbook stream is >= 4096 bytes and stored in regular sectors.
    let mut cfb =
        cfb::CompoundFile::create_with_version(cfb::Version::V3, Cursor::new(Vec::new())).unwrap();
    cfb.create_stream("Workbook")
        .unwrap()
        .write_all(stream)
        .unwrap();
    cfb.into_inner().into_inner()
}

fn biff_bof(dt: u16) -> Vec<u8> {
    let mut body = [0u8; 8];
    body[..2].copy_from_slice(&0x0600u16.to_le_bytes());
    body[2..4].copy_from_slice(&dt.to_le_bytes());
    biff_record(0x0809, &body)
}

fn biff_boundsheet(offset: u32, name: &str) -> Vec<u8> {
    let mut body = offset.to_le_bytes().to_vec();
    body.extend_from_slice(&[0, 0, name.len() as u8, 0]);
    body.extend_from_slice(name.as_bytes());
    biff_record(0x0085, &body)
}

fn biff_label_sst(row: u16, col: u16, sst_index: u32) -> Vec<u8> {
    let mut body = Vec::with_capacity(10);
    body.extend_from_slice(&row.to_le_bytes());
    body.extend_from_slice(&col.to_le_bytes());
    body.extend_from_slice(&0u16.to_le_bytes());
    body.extend_from_slice(&sst_index.to_le_bytes());
    biff_record(0x00fd, &body)
}

fn biff_sst_ascii(text: &str) -> Vec<u8> {
    let mut body = Vec::with_capacity(3 + text.len());
    body.extend_from_slice(&(text.len() as u16).to_le_bytes());
    body.push(0x00);
    body.extend_from_slice(text.as_bytes());
    body
}

fn biff_sst_record(payload: &[u8], continuations: &[&[u8]]) -> Vec<u8> {
    let mut head = vec![0u8; 8];
    head.extend_from_slice(payload);
    let mut out = biff_record(0x00fc, &head);
    for chunk in continuations {
        out.extend(biff_record(0x003c, chunk));
    }
    out
}

fn build_xls_with_sheets(globals_extra: &[u8], sheets: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let bof = biff_bof(0x0005);
    let eof = biff_record(0x000a, &[]);
    let boundsheet_bytes: usize = sheets
        .iter()
        .map(|(name, _)| biff_boundsheet(0, name).len())
        .sum();
    let mut next_offset = (bof.len() + boundsheet_bytes + globals_extra.len() + eof.len()) as u32;
    let mut stream = bof;
    let mut sheet_streams = Vec::with_capacity(sheets.len());
    for (name, records) in sheets {
        stream.extend(biff_boundsheet(next_offset, name));
        let mut sheet = biff_bof(0x0010);
        sheet.extend_from_slice(records);
        sheet.extend(&eof);
        next_offset += sheet.len() as u32;
        sheet_streams.push(sheet);
    }
    stream.extend_from_slice(globals_extra);
    stream.extend(&eof);
    for sheet in sheet_streams {
        stream.extend(sheet);
    }
    cfb_workbook(&stream)
}

#[test]
fn xls_guard_rejects_sst_amplification_before_library_open() {
    // 8000-char 8-bit string (bound 16,000 B under UTF-16LE) referenced 4,200 times
    // exceeds the 64 MiB workbook budget while keeping the test file ~70 KiB.
    let long = "A".repeat(8_000);
    let sst = biff_sst_record(&biff_sst_ascii(&long), &[]);
    let mut cells = Vec::new();
    for i in 0u32..4_200 {
        cells.extend(biff_label_sst((i / 100) as u16, (i % 100) as u16, 0));
    }
    let bomb = build_xls_with_sheets(&sst, &[("Sheet1", cells)]);
    assert_eq!(
        guard::legacy_xls(&bomb).unwrap_err().to_string(),
        "表格文本过多"
    );

    // Multi-sheet workbook: each sheet individually stays below 64 MiB (~36 MiB each),
    // but combined across sheets they exceed the workbook budget.
    let mut half_sheet = Vec::new();
    for i in 0u32..2_300 {
        half_sheet.extend(biff_label_sst((i / 100) as u16, (i % 100) as u16, 0));
    }
    let multi = build_xls_with_sheets(&sst, &[("S1", half_sheet.clone()), ("S2", half_sheet)]);
    assert_eq!(
        guard::legacy_xls(&multi).unwrap_err().to_string(),
        "表格文本过多"
    );

    // Out-of-range LabelSst indices are ignored by Calamine and add nothing.
    let mut ignored = Vec::new();
    for i in 0u32..5_000 {
        ignored.extend(biff_label_sst((i / 100) as u16, (i % 100) as u16, 99));
    }
    let out_of_range = build_xls_with_sheets(&sst, &[("Sheet1", ignored)]);
    assert!(guard::legacy_xls(&out_of_range).is_ok());
}

#[test]
fn xls_sst_continue_rich_text_ext_and_bounds_match_calamine() {
    // Build SST covering:
    // 0: plain 8-bit ASCII ("ID")
    // 1: plain 16-bit UTF-16LE ("名称")
    // 2: 8-bit -> CONTINUE(16-bit) -> CONTINUE(8-bit) ("Hi-" + "标签" + "-OK")
    // 3: rich-text string with 2 FormatRun entries (8 bytes) ("Rich")
    // 4: rich + ExtRst string whose ExtRst spans a CONTINUE without a flag byte ("Ext")
    // 5: empty CONTINUE chunk quirk (produces "")
    // 6: string after empty CONTINUE ("Tail")
    // 7: 16-bit chunk starting with UTF-8 BOM + invalid UTF-8 bytes (exercises 6*cch bound)
    let mut part0 = Vec::new();
    part0.extend(biff_sst_ascii("ID"));
    // Index 1: 16-bit "名称"
    let cn_header: Vec<u16> = "名称".encode_utf16().collect();
    part0.extend_from_slice(&(cn_header.len() as u16).to_le_bytes());
    part0.push(0x01);
    for unit in cn_header {
        part0.extend_from_slice(&unit.to_le_bytes());
    }
    // Index 2: starts 8-bit ("Hi-"), total cch = 3 + 2 + 3 = 8
    part0.extend_from_slice(&8u16.to_le_bytes());
    part0.push(0x00);
    part0.extend_from_slice(b"Hi-");

    // CONTINUE 1: flips to 16-bit for "标签"
    let mut cont1 = vec![0x01u8];
    for unit in "标签".encode_utf16() {
        cont1.extend_from_slice(&unit.to_le_bytes());
    }

    // CONTINUE 2: flips back to 8-bit for "-OK", then index 3 (rich), then index 4 header+text+runs+half ExtRst
    let mut cont2 = vec![0x00u8];
    cont2.extend_from_slice(b"-OK");
    // Index 3: rich-text "Rich", fRichSt=0x08, cRun=2
    cont2.extend_from_slice(&4u16.to_le_bytes());
    cont2.push(0x08);
    cont2.extend_from_slice(&2u16.to_le_bytes());
    cont2.extend_from_slice(b"Rich");
    cont2.extend_from_slice(&[0u8; 8]);
    // Index 4: rich + ext "Ext", flags = 0x0C, cRun = 1, cbExtRst = 6 (4 bytes here, 2 in cont3)
    cont2.extend_from_slice(&3u16.to_le_bytes());
    cont2.push(0x0c);
    cont2.extend_from_slice(&1u16.to_le_bytes());
    cont2.extend_from_slice(&6i32.to_le_bytes());
    cont2.extend_from_slice(b"Ext");
    cont2.extend_from_slice(&[0u8; 4]);
    cont2.extend_from_slice(&[0xaa; 4]);

    // CONTINUE 3: finishes the last 2 bytes of index 4's ExtRst (no flag byte)
    let cont3 = [0xbbu8; 2];
    // CONTINUE 4: empty chunk -> index 5 = ""
    let cont4: [u8; 0] = [];
    // CONTINUE 5: index 6 = "Tail", index 7 = 16-bit UTF-8 BOM + 7 invalid bytes (cch=5)
    let mut cont5 = biff_sst_ascii("Tail");
    cont5.extend_from_slice(&5u16.to_le_bytes());
    cont5.push(0x01);
    cont5.extend_from_slice(&[0xef, 0xbb, 0xbf, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff]);

    let sst = biff_sst_record(&part0, &[&cont1, &cont2, &cont3, &cont4, &cont5]);
    let mut cells = Vec::new();
    // Row 0: headers (0, 1); Row 1: values (2..=7)
    cells.extend(biff_label_sst(0, 0, 0));
    cells.extend(biff_label_sst(0, 1, 1));
    for (col, idx) in (0u16..6).zip(2u32..8) {
        cells.extend(biff_label_sst(1, col, idx));
    }
    let data = build_xls_with_sheets(&sst, &[("Sheet1", cells)]);

    assert!(guard::legacy_xls(&data).is_ok());
    let bounds = guard::legacy_xls_sst_bounds(&data).unwrap();
    assert_eq!(bounds.len(), 8);

    // Verify full import output on the valid text cells.
    let imported = import(&data, "rich.xls").unwrap();
    assert_eq!(imported.columns[0], "ID");
    assert_eq!(imported.columns[1], "名称");
    assert_eq!(imported.rows[0][0], "Hi-标签-OK");
    assert_eq!(imported.rows[0][1], "Rich");
    assert_eq!(imported.rows[0][2], "Ext");
    assert_eq!(imported.rows[0][3], "");
    assert_eq!(imported.rows[0][4], "Tail");
    assert_eq!(imported.rows[0][5], "\u{fffd}".repeat(7));

    // Parity check: every per-index preflight bound >= actual string length from Calamine.
    let mut book = Xls::new(Cursor::new(&data)).unwrap();
    let range = book.worksheet_range("Sheet1").unwrap();
    let actual_for_idx = [
        range.get((0, 0)),
        range.get((0, 1)),
        range.get((1, 0)),
        range.get((1, 1)),
        range.get((1, 2)),
        range.get((1, 3)),
        range.get((1, 4)),
        range.get((1, 5)),
    ];
    for (idx, cell) in actual_for_idx.into_iter().enumerate() {
        let Some(Data::String(text)) = cell else {
            panic!("expected string at SST index {idx}, got {cell:?}");
        };
        assert!(
            bounds[idx] >= text.len() as u64,
            "SST index {idx}: bound {} < actual {} ({text:?})",
            bounds[idx],
            text.len()
        );
    }

    // Non-UTF-16 code page (Windows-1252): 0x80 decodes to '€' (3 UTF-8 bytes),
    // exercising the 6 * cch bound for both 8-bit and 16-bit SST storage.
    let cp1252 = biff_record(0x0042, &1252u16.to_le_bytes());
    let mut cp_sst_body = Vec::new();
    // Index 0: high_byte=false, cch=2, [0x80, 0x80] -> "€\0€\0" (8 UTF-8 bytes)
    cp_sst_body.extend_from_slice(&2u16.to_le_bytes());
    cp_sst_body.push(0x00);
    cp_sst_body.extend_from_slice(&[0x80, 0x80]);
    // Index 1: high_byte=true, cch=2, [0x80; 4] -> "€€€€" (12 UTF-8 bytes)
    cp_sst_body.extend_from_slice(&2u16.to_le_bytes());
    cp_sst_body.push(0x01);
    cp_sst_body.extend_from_slice(&[0x80; 4]);
    let globals = [cp1252, biff_sst_record(&cp_sst_body, &[])].concat();
    let cp_cells = [biff_label_sst(0, 0, 0), biff_label_sst(0, 1, 1)].concat();
    let cp_xls = build_xls_with_sheets(&globals, &[("Sheet1", cp_cells)]);
    let cp_bounds = guard::legacy_xls_sst_bounds(&cp_xls).unwrap();
    let mut cp_book = Xls::new(Cursor::new(&cp_xls)).unwrap();
    let cp_range = cp_book.worksheet_range("Sheet1").unwrap();
    assert_eq!(cp_bounds.len(), 2);
    for (idx, &bound) in cp_bounds.iter().enumerate() {
        let Some(Data::String(text)) = cp_range.get((0, idx)) else {
            panic!("expected string at index {idx}");
        };
        assert!(bound >= text.len() as u64);
    }
}

#[test]
fn xls_sst_ordering_and_multiple_sst_records_match_calamine() {
    // 1. LabelSst appearing at a lower byte offset than SST (BoundSheet8 points before SST).
    let build_label_before_sst = |text: &str, count: u32| {
        let bof = biff_bof(0x0005);
        let eof = biff_record(0x000a, &[]);
        let dummy_bs = biff_boundsheet(0, "Sheet1");
        let label_offset = (bof.len() + dummy_bs.len()) as u32;
        let mut stream = bof;
        stream.extend(biff_boundsheet(label_offset, "Sheet1"));
        for i in 0..count {
            stream.extend(biff_label_sst((i / 100) as u16, (i % 100) as u16, 0));
        }
        stream.extend(biff_sst_record(&biff_sst_ascii(text), &[]));
        stream.extend(eof);
        cfb_workbook(&stream)
    };
    let small_reordered = build_label_before_sst("reordered", 2);
    assert!(guard::legacy_xls(&small_reordered).is_ok());
    let mut book = Xls::new(Cursor::new(&small_reordered)).unwrap();
    assert_eq!(
        book.worksheet_range("Sheet1").unwrap().get((0, 0)),
        Some(&Data::String("reordered".into()))
    );
    let bomb_reordered = build_label_before_sst(&"B".repeat(8_000), 4_200);
    assert_eq!(
        guard::legacy_xls(&bomb_reordered).unwrap_err().to_string(),
        "表格文本过多"
    );

    // 2. Multiple SST records before EOF: Calamine uses the last one.
    let big_sst = biff_sst_record(&biff_sst_ascii(&"C".repeat(8_000)), &[]);
    let small_sst = biff_sst_record(&biff_sst_ascii("ok"), &[]);
    let mut cells = Vec::new();
    for i in 0u32..4_200 {
        cells.extend(biff_label_sst((i / 100) as u16, (i % 100) as u16, 0));
    }
    // Big SST overwritten by small SST -> allowed and imports "ok".
    let replaced_small = build_xls_with_sheets(
        &[big_sst.clone(), small_sst.clone()].concat(),
        &[("S", cells.clone())],
    );
    assert!(guard::legacy_xls(&replaced_small).is_ok());
    let mut book = Xls::new(Cursor::new(&replaced_small)).unwrap();
    assert_eq!(
        book.worksheet_range("S").unwrap().get((0, 0)),
        Some(&Data::String("ok".into()))
    );
    // Small SST overwritten by big SST -> rejected.
    let replaced_big = build_xls_with_sheets(
        &[small_sst.clone(), big_sst.clone()].concat(),
        &[("S", cells.clone())],
    );
    assert_eq!(
        guard::legacy_xls(&replaced_big).unwrap_err().to_string(),
        "表格文本过多"
    );
    // Malformed first SST followed by valid second SST -> rejected (Calamine parses both).
    let bad_then_good = build_xls_with_sheets(
        &[biff_record(0x00fc, &[0; 4]), small_sst].concat(),
        &[("S", vec![])],
    );
    assert!(guard::legacy_xls(&bad_then_good).is_err());

    // 3. SST placed inside a worksheet (after the first EOF) is ignored by Calamine.
    let mut sheet_with_sst = big_sst.clone();
    sheet_with_sst.extend(&cells);
    let sst_after_eof = build_xls_with_sheets(&[], &[("S", sheet_with_sst)]);
    assert!(guard::legacy_xls(&sst_after_eof).is_ok());

    // 4. LabelSst records inside a nested substream (embedded chart) are skipped by Calamine.
    let mut nested = biff_bof(0x0020);
    nested.extend(&cells);
    nested.extend(biff_record(0x000a, &[]));
    let chart_substream = build_xls_with_sheets(&big_sst, &[("S", nested)]);
    assert!(guard::legacy_xls(&chart_substream).is_ok());
}

#[test]
fn xls_guard_rejects_malformed_sst_without_panicking() {
    let wrap_globals = |records: Vec<u8>| {
        let mut stream = biff_bof(0x0005);
        stream.extend(records);
        stream.extend(biff_record(0x000a, &[]));
        cfb_workbook(&stream)
    };
    let cases = [
        // SST shorter than 8-byte header
        biff_record(0x00fc, &[0; 4]),
        // Trailing 2 bytes (< 3-byte string header)
        biff_sst_record(&[1, 0], &[]),
        // fRichSt set without 2-byte cRun
        biff_sst_record(&[0, 0, 0x08, 0], &[]),
        // fExtSt set without 4-byte cbExtRst
        biff_sst_record(&[0, 0, 0x04, 1, 2], &[]),
        // Negative cbExtRst
        biff_sst_record(&[0, 0, 0x04, 0xff, 0xff, 0xff, 0xff], &[]),
        // Truncated character payload with no CONTINUE
        biff_sst_record(&[5, 0, 0x00, b'a', b'b'], &[]),
        // Empty CONTINUE mid-string (missing flag byte)
        biff_sst_record(&[5, 0, 0x00, b'a', b'b'], &[&[]]),
        // Truncated FormatRun skip
        biff_sst_record(&[1, 0, 0x08, 2, 0, b'a', 0, 0, 0], &[]),
        // Truncated ExtRst skip
        biff_sst_record(&[1, 0, 0x04, 10, 0, 0, 0, b'a', 0, 0], &[]),
    ];
    for case in cases {
        assert!(guard::legacy_xls(&wrap_globals(case)).is_err());
    }

    // LabelSst shorter than 10 bytes (valid 4-byte coords, truncated sst index)
    let short_label_sst = build_xls_with_sheets(&[], &[("S", biff_record(0x00fd, &[0; 6]))]);
    assert!(guard::legacy_xls(&short_label_sst).is_err());
}

#[test]
fn xls_guard_rejects_inline_string_capacity_and_formula_amplification() {
    // Truncated 0x0207 (formula cached string) declaring cch=65535 with 0 payload bytes
    // causes Calamine parse_string to pre-allocate 64 KiB per 7-byte record.
    let truncated_str = biff_record(0x0207, &[0xff, 0xff, 0x00]);
    let mut records = Vec::new();
    for _ in 0..1_050 {
        records.extend(&truncated_str);
    }
    let bomb_str = build_xls_with_sheets(&[], &[("S", records)]);
    assert_eq!(
        guard::legacy_xls(&bomb_str).unwrap_err().to_string(),
        "表格文本过多"
    );

    // Same unchecked with_capacity(cch) vector via 0x0204 (Label) and 0x00D6 (RString).
    for kind in [0x0204u16, 0x00d6u16] {
        let truncated_label = biff_record(kind, &[0, 0, 0, 0, 0, 0, 0xff, 0xff, 0x00]);
        let mut cells = Vec::new();
        for _ in 0..1_050 {
            cells.extend(&truncated_label);
        }
        let bomb_label = build_xls_with_sheets(&[], &[("S", cells)]);
        assert_eq!(
            guard::legacy_xls(&bomb_label).unwrap_err().to_string(),
            "表格文本过多"
        );
    }

    // Formula (0x0006) expanding PtgName referencing a 250-char defined name (Lbl 0x0018).
    let long_name = "N".repeat(250);
    let mut lbl = vec![0u8; 14];
    lbl[3] = long_name.len() as u8;
    lbl.push(0x00); // BIFF8 flags = 8-bit
    lbl.extend_from_slice(long_name.as_bytes());
    let mut rgce = Vec::new();
    for i in 0..200 {
        rgce.push(0x23); // PtgName
        rgce.extend_from_slice(&1u32.to_le_bytes());
        if i > 0 {
            rgce.push(0x03); // PtgAdd
        }
    }
    let mut formula_body = vec![0u8; 20];
    formula_body.extend_from_slice(&(rgce.len() as u16).to_le_bytes());
    formula_body.extend_from_slice(&rgce);
    let formula_rec = biff_record(0x0006, &formula_body);
    let mut formulas = Vec::new();
    for _ in 0..700 {
        formulas.extend(&formula_rec);
    }
    let bomb_formula = build_xls_with_sheets(&biff_record(0x0018, &lbl), &[("S", formulas)]);
    assert_eq!(
        guard::legacy_xls(&bomb_formula).unwrap_err().to_string(),
        "表格文本过多"
    );
}
