use super::*;
use rust_xlsxwriter::{ExcelDateTime as WriterDateTime, Format, Workbook};

fn xlsx_with_epoch(date_1904: bool, sheet_data: &str) -> Vec<u8> {
    let workbook_pr = if date_1904 {
        r#"<workbookPr date1904="1"/>"#
    } else {
        ""
    };
    let workbook = format!(
        r#"<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">{workbook_pr}<sheets><sheet name="Sheet1" sheetId="1" r:id="rId1"/></sheets></workbook>"#
    );
    let styles = r#"<styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><cellXfs count="5"><xf numFmtId="0"/><xf numFmtId="14"/><xf numFmtId="21"/><xf numFmtId="22"/><xf numFmtId="46"/></cellXfs></styleSheet>"#;
    zip_files(&[
        (
            "_rels/.rels",
            br#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/></Relationships>"#.to_vec(),
        ),
        ("xl/workbook.xml", workbook.into_bytes()),
        (
            "xl/_rels/workbook.xml.rels",
            br#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/></Relationships>"#.to_vec(),
        ),
        (
            "xl/worksheets/sheet1.xml",
            format!(
                r#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData>{sheet_data}</sheetData></worksheet>"#
            )
            .into_bytes(),
        ),
        ("xl/styles.xml", styles.as_bytes().to_vec()),
    ])
}

fn xlsx_single_cell(date_1904: bool, style_id: u32, raw_value: &str) -> Vec<u8> {
    xlsx_with_epoch(
        date_1904,
        &format!(
            r#"<row r="1"><c r="A1" t="inlineStr"><is><t>V</t></is></c></row><row r="2"><c r="A2" s="{style_id}"><v>{raw_value}</v></c></row>"#
        ),
    )
}

#[test]
fn rust_xlsxwriter_dates_times_datetimes_and_durations_match_baseline() {
    let mut wb = Workbook::new();
    let ws = wb.add_worksheet();
    let date_fmt = Format::new().set_num_format("yyyy-mm-dd");
    let time_fmt = Format::new().set_num_format("hh:mm:ss.000");
    let dt_fmt = Format::new().set_num_format("yyyy-mm-dd hh:mm:ss.000");
    let dur_fmt = Format::new().set_num_format("[h]:mm:ss");

    ws.write_string(0, 0, "Kind").unwrap();
    ws.write_string(0, 1, "Value").unwrap();

    let rows: Vec<(&str, &str)> = vec![
        ("date_2024", "2024-01-02T00:00:00"),
        ("leap_2024", "2024-02-29T00:00:00"),
        ("leap_2000", "2000-02-29T00:00:00"),
        ("nonleap_2100", "2100-03-01T00:00:00"),
        ("date_1900_01_01", "1900-01-01T00:00:00"),
        ("date_1900_02_28", "1900-02-28T00:00:00"),
        ("date_1900_03_01", "1900-03-01T00:00:00"),
        ("time_midnight", "1899-12-31T00:00:00"),
        ("time_hms", "1899-12-31T12:30:45"),
        ("time_milli", "1899-12-31T23:59:59.500"),
        ("dt_milli", "2025-10-13T12:59:02.400"),
        ("dt_year_end", "2024-12-31T23:59:59"),
        ("dt_unix_epoch", "1970-01-01T00:00:00"),
        ("dur_zero", "PT0.000S"),
        ("dur_12h", "PT43200.000S"),
        ("dur_36h", "PT129600.000S"),
        ("dur_78h", "PT280800.000S"),
        ("dur_25h_milli", "PT90061.234S"),
        ("dur_neg_36h", "-PT129600.000S"),
        ("dur_neg_subsec", "-PT0.086S"),
    ];

    let dates = [
        WriterDateTime::from_ymd(2024, 1, 2).unwrap(),
        WriterDateTime::from_ymd(2024, 2, 29).unwrap(),
        WriterDateTime::from_ymd(2000, 2, 29).unwrap(),
        WriterDateTime::from_ymd(2100, 3, 1).unwrap(),
        WriterDateTime::from_ymd(1900, 1, 1).unwrap(),
        WriterDateTime::from_ymd(1900, 2, 28).unwrap(),
        WriterDateTime::from_ymd(1900, 3, 1).unwrap(),
    ];
    let times = [
        WriterDateTime::from_hms(0, 0, 0).unwrap(),
        WriterDateTime::from_hms(12, 30, 45).unwrap(),
        WriterDateTime::from_hms_milli(23, 59, 59, 500).unwrap(),
    ];
    let datetimes = [
        WriterDateTime::from_ymd(2025, 10, 13)
            .unwrap()
            .and_hms_milli(12, 59, 2, 400)
            .unwrap(),
        WriterDateTime::from_ymd(2024, 12, 31)
            .unwrap()
            .and_hms(23, 59, 59)
            .unwrap(),
        WriterDateTime::from_ymd(1970, 1, 1)
            .unwrap()
            .and_hms(0, 0, 0)
            .unwrap(),
    ];
    let durations = [
        0.0_f64,
        0.5,
        1.5,
        3.25,
        90_061.234 / 86_400.0,
        -1.5,
        -0.000001,
    ];

    let mut row_idx = 1u32;
    for (label, dt) in rows[0..7].iter().map(|(l, _)| *l).zip(&dates) {
        ws.write_string(row_idx, 0, label).unwrap();
        ws.write_datetime_with_format(row_idx, 1, dt, &date_fmt)
            .unwrap();
        row_idx += 1;
    }
    for (label, tm) in rows[7..10].iter().map(|(l, _)| *l).zip(&times) {
        ws.write_string(row_idx, 0, label).unwrap();
        ws.write_datetime_with_format(row_idx, 1, tm, &time_fmt)
            .unwrap();
        row_idx += 1;
    }
    for (label, dt) in rows[10..13].iter().map(|(l, _)| *l).zip(&datetimes) {
        ws.write_string(row_idx, 0, label).unwrap();
        ws.write_datetime_with_format(row_idx, 1, dt, &dt_fmt)
            .unwrap();
        row_idx += 1;
    }
    for (label, dur) in rows[13..20].iter().map(|(l, _)| *l).zip(durations) {
        ws.write_string(row_idx, 0, label).unwrap();
        ws.write_number_with_format(row_idx, 1, dur, &dur_fmt)
            .unwrap();
        row_idx += 1;
    }

    let bytes = wb.save_to_buffer().unwrap();
    let result = import(&bytes, "generated.xlsx").unwrap();
    let expected: Vec<Vec<String>> = rows
        .iter()
        .map(|(k, v)| vec![(*k).to_owned(), (*v).to_owned()])
        .collect();
    assert_eq!(result.rows, expected);
    assert_eq!(result.column_types[1], vec!["datetime", "duration"]);
    let diag = result
        .diagnostics
        .iter()
        .find(|d| d.code == "dates_normalized")
        .unwrap();
    assert_eq!(diag.count, rows.len());
}

#[test]
fn xlsx_1900_system_covers_leap_bug_rounding_negatives_and_extended_years() {
    // Style IDs: 1=date(14), 2=time(21), 3=datetime(22), 4=duration(46)
    let cases: &[(u32, &str, &str)] = &[
        // 1900 epoch, pure time, and the Lotus/Excel 1900-02-29 bug (serial 60)
        (1, "0", "1899-12-31T00:00:00"),
        (2, "0.5", "1899-12-31T12:00:00"),
        (2, "0.18737500000000001", "1899-12-31T04:29:49.200"),
        (1, "1", "1900-01-01T00:00:00"),
        (1, "59", "1900-02-28T00:00:00"),
        (3, "59.5", "1900-02-28T12:00:00"),
        (1, "60", "1900-02-28T00:00:00"),
        (3, "60.5", "1900-02-28T12:00:00"),
        (1, "61", "1900-03-01T00:00:00"),
        (1, "366", "1900-12-31T00:00:00"),
        (1, "367", "1901-01-01T00:00:00"),
        // Millisecond rounding and midnight rollover
        (3, "45293.9999999", "2024-01-02T23:59:59.991"),
        (3, "45293.999999995", "2024-01-03T00:00:00"),
        (3, "44484.7916666667", "2021-10-15T19:00:00"),
        (3, "45943.541", "2025-10-13T12:59:02.400"),
        // Standard upper bound and 5-digit positive year
        (1, "2958465", "9999-12-31T00:00:00"),
        (1, "2958466", "+10000-01-01T00:00:00"),
        (1, "95051805", "+262142-12-31T00:00:00"),
        // Negative serials, year 0000, and negative years
        (3, "-0.5", "1899-12-30T12:00:00"),
        (1, "-1", "1899-12-30T00:00:00"),
        (3, "-1.5", "1899-12-29T12:00:00"),
        (1, "-693960", "0000-01-01T00:00:00"),
        (1, "-693961", "-0001-12-31T00:00:00"),
        (1, "-96439724", "-262143-01-01T00:00:00"),
        // Duration rounding to negative zero produces positive PT0.000S
        (4, "-0.000000001", "PT0.000S"),
        (4, "2.5", "PT216000.000S"),
        (4, "-2.5", "-PT216000.000S"),
    ];

    let mut xml = String::from(r#"<row r="1"><c r="A1" t="inlineStr"><is><t>V</t></is></c></row>"#);
    for (idx, (style, raw, _)) in cases.iter().enumerate() {
        let row = idx + 2;
        xml.push_str(&format!(
            r#"<row r="{row}"><c r="A{row}" s="{style}"><v>{raw}</v></c></row>"#
        ));
    }

    let data = xlsx_with_epoch(false, &xml);
    let result = import(&data, "1900-cases.xlsx").unwrap();
    let expected: Vec<Vec<String>> = cases
        .iter()
        .map(|(_, _, exp)| vec![(*exp).into()])
        .collect();
    assert_eq!(result.rows, expected);
}

#[test]
fn xlsx_1904_system_converts_epoch_leap_day_negatives_and_durations() {
    let cases: &[(u32, &str, &str)] = &[
        (1, "0", "1904-01-01T00:00:00"),
        (2, "0.5", "1904-01-01T12:00:00"),
        (1, "59", "1904-02-29T00:00:00"),
        (1, "60", "1904-03-01T00:00:00"),
        (1, "43831", "2024-01-02T00:00:00"),
        (3, "43831.9999999", "2024-01-02T23:59:59.991"),
        (3, "43831.999999995", "2024-01-03T00:00:00"),
        (1, "-1", "1903-12-31T00:00:00"),
        (3, "-1.5", "1903-12-30T12:00:00"),
        (1, "-1402", "1900-02-28T00:00:00"),
        (1, "-1403", "1900-02-28T00:00:00"),
        (1, "-1404", "1900-02-27T00:00:00"),
        (4, "1.5", "PT129600.000S"),
        (4, "-1.5", "-PT129600.000S"),
    ];

    let mut xml = String::from(r#"<row r="1"><c r="A1" t="inlineStr"><is><t>V</t></is></c></row>"#);
    for (idx, (style, raw, _)) in cases.iter().enumerate() {
        let row = idx + 2;
        xml.push_str(&format!(
            r#"<row r="{row}"><c r="A{row}" s="{style}"><v>{raw}</v></c></row>"#
        ));
    }

    let data = xlsx_with_epoch(true, &xml);
    let result = import(&data, "1904-cases.xlsx").unwrap();
    let expected: Vec<Vec<String>> = cases
        .iter()
        .map(|(_, _, exp)| vec![(*exp).into()])
        .collect();
    assert_eq!(result.rows, expected);
}

#[test]
fn out_of_range_datetimes_and_durations_return_errors() {
    // One day past +262142-12-31 and one day before -262143-01-01
    for raw in ["95051806", "100000000", "1e20", "-96439725", "-100000000"] {
        let data = xlsx_single_cell(false, 1, raw);
        let err = import(&data, "oob.xlsx").unwrap_err().to_string();
        assert_eq!(err, "日期超出可识别范围", "raw={raw}");
    }
    // Extreme negative datetime and duration values are rejected
    let huge_neg_dt = xlsx_single_cell(false, 1, "-1e20");
    assert!(import(&huge_neg_dt, "oob-neg-dt.xlsx").is_err());

    let huge_neg_dur = xlsx_single_cell(false, 4, "-1e20");
    assert!(import(&huge_neg_dur, "oob-neg-dur.xlsx").is_err());

    // 1904 epoch shifts positive values forward by 1462 days
    let oob_1904 = xlsx_single_cell(true, 1, "95050344");
    assert_eq!(
        import(&oob_1904, "oob-1904.xlsx").unwrap_err().to_string(),
        "日期超出可识别范围"
    );
}

fn build_xls_dates(date_1904: bool, cells: &[(u16, f64)]) -> Vec<u8> {
    let bof = biff_record(0x0809, &[0, 6, 5, 0, 0, 0, 0, 0]);
    let eof = biff_record(0x000a, &[]);
    let mut globals_extra = Vec::new();
    if date_1904 {
        globals_extra.extend(biff_record(0x0022, &1u16.to_le_bytes()));
    }
    for num_fmt in [0u16, 14, 46] {
        let mut xf = [0u8; 4];
        xf[2..4].copy_from_slice(&num_fmt.to_le_bytes());
        globals_extra.extend(biff_record(0x00e0, &xf));
    }
    let sheet_offset = (bof.len() + 4 + 13 + globals_extra.len() + eof.len()) as u32;
    let mut bound = sheet_offset.to_le_bytes().to_vec();
    bound.extend_from_slice(&[0, 0, 5, 0]);
    bound.extend_from_slice(b"Sheet");

    let mut workbook = [
        bof,
        biff_record(0x0085, &bound),
        globals_extra,
        eof.clone(),
        biff_record(0x0809, &[0, 6, 0x10, 0, 0, 0, 0, 0]),
    ]
    .concat();

    // Header row 0: "V"
    let mut header = 0u16.to_le_bytes().to_vec();
    header.extend_from_slice(&[0, 0, 0, 0]);
    header.extend_from_slice(&1u16.to_le_bytes());
    header.push(0);
    header.push(b'V');
    workbook.extend(biff_record(0x0204, &header));

    for (idx, (xf_idx, value)) in cells.iter().enumerate() {
        let row = (idx + 1) as u16;
        let mut body = Vec::with_capacity(14);
        body.extend_from_slice(&row.to_le_bytes());
        body.extend_from_slice(&0u16.to_le_bytes());
        body.extend_from_slice(&xf_idx.to_le_bytes());
        body.extend_from_slice(&value.to_le_bytes());
        workbook.extend(biff_record(0x0203, &body));
    }
    workbook.extend(eof);

    let mut cfb =
        cfb::CompoundFile::create_with_version(cfb::Version::V3, Cursor::new(Vec::new())).unwrap();
    cfb.create_stream("Workbook")
        .unwrap()
        .write_all(&workbook)
        .unwrap();
    cfb.into_inner().into_inner()
}

fn build_xlsb_dates(date_1904: bool, cells: &[(u32, f64)]) -> Vec<u8> {
    let bundle = [vec![0; 8], wide("id1"), wide("Sheet")].concat();
    let mut workbook = Vec::new();
    if date_1904 {
        workbook.extend(binary_record(0x0099, &[1u8]));
    }
    workbook.extend(binary_record(0x009c, &bundle));
    workbook.extend(binary_record(0x0090, &[]));
    workbook.extend(binary_record(0x0084, &[]));

    let mut styles = binary_record(0x0269, &3u32.to_le_bytes());
    for num_fmt in [0u16, 14, 46] {
        let mut xf = [0u8; 4];
        xf[2..4].copy_from_slice(&num_fmt.to_le_bytes());
        styles.extend(binary_record(0x002f, &xf));
    }

    let mut sheet = [binary_record(0x0094, &[0; 16]), binary_record(0x0091, &[])].concat();
    sheet.extend(binary_record(0x0000, &0u32.to_le_bytes()));
    sheet.extend(binary_record(0x0006, &[vec![0; 8], wide("V")].concat()));
    for (idx, (style_idx, value)) in cells.iter().enumerate() {
        let row = (idx + 1) as u32;
        sheet.extend(binary_record(0x0000, &row.to_le_bytes()));
        let mut body = Vec::with_capacity(16);
        body.extend_from_slice(&0u32.to_le_bytes());
        body.extend_from_slice(&style_idx.to_le_bytes());
        body.extend_from_slice(&value.to_le_bytes());
        sheet.extend(binary_record(0x0005, &body));
    }
    sheet.extend(binary_record(0x0092, &[]));

    zip_files(&[
        ("xl/workbook.bin", workbook),
        ("xl/styles.bin", styles),
        ("xl/worksheets/sheet1.bin", sheet),
        (
            "xl/_rels/workbook.bin.rels",
            br#"<Relationships><Relationship Id="id1" Target="worksheets/sheet1.bin"/></Relationships>"#
                .to_vec(),
        ),
    ])
}

#[test]
fn xls_and_xlsb_respect_1900_and_1904_epochs_and_durations() {
    let xls_1900 = build_xls_dates(false, &[(1, 60.0), (1, 45293.5), (2, 1.5)]);
    assert_eq!(
        import(&xls_1900, "d1900.xls").unwrap().rows,
        vec![
            vec!["1900-02-28T00:00:00"],
            vec!["2024-01-02T12:00:00"],
            vec!["PT129600.000S"],
        ]
    );

    let xls_1904 = build_xls_dates(true, &[(1, 0.0), (1, 59.0), (1, 43831.0), (2, 1.5)]);
    assert_eq!(
        import(&xls_1904, "d1904.xls").unwrap().rows,
        vec![
            vec!["1904-01-01T00:00:00"],
            vec!["1904-02-29T00:00:00"],
            vec!["2024-01-02T00:00:00"],
            vec!["PT129600.000S"],
        ]
    );

    let xlsb_1900 = build_xlsb_dates(false, &[(1, 60.0), (1, 45293.5), (2, 1.5)]);
    assert_eq!(
        import(&xlsb_1900, "d1900.xlsb").unwrap().rows,
        vec![
            vec!["1900-02-28T00:00:00"],
            vec!["2024-01-02T12:00:00"],
            vec!["PT129600.000S"],
        ]
    );

    let xlsb_1904 = build_xlsb_dates(true, &[(1, 0.0), (1, 59.0), (1, 43831.0), (2, 1.5)]);
    assert_eq!(
        import(&xlsb_1904, "d1904.xlsb").unwrap().rows,
        vec![
            vec!["1904-01-01T00:00:00"],
            vec!["1904-02-29T00:00:00"],
            vec!["2024-01-02T00:00:00"],
            vec!["PT129600.000S"],
        ]
    );
}
