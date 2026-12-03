//! Bounds checked before third-party workbook readers allocate dense ranges.
use anyhow::{Context, Result, bail, ensure};
use quick_xml::{Reader, events::Event};
use std::{
    collections::HashSet,
    io::{Cursor, Read},
};

#[path = "data_import_xls.rs"]
mod xls;

pub(super) const MAX_ROWS: usize = 10_000;
pub(super) const MAX_COLS: usize = 200;
pub(super) const MAX_PHYSICAL_ROWS: usize = 20_000;
pub(super) const MAX_TEXT: usize = 8 * 1024 * 1024;
const MAX_ENTRY: u64 = 16 * 1024 * 1024;
const MAX_EXPANDED: u64 = 64 * 1024 * 1024;
pub(super) const MAX_XLS_TEXT: u64 = 64 * 1024 * 1024;
const MAX_GRID: u64 = (MAX_ROWS as u64 + 1) * MAX_COLS as u64;

#[derive(Debug, Default)]
pub(super) struct Facts {
    pub merged: bool,
    pub macros: bool,
    pub external_links: bool,
}

pub(super) fn archive(bytes: &[u8], is_ods: bool) -> Result<Facts> {
    let mut zip =
        zip::ZipArchive::new(Cursor::new(bytes)).context("文件损坏、已加密或格式不支持")?;
    ensure!(zip.len() <= 2048, "工作簿内容过多，超出限制");
    let mut total = 0u64;
    let mut seen = HashSet::new();
    let mut facts = Facts::default();
    for index in 0..zip.len() {
        let mut entry = zip
            .by_index(index)
            .context("无法读取工作簿，不支持加密文件")?;
        let name = entry.name()?.into_owned();
        ensure!(seen.insert(name.clone()), "工作簿文件结构异常");
        ensure!(entry.enclosed_name().is_some(), "工作簿文件结构异常");
        ensure!(!entry.encrypted(), "不支持加密的工作簿");
        ensure!(entry.size() <= MAX_ENTRY, "工作簿单个内容超过 16 MB");
        if entry.is_dir() {
            continue;
        }
        let mut data = Vec::new();
        entry
            .by_ref()
            .take(MAX_ENTRY + 1)
            .read_to_end(&mut data)
            .context("工作簿文件损坏，无法解压")?;
        ensure!(data.len() as u64 <= MAX_ENTRY, "工作簿单个内容超过 16 MB");
        ensure!(data.len() as u64 == entry.size(), "工作簿文件损坏");
        total = total
            .checked_add(data.len() as u64)
            .context("工作簿解压后体积超限")?;
        ensure!(total <= MAX_EXPANDED, "工作簿解压后超过 64 MB");
        let lower = name.to_ascii_lowercase();
        facts.macros |= lower.ends_with("vbaproject.bin");
        facts.external_links |= lower.contains("externallinks/");
        if lower.ends_with(".xml") || lower.ends_with(".rels") {
            xml(&data, is_ods && name == "content.xml", &mut facts)?;
        } else if lower.ends_with(".bin")
            && (matches!(
                lower.as_str(),
                "xl/workbook.bin" | "xl/sharedstrings.bin" | "xl/styles.bin"
            ) || lower.starts_with("xl/worksheets/")
                || lower.starts_with("xl/externallinks/"))
        {
            binary_records(&data, lower.starts_with("xl/worksheets/"))?;
        }
    }
    Ok(facts)
}

// ODS stores repeated empty tails. They may be skipped, but a subsequent cell would
// force Calamine to expand them, so reject that case before invoking the library.
fn xml(data: &[u8], ods: bool, facts: &mut Facts) -> Result<()> {
    let mut reader = Reader::from_reader(Cursor::new(data));
    reader.config_mut().expand_empty_elements = true;
    let mut buf = Vec::new();
    let mut xml_version = quick_xml::XmlVersion::default();
    let (mut depth, mut events) = (0u32, 0usize);
    let (mut declared_strings, mut string_items) = (0usize, 0usize);
    let (mut row, mut column, mut row_repeat, mut cell_repeat) = (0u64, 0u64, 1u64, 1u64);
    let (mut cell_value, mut cell_text, mut in_cell) = (false, 0u64, false);
    let (mut in_sheet, mut in_row, mut first_paragraph) = (false, false, true);
    let (mut total_text, mut total_area, mut sheet_max_row, mut sheet_max_col) =
        (0u64, 0u64, 0u64, 0u64);
    loop {
        events += 1;
        ensure!(events <= 4_000_000, "工作簿内容过多，超出限制");
        match reader.read_event_into(&mut buf).context("工作簿文件损坏")? {
            Event::Decl(declaration) => xml_version = declaration.xml_version()?,
            Event::DocType(_) => bail!("工作簿含不支持的内容结构"),
            Event::Start(e) => {
                depth += 1;
                ensure!(depth <= 64, "工作簿结构嵌套过深");
                let local = e.local_name();
                let name = local.as_ref();
                ensure!(name != "encryption-data", "不支持加密的工作簿");
                facts.merged |= matches!(name, "mergeCell" | "covered-table-cell");
                if !ods && name == "sst" {
                    if let Some(attr) = e.try_get_attribute("uniqueCount")? {
                        let count = attr
                            .normalized_value(xml_version)?
                            .parse::<usize>()
                            .context("工作簿文字数量无效")?;
                        declared_strings = declared_strings.max(count);
                    }
                } else if name == "si" {
                    string_items += 1;
                }
                if ods {
                    // Match the same qualified element and attribute names as the workbook reader.
                    let tag = e.name();
                    match tag.as_ref() {
                        "table:table" => {
                            ensure!(!in_sheet, "工作表结构无效");
                            in_sheet = true;
                            row = 0;
                            sheet_max_row = 0;
                            sheet_max_col = 0;
                        }
                        "table:table-row" => {
                            ensure!(in_sheet && !in_row, "工作表结构无效");
                            in_row = true;
                            column = 0;
                            row_repeat = 1;
                        }
                        "table:table-cell" | "table:covered-table-cell" => {
                            ensure!(in_row && !in_cell, "工作表结构无效");
                            ensure!(column <= MAX_COLS as u64, "工作表列数超出限制");
                            cell_repeat = 1;
                            cell_value = false;
                            cell_text = 0;
                            in_cell = true;
                            first_paragraph = true;
                        }
                        "text:s" if in_cell => {
                            let count = e
                                .try_get_attribute("text:c")?
                                .map(|attr| -> Result<u64> {
                                    attr.normalized_value(xml_version)?
                                        .parse()
                                        .context("空格数量无效")
                                })
                                .transpose()?
                                .unwrap_or(1);
                            cell_text = cell_text.saturating_add(count);
                            ensure!(cell_text <= MAX_TEXT as u64, "文本总量超过 8 MB");
                            cell_value |= count > 0;
                        }
                        "text:p" if in_cell => {
                            cell_text += u64::from(!first_paragraph);
                            first_paragraph = false;
                        }
                        "text:tab" | "text:line-break" if in_cell => {
                            cell_value = true;
                            cell_text += 1;
                        }
                        _ => {}
                    }
                    for attribute in e.attributes() {
                        let attribute = attribute?;
                        let value = attribute.normalized_value(xml_version)?;
                        match attribute.key.as_ref() {
                            "table:number-rows-repeated" if tag.as_ref() == "table:table-row" => {
                                row_repeat = repeat(&value)?
                            }
                            "table:number-columns-repeated"
                                if matches!(
                                    tag.as_ref(),
                                    "table:table-cell" | "table:covered-table-cell"
                                ) =>
                            {
                                cell_repeat = repeat(&value)?
                            }
                            "office:value-type" if in_cell && value == "string" => {
                                cell_value = true
                            }
                            "office:value"
                            | "office:date-value"
                            | "office:time-value"
                            | "office:boolean-value"
                            | "office:string-value"
                            | "table:formula"
                                if in_cell =>
                            {
                                cell_value = true;
                                cell_text += value.len() as u64;
                            }
                            "table:number-columns-spanned" | "table:number-rows-spanned" => {
                                facts.merged = true
                            }
                            _ => {}
                        }
                    }
                }
            }
            Event::Text(e) if ods && in_cell => {
                cell_value |= !e.as_ref().is_empty();
                cell_text = cell_text
                    .checked_add(e.as_ref().len() as u64)
                    .context("工作表内容超出限制")?;
            }
            Event::CData(e) if ods && in_cell => {
                cell_value |= !e.as_ref().is_empty();
                cell_text += e.as_ref().len() as u64;
            }
            Event::GeneralRef(e) if ods && in_cell => {
                cell_value = true;
                cell_text += e.resolve_char_ref()?.map_or(1, char::len_utf8) as u64;
            }
            Event::End(e) => {
                ensure!(depth > 0, "工作簿文件损坏");
                depth -= 1;
                if ods {
                    match e.name().as_ref() {
                        "table:table-cell" | "table:covered-table-cell" => {
                            let end_column = column
                                .checked_add(cell_repeat)
                                .context("工作表列数超出限制")?;
                            if cell_value {
                                let end_row =
                                    row.checked_add(row_repeat).context("工作表行数超出限制")?;
                                ensure!(
                                    end_row <= MAX_PHYSICAL_ROWS as u64
                                        && end_column <= MAX_COLS as u64,
                                    "工作表超出行列上限"
                                );
                                sheet_max_row = sheet_max_row.max(end_row);
                                sheet_max_col = sheet_max_col.max(end_column);
                                total_text = total_text
                                    .checked_add(
                                        cell_text
                                            .saturating_mul(cell_repeat)
                                            .saturating_mul(row_repeat),
                                    )
                                    .context("工作表内容超出限制")?;
                                ensure!(total_text <= MAX_TEXT as u64, "文本总量超过 8 MB");
                            }
                            column = end_column;
                            in_cell = false;
                        }
                        "table:table-row" => {
                            in_row = false;
                            row = row.checked_add(row_repeat).context("工作表行数超出限制")?
                        }
                        "table:table" => {
                            in_sheet = false;
                            total_area += sheet_max_row.saturating_mul(sheet_max_col);
                            ensure!(total_area <= MAX_GRID, "工作表区域过大，超出限制");
                        }
                        _ => {}
                    }
                }
            }
            Event::Eof => {
                ensure!(depth == 0, "工作簿文件损坏");
                ensure!(declared_strings <= string_items, "工作簿文字数量不符");
                break;
            }
            _ => {}
        }
        buf.clear();
    }
    Ok(())
}

fn repeat(value: &str) -> Result<u64> {
    let count: u64 = value.parse().context("工作表行列范围无效")?;
    ensure!((1..=1_048_576).contains(&count), "工作表行列范围超限");
    Ok(count)
}

// XLSB's 1–2 byte record type + 1–4 byte length comes from Calamine 0.38
// src/xlsb/mod.rs RecordIter. Validate lengths BEFORE its fill_buffer resizes.
fn binary_records(data: &[u8], worksheet: bool) -> Result<()> {
    let mut offset = 0;
    let mut records = 0;
    while offset < data.len() {
        records += 1;
        ensure!(records <= 2_200_000, "表格记录超限");
        let kind = varint(data, &mut offset, 2)?;
        let size = varint(data, &mut offset, 4)? as usize;
        let end = offset.checked_add(size).context("表格文件损坏")?;
        ensure!(end <= data.len(), "表格文件损坏");
        if worksheet {
            if kind == 0 {
                ensure!(
                    size >= 4 && u32le(&data[offset..]) < MAX_PHYSICAL_ROWS as u32,
                    "表格行数超限"
                );
            } else if (1..=11).contains(&kind) {
                ensure!(
                    size >= 8 && u32le(&data[offset..]) < MAX_COLS as u32,
                    "表格列数超过 200"
                );
            } else if kind == 0x0094 {
                ensure!(size >= 16, "表格文件损坏");
            }
        }
        if kind == 0x016a {
            ensure!(size >= 4, "表格文件损坏");
            let count = u32le(&data[offset..]) as usize;
            ensure!(
                count <= 4096 && count <= (size - 4) / 12,
                "表格文件结构异常"
            );
        }
        offset = end;
    }
    Ok(())
}

fn varint(data: &[u8], offset: &mut usize, max_bytes: usize) -> Result<u32> {
    let mut result = 0;
    for index in 0..max_bytes {
        let byte = *data.get(*offset).context("表格文件损坏")?;
        *offset += 1;
        result |= ((byte & 0x7f) as u32) << (7 * index);
        if byte & 0x80 == 0 {
            return Ok(result);
        }
    }
    bail!("表格文件损坏")
}

pub(super) fn legacy_xls(bytes: &[u8]) -> Result<Facts> {
    let mut file = cfb::CompoundFile::open(Cursor::new(bytes)).context("表格文件损坏")?;
    let mut facts = Facts::default();
    let mut entries = 0;
    for entry in file.walk() {
        entries += 1;
        ensure!(entries <= 2048 && entry.len() <= MAX_ENTRY, "表格内容超限");
        let name = entry.path().to_string_lossy();
        ensure!(
            !name.contains("EncryptedPackage") && !name.contains("EncryptionInfo"),
            "不支持加密的 Office 文件"
        );
        facts.macros |= name.contains("VBA");
    }
    let stream = read_xls_workbook_stream(&mut file)?;
    biff(&stream, &mut facts)?;
    Ok(facts)
}

fn read_xls_workbook_stream(file: &mut cfb::CompoundFile<Cursor<&[u8]>>) -> Result<Vec<u8>> {
    let stream_name = if file.is_stream("Workbook") {
        "Workbook"
    } else {
        "Book"
    };
    let mut stream = Vec::new();
    file.open_stream(stream_name)
        .context("表格缺少工作簿内容")?
        .take(MAX_ENTRY + 1)
        .read_to_end(&mut stream)?;
    ensure!(stream.len() as u64 <= MAX_ENTRY, "表格内容超过 16 MB");
    Ok(stream)
}

fn u16le(data: &[u8]) -> u32 {
    u16::from_le_bytes([data[0], data[1]]) as u32
}
fn u32le(data: &[u8]) -> u32 {
    u32::from_le_bytes([data[0], data[1], data[2], data[3]])
}

// Record identifiers/layouts are from the shipped Calamine 0.38 XLS parser,
// which links MS-XLS. Bounds are stricter than Excel's capacity by design.
fn biff(data: &[u8], facts: &mut Facts) -> Result<()> {
    let mut offset = 0;
    let mut areas: Vec<(u64, u64, u64)> = vec![(0, 0, 0)];
    let mut total = 0u64;
    let mut sheet_offsets = HashSet::new();
    while offset < data.len() {
        ensure!(data.len() - offset >= 4, "表格文件损坏");
        let kind = u16le(&data[offset..]);
        let length = u16le(&data[offset + 2..]) as usize;
        offset += 4;
        let end = offset.checked_add(length).context("表格文件损坏")?;
        ensure!(end <= data.len(), "表格文件损坏");
        let record = &data[offset..end];
        ensure!(kind != 0x002f, "不支持加密的表格文件");
        facts.merged |= kind == 0x00e5;
        if kind == 0x0085 {
            ensure!(length >= 6, "表格文件损坏");
            let position = u32le(record) as usize;
            ensure!(
                position < data.len()
                    && sheet_offsets.insert(position)
                    && sheet_offsets.len() <= 256,
                "工作表数量或结构异常"
            );
        }
        if kind == 0x0809 {
            ensure!(areas.len() < 64, "表格结构嵌套过深");
            areas.push((0, 0, 0));
        } else if kind == 0x000a && areas.len() > 1 {
            let (rows, cols, declared) = areas.pop().context("表格文件损坏")?;
            total += (rows * cols).max(declared);
            ensure!(total <= MAX_GRID, "表格区域过大");
        } else if kind == 0x0200 {
            let (first_row, last_row, first_col, last_col) = match length {
                10 => (
                    u16le(record),
                    u16le(&record[2..]),
                    u16le(&record[4..]),
                    u16le(&record[6..]),
                ),
                14 | 16 => (
                    u32le(record),
                    u32le(&record[4..]),
                    u16le(&record[8..]),
                    u16le(&record[10..]),
                ),
                _ => bail!("表格格式不受支持"),
            };
            ensure!(
                first_row <= last_row && first_col <= last_col,
                "表格文件损坏"
            );
            ensure!(
                last_row <= MAX_PHYSICAL_ROWS as u32 && last_col <= MAX_COLS as u32,
                "表格区域超出行列上限"
            );
            let area = (last_row - first_row) as u64 * (last_col - first_col) as u64;
            ensure!(area <= MAX_GRID, "表格区域过大");
            areas.last_mut().context("表格文件损坏")?.2 = area;
        } else if matches!(
            kind,
            0x0203 | 0x0204 | 0x00d6 | 0x0205 | 0x027e | 0x00fd | 0x0006 | 0x00bd
        ) {
            ensure!(length >= 4, "表格文件损坏");
            let row = u16le(record) as u64 + 1;
            let first_col = u16le(&record[2..]) as u64 + 1;
            let col = u16le(if kind == 0x00bd {
                &record[length - 2..]
            } else {
                &record[2..]
            }) as u64
                + 1;
            ensure!(
                first_col <= col && first_col <= MAX_COLS as u64,
                "表格文件结构异常"
            );
            ensure!(
                row <= MAX_PHYSICAL_ROWS as u64 && col <= MAX_COLS as u64,
                "表格区域超出行列上限"
            );
            let current = areas.last_mut().context("表格文件损坏")?;
            current.0 = current.0.max(row);
            current.1 = current.1.max(col);
            ensure!(current.0 * current.1 <= MAX_GRID, "表格区域过大");
        }
        offset = end;
    }
    ensure!(areas.len() == 1, "表格文件损坏");
    // The workbook reader starts a new record iterator at each sheet offset. It must
    // see the same record boundaries whose lengths and cell coordinates were checked above.
    let mut start = 0;
    while !sheet_offsets.is_empty() && start < data.len() {
        sheet_offsets.remove(&start);
        start += 4 + u16le(&data[start + 2..]) as usize;
    }
    ensure!(sheet_offsets.is_empty(), "工作表位置无效");
    xls::check_text_budget(data)?;
    Ok(())
}

#[cfg(test)]
pub(super) fn legacy_xls_sst_bounds(bytes: &[u8]) -> Result<Vec<u64>> {
    let mut file = cfb::CompoundFile::open(Cursor::new(bytes)).context("表格文件损坏")?;
    let stream = read_xls_workbook_stream(&mut file)?;
    xls::sst_bounds_for_test(&stream)
}
