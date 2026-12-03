//! Read-only spreadsheet import. No formulas, macros, links, or user code execute.
use anyhow::{Context, Result, bail, ensure};
use calamine::{Data, Ods, Reader, Xls, Xlsb, Xlsx};
use serde::Serialize;
use std::{
    collections::{BTreeSet, HashSet},
    io::{Cursor, Read, Seek},
};

#[path = "data_import_guard.rs"]
mod guard;
use guard::{MAX_COLS, MAX_PHYSICAL_ROWS, MAX_ROWS, MAX_TEXT};

#[derive(Debug, Serialize)]
pub struct ImportedData {
    pub filename: String,
    pub format: String,
    pub sheets: Vec<String>,
    pub selected_sheet: String,
    pub columns: Vec<String>,
    pub rows: Vec<Vec<String>>,
    pub warnings: Vec<String>,
    pub total_rows: usize,
    pub formula_cells: usize,
    pub column_mappings: Vec<ColumnMapping>,
    pub column_types: Vec<Vec<String>>,
    pub diagnostics: Vec<ImportDiagnostic>,
}

#[derive(Debug, Serialize)]
pub struct ColumnMapping {
    pub index: usize,
    pub original: String,
    pub normalized: String,
}

#[derive(Debug, Serialize)]
pub struct ImportDiagnostic {
    pub code: String,
    pub count: usize,
    pub message: String,
}

/// header_row is one-based: worksheet row, or logical CSV/TSV record.
/// The caller should use a bounded spawn_blocking pool for this CPU-bound parser.
pub fn inspect_import(
    bytes: &[u8],
    filename: &str,
    sheet: Option<&str>,
    header_row: usize,
    delimiter: Option<char>,
    encoding: &str,
) -> Result<ImportedData> {
    ensure!(
        !bytes.is_empty() && bytes.len() <= 20 * 1024 * 1024,
        "文件大小须在 20 MB 以内"
    );
    ensure!(
        (1..=MAX_ROWS).contains(&header_row),
        "表头行须在 1–10000 之间"
    );
    let filename = filename.rsplit(['/', '\\']).next().unwrap_or("");
    ensure!(
        !filename.is_empty() && filename.len() <= 255 && !filename.chars().any(char::is_control),
        "文件名无效"
    );
    let extension = filename
        .rsplit_once('.')
        .map(|(_, extension)| extension.to_ascii_lowercase())
        .context("文件缺少扩展名")?;
    ensure!(
        ["xlsx", "xlsm", "xlsb", "xls", "ods", "csv", "tsv", "txt"].contains(&extension.as_str()),
        "不支持的导入格式"
    );
    // Some binary workbook readers panic on malformed record offsets. Return an
    // explicit parse error instead of allowing the request worker to unwind.
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let mut grid = Grid::new(header_row);
        let (sheets, selected) = if matches!(extension.as_str(), "csv" | "tsv" | "txt") {
            ensure!(
                sheet.is_none() || sheet == Some("数据"),
                "文本文件不支持切换工作表"
            );
            read_text(bytes, &extension, delimiter, encoding, &mut grid)?;
            (vec!["数据".into()], "数据".into())
        } else {
            let is_ole = bytes.starts_with(&[0xd0, 0xcf, 0x11, 0xe0, 0xa1, 0xb1, 0x1a, 0xe1]);
            if extension != "xls" && is_ole {
                bail!("文件已加密，请取消密码后重导");
            }
            let facts = if extension == "xls" {
                ensure!(is_ole, "不是有效的表格文件");
                guard::legacy_xls(bytes)?
            } else {
                ensure!(bytes.starts_with(b"PK"), "工作簿文件格式损坏");
                guard::archive(bytes, extension == "ods")?
            };
            if facts.merged {
                grid.warn("merged_cells", 1, "含合并单元格，空白格保持为空");
            }
            if facts.macros || extension == "xlsm" {
                grid.warn("macros_ignored", 1, "已忽略文件中的宏");
            }
            if facts.external_links {
                grid.warn(
                    "external_links_ignored",
                    1,
                    "已忽略外部链接，使用已保存的值",
                );
            }
            read_workbook(bytes, &extension, sheet, &mut grid)?
        };
        grid.finish(filename, &extension, sheets, selected)
    }));
    match result {
        Ok(result) => result,
        Err(_) => bail!("工作簿损坏或格式不受支持"),
    }
}

fn select_sheet(names: Vec<String>, selected: Option<&str>) -> Result<(Vec<String>, String)> {
    ensure!(
        !names.is_empty() && names.len() <= 256,
        "工作表数量须为 1–256 个"
    );
    let selected = selected.unwrap_or(&names[0]).to_owned();
    ensure!(
        names.iter().any(|name| name == &selected),
        "指定工作表不存在"
    );
    Ok((names, selected))
}

fn read_workbook(
    bytes: &[u8],
    format: &str,
    selected: Option<&str>,
    grid: &mut Grid,
) -> Result<(Vec<String>, String)> {
    let source = Cursor::new(bytes);
    match format {
        "xlsx" | "xlsm" => {
            let mut book = Xlsx::new(source).context("无法读取工作簿，请检查是否加密")?;
            grid.set_date_1904(book.has_1904_epoch());
            let (names, selected) = select_sheet(book.sheet_names(), selected)?;
            {
                let mut cells = book.worksheet_cells_reader(&selected)?;
                while let Some((cell, style_id)) = cells.next_cell_with_style_id()? {
                    let format = cells
                        .styles()
                        .get(style_id)
                        .and_then(|style| style.number_format.as_ref())
                        .map(|format| format.format_code.as_str());
                    grid.put(cell.get_position(), cell.get_value().clone().into(), format)?;
                }
            }
            let mut cells = book.worksheet_cells_reader(&selected)?;
            while let Some(cell) = cells.next_cell_with_formula()? {
                if let Some(formula) = cell.formula {
                    grid.formula(cell.pos, &formula)?;
                }
            }
            Ok((names, selected))
        }
        "xlsb" => {
            let mut book = Xlsb::new(source).context("无法读取工作簿，请检查是否加密")?;
            grid.set_date_1904(book.has_1904_epoch());
            let (names, selected) = select_sheet(book.sheet_names(), selected)?;
            {
                let mut cells = book.worksheet_cells_reader(&selected)?;
                while let Some(cell) = cells.next_cell()? {
                    grid.put(cell.get_position(), cell.get_value().clone().into(), None)?;
                }
            }
            let mut cells = book.worksheet_cells_reader(&selected)?;
            while let Some(cell) = cells.next_formula()? {
                grid.formula(cell.get_position(), cell.get_value())?;
            }
            Ok((names, selected))
        }
        "xls" => {
            let book = Xls::new(source).context("无法读取表格文件")?;
            grid.set_date_1904(book.has_1904_epoch());
            read_dense(book, selected, grid)
        }
        "ods" => read_dense(
            Ods::new(source).context("无法读取工作簿，请检查是否加密")?,
            selected,
            grid,
        ),
        _ => bail!("未知工作簿类型"),
    }
}

fn read_dense<RS: Read + Seek, R: Reader<RS>>(
    mut book: R,
    selected: Option<&str>,
    grid: &mut Grid,
) -> Result<(Vec<String>, String)>
where
    R::Error: std::error::Error + Send + Sync + 'static,
{
    let (names, selected) = select_sheet(book.sheet_names(), selected)?;
    let values = book.worksheet_range(&selected)?;
    let start = values.start().unwrap_or_default();
    for (row, column, value) in values.used_cells() {
        grid.put(
            (start.0 + row as u32, start.1 + column as u32),
            value.clone(),
            None,
        )?;
    }
    let formulas = book.worksheet_formula(&selected)?;
    let start = formulas.start().unwrap_or_default();
    for (row, column, formula) in formulas.used_cells() {
        if !formula.is_empty() {
            grid.formula((start.0 + row as u32, start.1 + column as u32), formula)?;
        }
    }
    Ok((names, selected))
}

fn read_text(
    bytes: &[u8],
    format: &str,
    delimiter: Option<char>,
    encoding: &str,
    grid: &mut Grid,
) -> Result<()> {
    let selected_encoding = if encoding.eq_ignore_ascii_case("auto") || encoding.is_empty() {
        encoding_rs::Encoding::for_bom(bytes)
            .map(|(encoding, _)| encoding)
            .unwrap_or(encoding_rs::UTF_8)
    } else {
        encoding_rs::Encoding::for_label_no_replacement(encoding.as_bytes())
            .context("未知文本编码")?
    };
    let (text, _actual_encoding, had_errors) = selected_encoding.decode(bytes);
    ensure!(!had_errors, "文件编码不匹配，请选择正确编码");
    ensure!(text.len() <= MAX_TEXT, "文本内容超过 8 MB");
    let separator = delimiter.unwrap_or(if format == "tsv" { '\t' } else { ',' });
    ensure!(
        [',', ';', '\t', '|'].contains(&separator),
        "分隔符仅支持逗号、分号、Tab 或竖线"
    );
    validate_quotes(&text, separator as u8)?;
    let mut reader = csv::ReaderBuilder::new()
        .has_headers(false)
        .flexible(true)
        .delimiter(separator as u8)
        .from_reader(text.as_bytes());
    for (row, record) in reader.records().enumerate() {
        let record = record.context("CSV/TSV 格式有误")?;
        ensure!(record.len() <= MAX_COLS, "列数超过 200 列上限");
        grid.touch_row(row)?;
        for (column, value) in record.iter().enumerate() {
            grid.put(
                (row as u32, column as u32),
                Data::String(value.into()),
                None,
            )?;
        }
    }
    Ok(())
}

fn validate_quotes(text: &str, separator: u8) -> Result<()> {
    // csv is deliberately tolerant of unclosed quotes; imports must not silently
    // merge the remainder of a file into one field, so enforce this boundary.
    let (mut in_quotes, mut after_quote, mut field_start) = (false, false, true);
    for byte in text.bytes() {
        if in_quotes {
            if byte == b'"' {
                in_quotes = false;
                after_quote = true;
            }
        } else if after_quote {
            if byte == b'"' {
                in_quotes = true;
                after_quote = false;
            } else if byte == separator || matches!(byte, b'\r' | b'\n') {
                after_quote = false;
                field_start = true;
            } else {
                bail!("引号后缺少分隔符");
            }
        } else if byte == b'"' {
            ensure!(field_start, "未加引号的字段内含引号");
            in_quotes = true;
            field_start = false;
        } else {
            field_start = byte == separator || matches!(byte, b'\r' | b'\n');
        }
    }
    ensure!(!in_quotes, "存在未闭合的引号");
    Ok(())
}

struct Grid {
    header: usize,
    date_1904: bool,
    rows: Vec<Vec<String>>,
    kinds: Vec<BTreeSet<String>>,
    width: usize,
    text_bytes: usize,
    formula_bytes: usize,
    formulas: HashSet<(u32, u32)>,
    missing_cache: HashSet<(u32, u32)>,
    diagnostics: Vec<ImportDiagnostic>,
}

impl Grid {
    fn new(header: usize) -> Self {
        Self {
            header: header - 1,
            date_1904: false,
            rows: Vec::new(),
            kinds: vec![BTreeSet::new(); MAX_COLS],
            width: 0,
            text_bytes: 0,
            formula_bytes: 0,
            formulas: HashSet::new(),
            missing_cache: HashSet::new(),
            diagnostics: Vec::new(),
        }
    }

    fn set_date_1904(&mut self, value: bool) {
        self.date_1904 = value;
    }

    fn warn(&mut self, code: &str, count: usize, message: &str) {
        if let Some(item) = self.diagnostics.iter_mut().find(|item| item.code == code) {
            item.count += count;
        } else {
            self.diagnostics.push(ImportDiagnostic {
                code: code.into(),
                count,
                message: message.into(),
            });
        }
    }

    fn touch_row(&mut self, row: usize) -> Result<()> {
        ensure!(row < MAX_PHYSICAL_ROWS, "工作表超过 20000 行上限");
        if row >= self.header {
            let relative = row - self.header;
            ensure!(relative <= MAX_ROWS, "数据超过 10000 行上限");
            self.rows
                .resize_with(self.rows.len().max(relative + 1), Vec::new);
        }
        Ok(())
    }

    fn formula(&mut self, position: (u32, u32), formula: &str) -> Result<()> {
        let (row, column) = (position.0 as usize, position.1 as usize);
        ensure!(column < MAX_COLS, "工作表超过 200 列上限");
        self.touch_row(row)?;
        if row < self.header {
            return Ok(());
        }
        self.width = self.width.max(column + 1);
        if self.formulas.insert(position) {
            self.formula_bytes = self
                .formula_bytes
                .checked_add(formula.len())
                .context("公式内容过长")?;
            ensure!(self.formula_bytes <= MAX_TEXT, "公式内容超过 8 MB");
        }
        if self.rows[row - self.header]
            .get(column)
            .is_none_or(|value| value.is_empty())
        {
            self.missing_cache.insert(position);
        }
        Ok(())
    }

    fn put(
        &mut self,
        position: (u32, u32),
        value: Data,
        number_format: Option<&str>,
    ) -> Result<()> {
        let (row, column) = (position.0 as usize, position.1 as usize);
        ensure!(column < MAX_COLS, "工作表超过 200 列上限");
        self.touch_row(row)?;
        if row < self.header {
            return Ok(());
        }
        let (mut text, kind) = self.text(value)?;
        if kind == "number"
            && let Some(format) = number_format
        {
            let digits = text.strip_prefix('-').unwrap_or(&text);
            if !format.is_empty()
                && format.bytes().all(|byte| byte == b'0')
                && digits.bytes().all(|byte| byte.is_ascii_digit())
            {
                ensure!(format.len() <= 32_767, "数字格式长度超限");
                let sign = if text.starts_with('-') { "-" } else { "" };
                text = format!(
                    "{sign}{}{digits}",
                    "0".repeat(format.len().saturating_sub(digits.len()))
                );
                if format.len() > 1 {
                    self.warn("zero_padding_preserved", 1, "已保留数字前导零");
                }
            } else if !matches!(format, "General" | "0" | "@") {
                self.warn("complex_number_format", 1, "含特殊数字格式，请核对预览");
            }
        }
        ensure!(text.chars().count() <= 32_767, "单个单元格超过 32767 字符");
        self.text_bytes = self
            .text_bytes
            .checked_add(text.len())
            .context("文本内容过长")?;
        ensure!(self.text_bytes <= MAX_TEXT, "文本总量超过 8 MB");
        self.width = self.width.max(column + 1);
        let line = &mut self.rows[row - self.header];
        line.resize(line.len().max(column + 1), String::new());
        line[column] = text;
        if row > self.header {
            self.kinds[column].insert(kind.into());
        }
        Ok(())
    }

    fn text(&mut self, value: Data) -> Result<(String, &'static str)> {
        Ok(match value {
            Data::String(value) => {
                if value.contains(['\r', '\n']) {
                    self.warn("multiline", 1, "含多行文本，需开启文字换行");
                }
                if value.starts_with(['=', '+', '-', '@']) {
                    self.warn(
                        "literal_formula_like",
                        1,
                        "含公式符号开头，已按普通文本导入",
                    );
                }
                (value, "text")
            }
            Data::Int(value) => {
                if value.unsigned_abs() >= 1_000_000_000_000_000 {
                    self.warn(
                        "numeric_identifier_precision",
                        1,
                        "超长数字易失真，请改用文本格式",
                    );
                }
                (value.to_string(), "number")
            }
            Data::Float(value) => {
                ensure!(value.is_finite(), "工作簿含无效数值");
                if value.abs() >= 1e15 {
                    self.warn(
                        "numeric_identifier_precision",
                        1,
                        "超长数字易失真，请改用文本格式",
                    );
                }
                (value.to_string(), "number")
            }
            Data::Bool(value) => (value.to_string(), "boolean"),
            Data::DateTime(value) => {
                self.warn("dates_normalized", 1, "日期已转为标准格式，请核对显示");
                if value.is_duration() {
                    let formatted =
                        format_excel_duration(value.as_f64()).context("无法转换时长单元格")?;
                    (formatted, "duration")
                } else {
                    let formatted = format_excel_datetime(value.as_f64(), self.date_1904)
                        .context("日期超出可识别范围")?;
                    (formatted, "datetime")
                }
            }
            Data::DateTimeIso(value) => (value, "datetime"),
            Data::DurationIso(value) => (value, "duration"),
            Data::Error(error) => {
                self.warn("cell_errors", 1, "原表含错误单元格，请核对后打印");
                (error.to_string(), "error")
            }
            Data::Empty => (String::new(), "empty"),
        })
    }

    fn finish(
        mut self,
        filename: &str,
        format: &str,
        sheets: Vec<String>,
        selected_sheet: String,
    ) -> Result<ImportedData> {
        ensure!(!self.rows.is_empty() && self.width > 0, "指定表头行无数据");
        for row in &mut self.rows {
            row.resize(self.width, String::new());
        }
        let raw_header = self.rows.remove(0);
        let mut columns = Vec::new();
        let mut mappings = Vec::new();
        let mut used = HashSet::new();
        for (index, original) in raw_header.into_iter().enumerate() {
            let clean: String = original
                .chars()
                .map(|ch| if ch.is_control() { ' ' } else { ch })
                .collect();
            let base = if clean.trim().is_empty() {
                format!("列{}", index + 1)
            } else {
                clean.trim().to_owned()
            };
            let mut normalized = base.clone();
            let mut suffix = 2;
            while !used.insert(normalized.clone()) {
                normalized = format!("{base}_{suffix}");
                suffix += 1;
            }
            if normalized != original {
                self.warn("headers_normalized", 1, "空白或重复表头已自动重命名");
            }
            columns.push(normalized.clone());
            mappings.push(ColumnMapping {
                index: index + 1,
                original,
                normalized,
            });
        }
        if !self.formulas.is_empty() {
            self.warn(
                "formula_cache_only",
                self.formulas.len(),
                "公式取已保存结果，请先重算保存",
            );
        }
        if !self.missing_cache.is_empty() {
            self.warn(
                "formula_cache_missing_or_blank",
                self.missing_cache.len(),
                "部分公式无保存结果，已按空值导入",
            );
        }
        let warnings = self
            .diagnostics
            .iter()
            .map(|item| format!("{}（{}）", item.message, item.count))
            .collect();
        let data = ImportedData {
            filename: filename.into(),
            format: format.into(),
            sheets,
            selected_sheet,
            columns,
            total_rows: self.rows.len(),
            rows: self.rows,
            warnings,
            formula_cells: self.formulas.len(),
            column_mappings: mappings,
            column_types: self
                .kinds
                .into_iter()
                .take(self.width)
                .map(|set| set.into_iter().collect())
                .collect(),
            diagnostics: self.diagnostics,
        };
        ensure!(
            serde_json::to_vec(&data)?.len() <= 24 * 1024 * 1024,
            "导入数据超过 24 MB"
        );
        Ok(data)
    }
}

const EXCEL_1900_1904_DIFF: f64 = 1462.0;
const MS_PER_DAY_F64: f64 = 86_400_000.0;
const MS_PER_DAY_I64: i64 = 86_400_000;
const EXCEL_EPOCH_TO_UNIX_DAYS: i64 = 25_569;
// 2^63 is exact in f64; every finite f64 strictly inside (-LIMIT, LIMIT) fits in -i64::MAX..=i64::MAX.
const MS_I64_LIMIT: f64 = 9_223_372_036_854_775_808.0;
const MIN_YEAR: i64 = -262_143;
const MAX_YEAR: i64 = 262_142;

fn format_excel_duration(serial: f64) -> Option<String> {
    if !serial.is_finite() {
        return None;
    }
    let rounded = (serial * MS_PER_DAY_F64).round();
    if !rounded.is_finite() || rounded <= -MS_I64_LIMIT || rounded >= MS_I64_LIMIT {
        return None;
    }
    let milliseconds = rounded as i64;
    let magnitude = milliseconds.unsigned_abs();
    Some(format!(
        "{}PT{}.{:03}S",
        if milliseconds < 0 { "-" } else { "" },
        magnitude / 1000,
        magnitude % 1000
    ))
}

fn format_excel_datetime(serial: f64, is_1904: bool) -> Option<String> {
    if !serial.is_finite() {
        return None;
    }
    let adjusted = if is_1904 {
        serial + EXCEL_1900_1904_DIFF
    } else {
        serial
    };
    // Excel's 1900 date system inherits Lotus 1-2-3's nonexistent 1900-02-29 (serial 60).
    let adjusted = if adjusted >= 60.0 {
        adjusted
    } else {
        adjusted + 1.0
    };
    let rounded = (adjusted * MS_PER_DAY_F64).round();
    if !rounded.is_finite() || rounded <= -MS_I64_LIMIT || rounded >= MS_I64_LIMIT {
        return None;
    }
    let ms = rounded as i64;
    let days_since_excel_epoch = ms.div_euclid(MS_PER_DAY_I64);
    let day_ms = ms.rem_euclid(MS_PER_DAY_I64) as u32;
    let unix_days = days_since_excel_epoch.checked_sub(EXCEL_EPOCH_TO_UNIX_DAYS)?;
    let (year, month, day) = civil_from_unix_days(unix_days)?;
    if !(MIN_YEAR..=MAX_YEAR).contains(&year) {
        return None;
    }
    let hour = day_ms / 3_600_000;
    let minute = (day_ms % 3_600_000) / 60_000;
    let second = (day_ms % 60_000) / 1_000;
    let milli = day_ms % 1_000;
    let mut out = if (0..=9999).contains(&year) {
        format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}")
    } else {
        format!("{year:+05}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}")
    };
    if milli != 0 {
        use std::fmt::Write;
        let _ = write!(out, ".{milli:03}");
    }
    Some(out)
}

/// Proleptic Gregorian calendar conversion from days since 1970-01-01.
fn civil_from_unix_days(unix_days: i64) -> Option<(i64, u8, u8)> {
    let z = unix_days.checked_add(719_468)?;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + i64::from(m <= 2);
    Some((year, m as u8, d as u8))
}

#[cfg(test)]
#[path = "data_import_tests.rs"]
mod tests;
