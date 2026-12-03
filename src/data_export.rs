use anyhow::Result;
use rust_xlsxwriter::Workbook;
use serde::Deserialize;
use serde_json::json;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExportData {
    pub columns: Vec<String>,
    pub rows: Vec<Vec<String>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExportCsvData {
    pub columns: Vec<String>,
    pub rows: Vec<Vec<String>>,
    #[serde(default = "default_safe")]
    pub safe: bool,
}

fn default_safe() -> bool {
    true
}

pub fn xlsx(input: &ExportData) -> Result<Vec<u8>> {
    crate::editor_store::validate_resource(
        crate::editor_store::ResourceKind::Dataset,
        &json!({"columns":input.columns,"rows":input.rows}),
    )?;
    let mut workbook = Workbook::new();
    let sheet = workbook.add_worksheet();
    for (col, value) in input.columns.iter().enumerate() {
        sheet.write_string(0, col as u16, value)?;
    }
    // Explicit string writing, never general write() inference or write_formula().
    for (row, values) in input.rows.iter().enumerate() {
        for (col, value) in values.iter().enumerate() {
            sheet.write_string(row as u32 + 1, col as u16, value)?;
        }
    }
    Ok(workbook.save_to_buffer()?)
}

fn needs_csv_guard(text: &str) -> bool {
    text.trim_start().starts_with(['=', '+', '-', '@'])
        || (text.len() >= 2 && text.starts_with('0') && text.bytes().all(|b| b.is_ascii_digit()))
        || (text.len() >= 16 && text.bytes().all(|b| b.is_ascii_digit()))
}

fn quote_csv_field(value: &str, safe: bool) -> String {
    let guarded;
    let text = if safe && needs_csv_guard(value) {
        guarded = format!("'{value}");
        guarded.as_str()
    } else {
        value
    };
    format!("\"{}\"", text.replace('"', "\"\""))
}

pub fn csv(input: &ExportCsvData) -> Result<Vec<u8>> {
    crate::editor_store::validate_resource(
        crate::editor_store::ResourceKind::Dataset,
        &json!({"columns":input.columns,"rows":input.rows}),
    )?;
    let mut out = String::from("\u{FEFF}");
    let write_line = |out: &mut String, fields: &[String], safe: bool| {
        for (index, value) in fields.iter().enumerate() {
            if index > 0 {
                out.push(',');
            }
            out.push_str(&quote_csv_field(value, safe));
        }
        out.push_str("\r\n");
    };
    write_line(&mut out, &input.columns, input.safe);
    for row in &input.rows {
        write_line(&mut out, row, input.safe);
    }
    Ok(out.into_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn xlsx_roundtrip_keeps_identifiers_multiline_and_formula_like_text() {
        let input = ExportData {
            columns: vec!["编号".into(), "内容".into(), "长编号".into()],
            rows: vec![vec![
                "000123".into(),
                "=1+1\n后续行".into(),
                "12345678901234567890".into(),
            ]],
        };
        let bytes = xlsx(&input).unwrap();
        let parsed =
            crate::data_import::inspect_import(&bytes, "roundtrip.xlsx", None, 1, None, "utf-8")
                .unwrap();
        assert_eq!(parsed.columns, input.columns);
        assert_eq!(parsed.rows, input.rows);
        assert_eq!(parsed.formula_cells, 0);
    }

    #[test]
    fn csv_export_preserves_quotes_newlines_and_applies_optional_formula_guard() {
        let safe_bytes = csv(&ExportCsvData {
            columns: vec!["A".into(), "B".into(), "C".into(), "D".into()],
            rows: vec![
                vec![
                    "=1+1".into(),
                    " +SUM(1,2)".into(),
                    "000124".into(),
                    "12345678901234567890".into(),
                ],
                vec![
                    "A&B \"研发\"\n交换机".into(),
                    "逗号,字段".into(),
                    "123".into(),
                    "".into(),
                ],
            ],
            safe: true,
        })
        .unwrap();
        let safe_text = String::from_utf8(safe_bytes).unwrap();
        assert_eq!(
            safe_text,
            "\u{FEFF}\"A\",\"B\",\"C\",\"D\"\r\n\"'=1+1\",\"' +SUM(1,2)\",\"'000124\",\"'12345678901234567890\"\r\n\"A&B \"\"研发\"\"\n交换机\",\"逗号,字段\",\"123\",\"\"\r\n"
        );
        let raw_bytes = csv(&ExportCsvData {
            columns: vec!["编号".into(), "备注".into()],
            rows: vec![vec!["000123".into(), "=1+1\n第二行".into()]],
            safe: false,
        })
        .unwrap();
        let parsed =
            crate::data_import::inspect_import(&raw_bytes, "roundtrip.csv", None, 1, None, "auto")
                .unwrap();
        assert_eq!(parsed.columns, ["编号", "备注"]);
        assert_eq!(parsed.rows, [vec!["000123", "=1+1\n第二行"]]);
    }
}
