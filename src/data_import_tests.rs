use super::*;
use std::io::Write;
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

fn zip_files(files: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    for (name, content) in files {
        writer.start_file(*name, options).unwrap();
        writer.write_all(content).unwrap();
    }
    writer.finish().unwrap().into_inner()
}

fn xlsx(sheet_data: &str) -> Vec<u8> {
    zip_files(&[
        ("_rels/.rels", br#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/></Relationships>"#.to_vec()),
        ("xl/workbook.xml", br#"<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="Sheet1" sheetId="1" r:id="rId1"/><sheet name="Second" sheetId="2" r:id="rId2"/></sheets></workbook>"#.to_vec()),
        ("xl/_rels/workbook.xml.rels", br#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet2.xml"/></Relationships>"#.to_vec()),
        ("xl/worksheets/sheet1.xml", format!(r#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData>{sheet_data}</sheetData><mergeCells><mergeCell ref="A4:B4"/></mergeCells></worksheet>"#).into_bytes()),
        ("xl/worksheets/sheet2.xml", br#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>Code</t></is></c></row><row r="2"><c r="A2" t="inlineStr"><is><t>0007</t></is></c></row></sheetData></worksheet>"#.to_vec()),
        ("xl/styles.xml", br#"<styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><numFmts count="2"><numFmt numFmtId="164" formatCode="000000"/><numFmt numFmtId="165" formatCode="0.00%"/></numFmts><cellXfs count="4"><xf numFmtId="0"/><xf numFmtId="14"/><xf numFmtId="164"/><xf numFmtId="165"/></cellXfs></styleSheet>"#.to_vec()),
    ])
}

fn ods(rows: &str) -> Vec<u8> {
    zip_files(&[
        ("mimetype", b"application/vnd.oasis.opendocument.spreadsheet".to_vec()),
        ("META-INF/manifest.xml", br#"<manifest:manifest xmlns:manifest="urn:oasis:names:tc:opendocument:xmlns:manifest:1.0"><manifest:file-entry manifest:full-path="/" manifest:media-type="application/vnd.oasis.opendocument.spreadsheet"/></manifest:manifest>"#.to_vec()),
        ("content.xml", format!(r#"<office:document-content xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0"><office:body><office:spreadsheet><table:table table:name="Data">{rows}</table:table></office:spreadsheet></office:body></office:document-content>"#).into_bytes()),
    ])
}

fn import(data: &[u8], name: &str) -> Result<ImportedData> {
    inspect_import(data, name, None, 1, None, "auto")
}

#[test]
fn csv_preserves_zeroes_blanks_multiline_and_normalizes_headers() {
    let result = import(
        b"id,,id,id_2\r\n0000000000000000001,,\"first\nsecond\",=1+1\r\n",
        "data.csv",
    )
    .unwrap();
    assert_eq!(result.columns, ["id", "列2", "id_2", "id_2_2"]);
    assert_eq!(
        result.rows,
        [vec!["0000000000000000001", "", "first\nsecond", "=1+1"]]
    );
    assert_eq!(result.formula_cells, 0);
    assert_eq!(result.column_mappings[1].original, "");
    assert!(
        result
            .diagnostics
            .iter()
            .any(|item| item.code == "multiline")
    );
    assert!(
        result
            .diagnostics
            .iter()
            .any(|item| item.code == "literal_formula_like")
    );
}

#[test]
fn tsv_and_nonfirst_headers_use_logical_records() {
    let result = inspect_import(
        "说明\n编号\t名称\n0005\t打印机\n".as_bytes(),
        "data.tsv",
        None,
        2,
        None,
        "utf-8",
    )
    .unwrap();
    assert_eq!(result.columns, ["编号", "名称"]);
    assert_eq!(result.rows[0], ["0005", "打印机"]);
    let result = inspect_import(b"A;B\n001;002\n", "data.csv", None, 1, Some(';'), "auto").unwrap();
    assert_eq!(result.rows[0], ["001", "002"]);
}

#[test]
fn malformed_csv_quotes_are_rejected_instead_of_merging_rows() {
    assert!(import(b"id,name\n1,\"unfinished\n2,lost", "data.csv").is_err());
    assert!(import(b"id,name\n1,\"closed\"tail", "data.csv").is_err());
    assert_eq!(
        import(b"id,name\n1,\"a\"\"b\"", "data.csv").unwrap().rows[0][1],
        "a\"b"
    );
}

#[test]
fn handles_utf16_bom_and_explicit_gbk_without_replacement() {
    let text = "编号,值\n0001,你好\n";
    let mut utf16 = vec![0xff, 0xfe];
    for unit in text.encode_utf16() {
        utf16.extend_from_slice(&unit.to_le_bytes());
    }
    assert_eq!(import(&utf16, "data.csv").unwrap().rows[0][1], "你好");
    let (gbk, _, errors) = encoding_rs::GBK.encode(text);
    assert!(!errors);
    let result = inspect_import(&gbk, "data.csv", None, 1, None, "gbk").unwrap();
    assert_eq!(result.rows[0][0], "0001");
    assert!(import(&gbk, "data.csv").is_err());
    assert!(inspect_import(b"a\nb", "data.csv", None, 1, None, "unknown-encoding").is_err());
}

#[test]
fn xlsx_reads_sheets_cached_formulas_dates_and_missing_cache() {
    let data = xlsx(
        r#"<row r="1"><c r="A1" t="inlineStr"><is><t>ID</t></is></c><c r="B1" t="inlineStr"><is><t>Date</t></is></c><c r="C1" t="inlineStr"><is><t>Formula</t></is></c><c r="D1" t="inlineStr"><is><t>Missing</t></is></c></row><row r="2"><c r="A2" t="inlineStr"><is><t>00012345678901234567890</t></is></c><c r="B2" s="1"><v>45293</v></c><c r="C2"><f>1+1</f><v>2</v></c><c r="D2"><f>2+2</f></c></row>"#,
    );
    let result = import(&data, "input.xlsx").unwrap();
    assert_eq!(result.sheets, ["Sheet1", "Second"]);
    assert_eq!(result.rows[0][0], "00012345678901234567890");
    assert_eq!(result.rows[0][1], "2024-01-02T00:00:00");
    assert_eq!(result.rows[0][2], "2");
    assert_eq!(result.rows[0][3], "");
    assert_eq!(result.formula_cells, 2);
    assert!(
        result
            .diagnostics
            .iter()
            .any(|item| item.code == "formula_cache_missing_or_blank")
    );
    assert!(
        result
            .diagnostics
            .iter()
            .any(|item| item.code == "merged_cells")
    );
    let other = inspect_import(&data, "input.xlsx", Some("Second"), 1, None, "auto").unwrap();
    assert_eq!(other.rows[0][0], "0007");
    assert!(inspect_import(&data, "input.xlsx", Some("Absent"), 1, None, "auto").is_err());
}

#[test]
fn xlsx_sparse_coordinates_do_not_allocate_giant_ranges() {
    let data = xlsx(
        r#"<row r="1"><c r="A1" t="inlineStr"><is><t>id</t></is></c></row><row r="1048576"><c r="XFD1048576"><v>1</v></c></row>"#,
    );
    assert!(import(&data, "huge.xlsx").is_err());
}

#[test]
fn xlsx_preserves_zero_fill_integer_format_and_flags_complex_formats() {
    let data = xlsx(
        r#"<row r="1"><c r="A1" t="inlineStr"><is><t>Code</t></is></c><c r="B1" t="inlineStr"><is><t>Rate</t></is></c></row><row r="2"><c r="A2" s="2"><f>100+23</f><v>123</v></c><c r="B2" s="3"><v>0.125</v></c></row>"#,
    );
    let result = import(&data, "number-formats.xlsx").unwrap();
    assert_eq!(result.rows[0], ["000123", "0.125"]);
    assert_eq!(result.formula_cells, 1);
    assert!(
        result
            .diagnostics
            .iter()
            .any(|item| item.code == "zero_padding_preserved")
    );
    assert!(
        result
            .diagnostics
            .iter()
            .any(|item| item.code == "complex_number_format")
    );
}

#[test]
fn ods_reads_repeated_values_without_formula_execution() {
    let data = ods(
        r#"<table:table-row><table:table-cell office:value-type="string"><text:p>ID</text:p></table:table-cell><table:table-cell office:value-type="string"><text:p>Value</text:p></table:table-cell></table:table-row><table:table-row table:number-rows-repeated="2"><table:table-cell office:value-type="string"><text:p>0003</text:p></table:table-cell><table:table-cell table:formula="of:=1+1" office:value-type="float" office:value="2"/></table:table-row>"#,
    );
    let result = import(&data, "input.ods").unwrap();
    assert_eq!(result.total_rows, 2);
    assert_eq!(result.rows[1], ["0003", "2"]);
    assert_eq!(result.formula_cells, 2);
}

#[test]
fn shared_string_count_must_fit_the_records_in_the_workbook() {
    let check = |count| {
        let data = zip_files(&[(
            "xl/sharedStrings.xml",
            format!(r#"<sst uniqueCount="{count}"><si><t>A</t></si></sst>"#).into_bytes(),
        )]);
        guard::archive(&data, false)
    };
    assert!(check(1).is_ok());
    assert!(check(2).is_err());
    let malformed = zip_files(&[(
        "xl/sharedStrings.xml",
        br#"<sst uniqueCount="two"/>"#.to_vec(),
    )]);
    assert_eq!(
        guard::archive(&malformed, false).unwrap_err().to_string(),
        "工作簿文字数量无效"
    );
}

#[test]
fn ods_guard_budgets_expanded_text_before_reading_cells() {
    // Exercise only the preflight on excessive declarations.
    let repeated = format!(
        r#"<table:table-row table:number-rows-repeated="2"><table:table-cell office:value-type="string"><text:p><text:s text:c="{}"/></text:p></table:table-cell></table:table-row>"#,
        MAX_TEXT / 2 + 1
    );
    assert!(guard::archive(&ods(&repeated), true).is_err());
    let small = ods(
        r#"<table:table-row><table:table-cell office:value-type="string"><text:p>A<text:s text:c="3"/>B</text:p></table:table-cell></table:table-row>"#,
    );
    assert_eq!(import(&small, "sample.ods").unwrap().columns, ["A   B"]);
    let malformed = ods(
        r#"<table:table-row><table:table-cell office:value-type="string"><text:p><text:s text:c="two"/></text:p></table:table-cell></table:table-row>"#,
    );
    assert_eq!(
        guard::archive(&malformed, true).unwrap_err().to_string(),
        "空格数量无效"
    );
}

#[test]
fn rejects_ods_repeat_bombs_and_xml_entities_before_parsing() {
    let data = ods(
        r#"<table:table-row table:number-rows-repeated="1048576"><table:table-cell office:value-type="string"><text:p>x</text:p></table:table-cell></table:table-row>"#,
    );
    assert!(
        import(&data, "bomb.ods")
            .unwrap_err()
            .to_string()
            .contains("行列")
    );
    let xml = zip_files(&[(
        "xl/workbook.xml",
        b"<!DOCTYPE a [<!ENTITY b 'x'>]><a>&b;</a>".to_vec(),
    )]);
    assert!(
        guard::archive(&xml, false)
            .unwrap_err()
            .to_string()
            .contains("不支持的内容结构")
    );
}

#[test]
fn rejects_row_column_cell_and_package_limits() {
    let too_many_rows = format!("id\n{}", "a\n".repeat(10_001));
    assert!(import(too_many_rows.as_bytes(), "rows.csv").is_err());
    let too_many_columns = vec!["a"; 201].join(",");
    assert!(import(too_many_columns.as_bytes(), "cols.csv").is_err());
    let long = format!("id\n{}", "a".repeat(32_768));
    assert!(import(long.as_bytes(), "cell.csv").is_err());
    let entries: Vec<_> = (0..2049)
        .map(|index| (format!("part{index}"), vec![0]))
        .collect();
    let refs: Vec<_> = entries
        .iter()
        .map(|(name, data)| (name.as_str(), data.clone()))
        .collect();
    assert!(guard::archive(&zip_files(&refs), false).is_err());
    let oversized = zip_files(&[("large.xml", vec![b' '; 16 * 1024 * 1024 + 1])]);
    assert!(guard::archive(&oversized, false).is_err());
}

fn biff_record(kind: u16, body: &[u8]) -> Vec<u8> {
    [
        kind.to_le_bytes().as_slice(),
        (body.len() as u16).to_le_bytes().as_slice(),
        body,
    ]
    .concat()
}

fn legacy_xls(huge: bool) -> Vec<u8> {
    let bof = biff_record(0x0809, &[0, 6, 5, 0, 0, 0, 0, 0]);
    let eof = biff_record(0x000a, &[]);
    let sheet_offset = (bof.len() + 4 + 13 + eof.len()) as u32;
    let mut bound = sheet_offset.to_le_bytes().to_vec();
    bound.extend_from_slice(&[0, 0, 5, 0]);
    bound.extend_from_slice(b"Sheet");
    let mut workbook = [
        bof,
        biff_record(0x0085, &bound),
        eof.clone(),
        biff_record(0x0809, &[0, 6, 0x10, 0, 0, 0, 0, 0]),
    ]
    .concat();
    let mut dimensions = vec![0; 14];
    dimensions[4..8].copy_from_slice(&(if huge { 1_048_576u32 } else { 2 }).to_le_bytes());
    dimensions[10..12].copy_from_slice(&1u16.to_le_bytes());
    workbook.extend(biff_record(0x0200, &dimensions));
    for (row, text) in [(0u16, "ID"), (1, "00042")] {
        let mut body = row.to_le_bytes().to_vec();
        body.extend_from_slice(&[0, 0, 0, 0]);
        body.extend_from_slice(&(text.len() as u16).to_le_bytes());
        body.push(0);
        body.extend_from_slice(text.as_bytes());
        workbook.extend(biff_record(0x0204, &body));
    }
    workbook.extend(eof);
    let mut cfb = cfb::CompoundFile::create(Cursor::new(Vec::new())).unwrap();
    cfb.create_stream("Workbook")
        .unwrap()
        .write_all(&workbook)
        .unwrap();
    cfb.into_inner().into_inner()
}

#[test]
fn worksheet_offsets_must_point_to_validated_record_boundaries() {
    use std::io::{Read, Seek, SeekFrom};
    let mut file = cfb::CompoundFile::open(Cursor::new(legacy_xls(false))).unwrap();
    {
        let mut workbook = file.open_stream("Workbook").unwrap();
        let first_offset = (biff_record(0x0809, &[0; 8]).len() + 4) as u64;
        workbook.seek(SeekFrom::Start(first_offset)).unwrap();
        let mut bytes = [0; 4];
        workbook.read_exact(&mut bytes).unwrap();
        let offset = u32::from_le_bytes(bytes);
        workbook.seek(SeekFrom::Start(first_offset)).unwrap();
        workbook.write_all(&(offset + 1).to_le_bytes()).unwrap();
    }
    assert!(guard::legacy_xls(&file.into_inner().into_inner()).is_err());
}

// Some office suites write sibling trees with two adjacent red nodes. The
// format forbids it, but such files are common and read correctly.
#[test]
fn xls_accepts_directory_colouring_written_by_other_office_suites() {
    let mut file = cfb::CompoundFile::open(Cursor::new(legacy_xls(false))).unwrap();
    for name in ["A", "B"] {
        file.create_stream(name).unwrap().write_all(b"x").unwrap();
    }
    let mut bytes = file.into_inner().into_inner();
    let shift = u16::from_le_bytes([bytes[30], bytes[31]]);
    let first = u32::from_le_bytes(bytes[48..52].try_into().unwrap()) as usize;
    let directory = (first + 1) << shift;
    for entry in bytes[directory..directory + (1 << shift)]
        .as_chunks_mut::<128>()
        .0
    {
        if entry[66] == 2 {
            entry[67] = 0;
        }
    }
    assert!(cfb::CompoundFile::open_strict(Cursor::new(&bytes)).is_err());
    assert_eq!(import(&bytes, "file.xls").unwrap().rows[0][0], "00042");
}

#[test]
fn xls_preserves_text_and_rejects_declared_dimension_bombs() {
    assert_eq!(
        import(&legacy_xls(false), "file.xls").unwrap().rows[0][0],
        "00042"
    );
    assert!(
        import(&legacy_xls(true), "bomb.xls")
            .unwrap_err()
            .to_string()
            .contains("行列")
    );
    assert!(
        import(&legacy_xls(false), "encrypted.xlsx")
            .unwrap_err()
            .to_string()
            .contains("密码")
    );
}

fn binary_record(kind: u32, body: &[u8]) -> Vec<u8> {
    let mut bytes = Vec::new();
    for mut value in [kind, body.len() as u32] {
        loop {
            let low = (value & 0x7f) as u8;
            value >>= 7;
            bytes.push(low | if value != 0 { 0x80 } else { 0 });
            if value == 0 {
                break;
            }
        }
    }
    bytes.extend_from_slice(body);
    bytes
}
fn wide(value: &str) -> Vec<u8> {
    let words: Vec<_> = value.encode_utf16().collect();
    let mut bytes = (words.len() as u32).to_le_bytes().to_vec();
    for word in words {
        bytes.extend_from_slice(&word.to_le_bytes());
    }
    bytes
}

#[test]
fn xlsb_streams_cells_and_rejects_truncated_record_lengths() {
    let bundle = [vec![0; 8], wide("id1"), wide("Sheet")].concat();
    let workbook = [
        binary_record(0x009c, &bundle),
        binary_record(0x0090, &[]),
        binary_record(0x0084, &[]),
    ]
    .concat();
    let mut sheet = [binary_record(0x0094, &[0; 16]), binary_record(0x0091, &[])].concat();
    for (row, text) in [(0u32, "ID"), (1, "0006")] {
        sheet.extend(binary_record(0x0000, &row.to_le_bytes()));
        sheet.extend(binary_record(0x0006, &[vec![0; 8], wide(text)].concat()));
    }
    sheet.extend(binary_record(0x0092, &[]));
    let data = zip_files(&[("xl/workbook.bin", workbook), ("xl/worksheets/sheet1.bin", sheet),
        ("xl/_rels/workbook.bin.rels", br#"<Relationships><Relationship Id="id1" Target="worksheets/sheet1.bin"/></Relationships>"#.to_vec())]);
    assert_eq!(import(&data, "file.xlsb").unwrap().rows[0][0], "0006");
    let broken = zip_files(&[("xl/workbook.bin", vec![1, 0xff, 0xff, 0xff, 0x7f])]);
    assert!(guard::archive(&broken, false).is_err());
    let oversized_row = zip_files(&[(
        "xl/worksheets/sheet1.bin",
        binary_record(0, &1_048_577u32.to_le_bytes()),
    )]);
    assert!(guard::archive(&oversized_row, false).is_err());
}

#[test]
fn macro_workbook_is_read_only_and_long_numeric_ids_warn() {
    let data = xlsx(
        r#"<row r="1"><c r="A1" t="inlineStr"><is><t>id</t></is></c></row><row r="2"><c r="A2"><v>123456789012345678</v></c></row>"#,
    );
    let result = import(&data, "data.xlsm").unwrap();
    assert!(
        result
            .diagnostics
            .iter()
            .any(|item| item.code == "macros_ignored")
    );
    assert!(
        result
            .diagnostics
            .iter()
            .any(|item| item.code == "numeric_identifier_precision")
    );
}

#[path = "data_import_datetime_tests.rs"]
mod datetime_tests;
#[path = "data_import_xls_tests.rs"]
mod xls_tests;
