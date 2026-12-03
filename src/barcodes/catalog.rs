//! Barcode symbology catalog and per-symbology option descriptors for `GET /api/barcodes`.

use super::{oned::NW7_GUARD_CHARS, rmqr::RMQR_VERSIONS};
use serde_json::{Value, json};

#[derive(Clone, Copy)]
pub(crate) struct FormatSpec {
    pub(crate) id: &'static str,
    pub(crate) name: &'static str,
    pub(crate) group: &'static str,
    pub(crate) group_label: &'static str,
    pub(crate) two_dimensional: bool,
    pub(crate) input_syntax: Option<&'static str>,
    pub(crate) validation_note: Option<&'static str>,
}

pub(crate) const FORMATS: &[FormatSpec] = &[
    FormatSpec {
        id: "CODE_128",
        name: "Code 128",
        group: "1d",
        group_label: "一维条码",
        two_dimensional: false,
        input_syntax: Some("英文与数字，限 120 字"),
        validation_note: Some("内置校验位；GS1 请选 GS1-128"),
    },
    FormatSpec {
        id: "GS1_128",
        name: "GS1-128",
        group: "1d",
        group_label: "一维条码",
        two_dimensional: false,
        input_syntax: Some("不含括号的 GS1 数据，分隔用 <GS>，最多 48 字符"),
        validation_note: Some("自动添加起始与分隔标识"),
    },
    FormatSpec {
        id: "CODE_39",
        name: "Code 39",
        group: "1d",
        group_label: "一维条码",
        two_dimensional: false,
        input_syntax: Some("英文与数字，限 80 字"),
        validation_note: Some("可选校验位与宽/窄条比"),
    },
    FormatSpec {
        id: "CODE_93",
        name: "Code 93",
        group: "1d",
        group_label: "一维条码",
        two_dimensional: false,
        input_syntax: Some("英文、数字与符号"),
        validation_note: Some("内置双校验位"),
    },
    FormatSpec {
        id: "EAN_13",
        name: "EAN-13",
        group: "1d",
        group_label: "一维条码",
        two_dimensional: false,
        input_syntax: Some("12 位（自动补校验位）或 13 位数字"),
        validation_note: Some("内置校验位，第 13 位错误时报错"),
    },
    FormatSpec {
        id: "EAN_8",
        name: "EAN-8",
        group: "1d",
        group_label: "一维条码",
        two_dimensional: false,
        input_syntax: Some("7 位（自动补校验位）或 8 位数字"),
        validation_note: Some("内置校验位"),
    },
    FormatSpec {
        id: "UPC_A",
        name: "UPC-A",
        group: "1d",
        group_label: "一维条码",
        two_dimensional: false,
        input_syntax: Some("11 位（自动补校验位）或 12 位数字"),
        validation_note: Some("内置校验位"),
    },
    FormatSpec {
        id: "UPC_E",
        name: "UPC-E",
        group: "1d",
        group_label: "一维条码",
        two_dimensional: false,
        input_syntax: Some("7 位（自动补校验位）或 8 位数字，首位 0 或 1"),
        validation_note: Some("内置校验位"),
    },
    FormatSpec {
        id: "ITF",
        name: "ITF（交叉二五码）",
        group: "1d",
        group_label: "一维条码",
        two_dimensional: false,
        input_syntax: Some("纯数字；不加校验位须偶数位，加校验位须奇数位"),
        validation_note: Some("可选校验位与宽/窄条比"),
    },
    FormatSpec {
        id: "CODABAR",
        name: "NW-7（Codabar）",
        group: "1d",
        group_label: "一维条码",
        two_dimensional: false,
        input_syntax: Some("数字与 -$:/.+，起止码可选 A/B/C/D/T/N/*/E"),
        validation_note: Some("可选校验位与宽/窄条比"),
    },
    FormatSpec {
        id: "TELEPEN",
        name: "Telepen",
        group: "1d",
        group_label: "一维条码",
        two_dimensional: false,
        input_syntax: Some("英文、数字与符号"),
        validation_note: Some("内置校验位"),
    },
    FormatSpec {
        id: "GS1_DATABAR_OMNIDIRECTIONAL",
        name: "GS1 DataBar Omnidirectional",
        group: "databar",
        group_label: "GS1 DataBar",
        two_dimensional: false,
        input_syntax: Some("13 或 14 位数字 GTIN（可带 01 前缀，不含括号）"),
        validation_note: Some("全向单行，条高不少于 33 倍窄条宽"),
    },
    FormatSpec {
        id: "GS1_DATABAR_TRUNCATED",
        name: "GS1 DataBar Truncated",
        group: "databar",
        group_label: "GS1 DataBar",
        two_dimensional: false,
        input_syntax: Some("13 或 14 位数字 GTIN（可带 01 前缀，不含括号）"),
        validation_note: Some("截短单行，条高不少于 13 倍窄条宽"),
    },
    FormatSpec {
        id: "GS1_DATABAR_STACKED",
        name: "GS1 DataBar Stacked",
        group: "databar",
        group_label: "GS1 DataBar",
        two_dimensional: false,
        input_syntax: Some("13 或 14 位数字 GTIN（可带 01 前缀，不含括号）"),
        validation_note: Some("双行层排，总高不少于 13 倍窄条宽"),
    },
    FormatSpec {
        id: "GS1_DATABAR_STACKED_OMNIDIRECTIONAL",
        name: "GS1 DataBar Stacked Omnidirectional",
        group: "databar",
        group_label: "GS1 DataBar",
        two_dimensional: false,
        input_syntax: Some("13 或 14 位数字 GTIN（可带 01 前缀，不含括号）"),
        validation_note: Some("双行全向层排，每行不少于 33 倍窄条宽"),
    },
    FormatSpec {
        id: "GS1_DATABAR_LIMITED",
        name: "GS1 DataBar Limited",
        group: "databar",
        group_label: "GS1 DataBar",
        two_dimensional: false,
        input_syntax: Some("首位 0 或 1 的 13/14 位数字 GTIN（不含括号）"),
        validation_note: Some("受限单行，条高不少于 10 倍窄条宽"),
    },
    FormatSpec {
        id: "GS1_DATABAR_EXPANDED",
        name: "GS1 DataBar Expanded",
        group: "databar",
        group_label: "GS1 DataBar",
        two_dimensional: false,
        input_syntax: Some("不含括号的 GS1 数据，分隔用 <GS>，最多 77 字符"),
        validation_note: Some("扩展单行，条高不少于 34 倍窄条宽"),
    },
    FormatSpec {
        id: "GS1_DATABAR_EXPANDED_STACKED",
        name: "GS1 DataBar Expanded Stacked",
        group: "databar",
        group_label: "GS1 DataBar",
        two_dimensional: false,
        input_syntax: Some("不含括号的 GS1 数据，分隔用 <GS>，最多 77 字符"),
        validation_note: Some("扩展层排，每行 2–20 段（偶数）"),
    },
    FormatSpec {
        id: "QR_CODE",
        name: "QR Code",
        group: "2d",
        group_label: "二维条码",
        two_dimensional: true,
        input_syntax: Some("支持任意文字"),
        validation_note: Some("可设纠错级别、版本与字符编码"),
    },
    FormatSpec {
        id: "MICRO_QR_CODE",
        name: "Micro QR Code",
        group: "2d",
        group_label: "二维条码",
        two_dimensional: true,
        input_syntax: Some("数字、字母或汉字，最多 35 位数字"),
        validation_note: Some("可设纠错级别与版本"),
    },
    FormatSpec {
        id: "RMQR_CODE",
        name: "rMQR Code",
        group: "2d",
        group_label: "二维条码",
        two_dimensional: true,
        input_syntax: Some("任意文本，可选字符编码"),
        validation_note: Some("支持 32 种长方形尺寸与 M/H 纠错"),
    },
    FormatSpec {
        id: "QR_CODE_MODEL_1",
        name: "QR Code Model 1",
        group: "2d",
        group_label: "二维条码",
        two_dimensional: true,
        input_syntax: Some("数字、字母、西文或日文汉字"),
        validation_note: Some("可设纠错级别与版本 1–14"),
    },
    FormatSpec {
        id: "DATA_MATRIX",
        name: "Data Matrix",
        group: "2d",
        group_label: "二维条码",
        two_dimensional: true,
        input_syntax: Some("文本内容"),
        validation_note: Some("可选自动、正方形或长方形"),
    },
    FormatSpec {
        id: "PDF_417",
        name: "PDF417",
        group: "2d",
        group_label: "二维条码",
        two_dimensional: true,
        input_syntax: Some("支持任意文字"),
        validation_note: Some("可设列数、行数、纠错级别与截短型"),
    },
    FormatSpec {
        id: "MICRO_PDF_417",
        name: "MicroPDF417",
        group: "2d",
        group_label: "二维条码",
        two_dimensional: true,
        input_syntax: Some("文本内容，最多 250 字符"),
        validation_note: Some("可设 1–4 列与 4–44 行"),
    },
    FormatSpec {
        id: "MAXICODE",
        name: "MaxiCode",
        group: "2d",
        group_label: "二维条码",
        two_dimensional: true,
        input_syntax: Some("西文文本，控制符写作 <RS>/<GS>"),
        validation_note: Some("模式 2/3 须填邮编等物流信息"),
    },
    FormatSpec {
        id: "AZTEC",
        name: "Aztec",
        group: "2d",
        group_label: "二维条码",
        two_dimensional: true,
        input_syntax: Some("支持任意文字"),
        validation_note: None,
    },
];

pub(crate) fn find_format(id: &str) -> Option<&'static FormatSpec> {
    FORMATS.iter().find(|f| f.id == id)
}

pub(crate) fn is_databar(id: &str) -> bool {
    matches!(
        id,
        "GS1_DATABAR_OMNIDIRECTIONAL"
            | "GS1_DATABAR_TRUNCATED"
            | "GS1_DATABAR_STACKED"
            | "GS1_DATABAR_STACKED_OMNIDIRECTIONAL"
            | "GS1_DATABAR_LIMITED"
            | "GS1_DATABAR_EXPANDED"
            | "GS1_DATABAR_EXPANDED_STACKED"
    )
}

pub(crate) fn is_databar_expanded(id: &str) -> bool {
    matches!(id, "GS1_DATABAR_EXPANDED" | "GS1_DATABAR_EXPANDED_STACKED")
}

fn format_options(spec: &FormatSpec) -> Vec<Value> {
    let mut opts = Vec::new();
    let ratio_opt = |default_ratio: &str| {
        json!({
            "key": "wide_ratio",
            "label": "宽/窄条比",
            "kind": "select",
            "default": default_ratio,
            "choices": [
                {"value": "2.0", "label": "2.0"},
                {"value": "2.5", "label": "2.5"},
                {"value": "3.0", "label": "3.0"}
            ],
            "tip": "宽窄条比；选 2.5 时窄条须偶数"
        })
    };

    match spec.id {
        "CODE_39" => {
            opts.push(json!({
                "key": "check_digit",
                "label": "校验位",
                "kind": "boolean",
                "default": false,
                "tip": "末尾附加 Mod-43 校验位"
            }));
            opts.push(ratio_opt("2.0"));
        }
        "ITF" => {
            opts.push(json!({
                "key": "check_digit",
                "label": "校验位",
                "kind": "boolean",
                "default": false,
                "tip": "自动补校验位，须输奇数位"
            }));
            opts.push(ratio_opt("3.0"));
        }
        "CODABAR" => {
            let mut guard_choices = vec![json!({"value": "", "label": "自动"})];
            guard_choices.extend(
                NW7_GUARD_CHARS
                    .iter()
                    .map(|c| json!({"value": c.to_string(), "label": c.to_string()})),
            );
            opts.push(json!({
                "key": "check_digit",
                "label": "校验位",
                "kind": "boolean",
                "default": false,
                "tip": "终止码前附加 Mod-16 校验位"
            }));
            opts.push(ratio_opt("2.0"));
            opts.push(json!({
                "key": "nw7_start_code",
                "label": "起始码",
                "kind": "select",
                "default": "",
                "choices": guard_choices,
                "tip": "正文已含起止码时保持自动"
            }));
            opts.push(json!({
                "key": "nw7_stop_code",
                "label": "终止码",
                "kind": "select",
                "default": "",
                "choices": guard_choices,
                "tip": "正文已含起止码时保持自动"
            }));
        }
        id if is_databar(id) => {
            opts.push(json!({
                "key": "check_digit",
                "label": "自动校验位",
                "kind": "boolean",
                "default": true,
                "tip": if is_databar_expanded(id) {
                    "启用 (01) 且 13 位时自动补校验位"
                } else {
                    "13 位自动补校验位"
                }
            }));
            opts.push(json!({
                "key": "prepend_ai01",
                "label": "在数据前面加上 (01)",
                "kind": "boolean",
                "default": false,
                "tip": if is_databar_expanded(id) {
                    "编码前自动添加 01"
                } else {
                    "可读文本前显示 (01)"
                }
            }));
            if id == "GS1_DATABAR_EXPANDED_STACKED" {
                let seg_choices: Vec<Value> = (2..=20)
                    .step_by(2)
                    .map(|n| json!({"value": n.to_string(), "label": format!("{n} 段")}))
                    .collect();
                opts.push(json!({
                    "key": "stacked_segments",
                    "label": "水平符号数",
                    "kind": "select",
                    "default": "4",
                    "choices": seg_choices,
                    "tip": "每行符号数（2–20 偶数）"
                }));
            }
        }
        "QR_CODE" => {
            opts.push(json!({
                "key": "qr_ec_level",
                "label": "纠错级别",
                "kind": "select",
                "default": "L",
                "choices": [
                    {"value": "L", "label": "L"},
                    {"value": "M", "label": "M"},
                    {"value": "Q", "label": "Q"},
                    {"value": "H", "label": "H"}
                ],
                "tip": "容错越高，码点越密"
            }));
            opts.push(json!({
                "key": "qr_version",
                "label": "符号尺寸",
                "kind": "optional_number",
                "default": null,
                "min": 1,
                "max": 40,
                "step": 1,
                "placeholder": "自动",
                "tip": "留空自动，可选 1–40"
            }));
            opts.push(json!({
                "key": "charset",
                "label": "字符编码",
                "kind": "select",
                "default": "UTF-8",
                "choices": [
                    {"value": "UTF-8", "label": "UTF-8"},
                    {"value": "GB2312", "label": "GB2312"},
                    {"value": "GBK", "label": "GBK"},
                    {"value": "GB18030", "label": "GB18030"},
                    {"value": "Shift_JIS", "label": "Shift_JIS"},
                    {"value": "ISO-8859-1", "label": "ISO-8859-1"}
                ],
                "tip": "二维码文字编码"
            }));
        }
        "DATA_MATRIX" => {
            opts.push(json!({
                "key": "dm_shape",
                "label": "符号外形",
                "kind": "select",
                "default": "auto",
                "choices": [
                    {"value": "auto", "label": "自动"},
                    {"value": "square", "label": "正方形"},
                    {"value": "rectangle", "label": "长方形"}
                ],
                "tip": "自动、正方形或长方形"
            }));
        }
        "PDF_417" => {
            let ec_choices: Vec<Value> = (0..=8)
                .map(|n| json!({"value": n.to_string(), "label": format!("级别 {n}")}))
                .collect();
            opts.push(json!({
                "key": "pdf417_ec_level",
                "label": "纠错级别",
                "kind": "select",
                "default": "2",
                "choices": ec_choices,
                "tip": "纠错级别 0–8，默认 2"
            }));
            opts.push(json!({
                "key": "pdf417_cols",
                "label": "列数",
                "kind": "optional_number",
                "default": null,
                "min": 1,
                "max": 30,
                "step": 1,
                "placeholder": "自动",
                "tip": "数据列数 1–30，留空自动"
            }));
            opts.push(json!({
                "key": "pdf417_rows",
                "label": "行数",
                "kind": "optional_number",
                "default": null,
                "min": 3,
                "max": 90,
                "step": 1,
                "placeholder": "自动",
                "tip": "行数 3–90，列×行不超 928"
            }));
            opts.push(json!({
                "key": "pdf417_compact",
                "label": "截短型",
                "kind": "boolean",
                "default": false,
                "tip": "缩小右侧边界"
            }));
        }
        "MICRO_QR_CODE" => {
            opts.push(json!({
                "key": "qr_ec_level",
                "label": "纠错级别",
                "kind": "select",
                "default": "",
                "choices": [
                    {"value": "", "label": "自动"},
                    {"value": "L", "label": "L"},
                    {"value": "M", "label": "M"},
                    {"value": "Q", "label": "Q"}
                ],
                "tip": "留空自动，版本 1 仅自动"
            }));
            opts.push(json!({
                "key": "qr_version",
                "label": "符号尺寸",
                "kind": "optional_number",
                "default": null,
                "min": 1,
                "max": 4,
                "step": 1,
                "placeholder": "自动",
                "tip": "留空自动，可选 1–4"
            }));
        }
        "RMQR_CODE" => {
            opts.push(json!({
                "key": "qr_ec_level",
                "label": "纠错级别",
                "kind": "select",
                "default": "M",
                "choices": [
                    {"value": "M", "label": "M"},
                    {"value": "H", "label": "H"}
                ],
                "tip": "M 约 15%，H 约 30%"
            }));
            let mut size_choices = vec![json!({"value": "", "label": "自动"})];
            size_choices.extend(
                RMQR_VERSIONS
                    .iter()
                    .map(|v| json!({"value": v.name, "label": v.name})),
            );
            opts.push(json!({
                "key": "rmqr_size",
                "label": "符号尺寸",
                "kind": "select",
                "default": "",
                "choices": size_choices,
                "tip": "留空自动，共 32 种尺寸"
            }));
            opts.push(json!({
                "key": "charset",
                "label": "字符编码",
                "kind": "select",
                "default": "UTF-8",
                "choices": [
                    {"value": "UTF-8", "label": "UTF-8"},
                    {"value": "GB2312", "label": "GB2312"},
                    {"value": "GBK", "label": "GBK"},
                    {"value": "GB18030", "label": "GB18030"},
                    {"value": "Shift_JIS", "label": "Shift_JIS"},
                    {"value": "ISO-8859-1", "label": "ISO-8859-1"}
                ],
                "tip": "二维码文字编码"
            }));
        }
        "QR_CODE_MODEL_1" => {
            opts.push(json!({
                "key": "qr_ec_level",
                "label": "纠错级别",
                "kind": "select",
                "default": "L",
                "choices": [
                    {"value": "L", "label": "L"},
                    {"value": "M", "label": "M"},
                    {"value": "Q", "label": "Q"},
                    {"value": "H", "label": "H"}
                ],
                "tip": "级别越高容错越强"
            }));
            opts.push(json!({
                "key": "qr_version",
                "label": "符号尺寸",
                "kind": "optional_number",
                "default": null,
                "min": 1,
                "max": 14,
                "step": 1,
                "placeholder": "自动",
                "tip": "留空自动，可选 1–14"
            }));
        }
        "MICRO_PDF_417" => {
            opts.push(json!({
                "key": "pdf417_cols",
                "label": "列数",
                "kind": "select",
                "default": "",
                "choices": [
                    {"value": "", "label": "自动"},
                    {"value": "1", "label": "1"},
                    {"value": "2", "label": "2"},
                    {"value": "3", "label": "3"},
                    {"value": "4", "label": "4"}
                ],
                "tip": "数据列数 1–4，留空自动"
            }));
            opts.push(json!({
                "key": "pdf417_rows",
                "label": "行数",
                "kind": "optional_number",
                "default": null,
                "min": 4,
                "max": 44,
                "step": 1,
                "placeholder": "自动",
                "tip": "行数 4–44，须符合标准"
            }));
        }
        "MAXICODE" => {
            opts.push(json!({
                "key": "maxicode_mode",
                "label": "模式",
                "kind": "select",
                "default": "4",
                "choices": [
                    {"value": "2", "label": "模式 2"},
                    {"value": "3", "label": "模式 3"},
                    {"value": "4", "label": "模式 4"},
                    {"value": "5", "label": "模式 5"}
                ],
                "tip": "2/3 物流，4/5 通用"
            }));
            let carrier_when = json!({"key": "maxicode_mode", "values": ["2", "3"]});
            opts.push(json!({
                "key": "maxicode_postal",
                "label": "邮政编码",
                "kind": "text",
                "default": "",
                "placeholder": "如 99999",
                "visible_when": carrier_when,
                "tip": "模式 2 数字，模式 3 字母数字"
            }));
            opts.push(json!({
                "key": "maxicode_country",
                "label": "国家代码",
                "kind": "text",
                "default": "",
                "placeholder": "如 840",
                "visible_when": carrier_when,
                "tip": "1–3 位数字国家代码"
            }));
            opts.push(json!({
                "key": "maxicode_service",
                "label": "服务类别",
                "kind": "text",
                "default": "",
                "placeholder": "如 001",
                "visible_when": carrier_when,
                "tip": "1–3 位服务类别代码"
            }));
        }
        _ => {}
    }

    opts
}

pub fn catalog() -> Value {
    let items: Vec<Value> = FORMATS
        .iter()
        .map(|spec| {
            let narrow_range = if spec.id == "MAXICODE" {
                json!([0.5, 25.0])
            } else {
                json!([0.1, 25.0])
            };
            json!({
                "id": spec.id,
                "name": spec.name,
                "group": spec.group,
                "group_label": spec.group_label,
                "two_dimensional": spec.two_dimensional,
                "supports_bar_height": !spec.two_dimensional,
                "supports_include_text": !spec.two_dimensional,
                "supports_mm_size": true,
                "narrow_bar_mm_range": narrow_range,
                "bar_height_mm_range": if spec.two_dimensional { Value::Null } else { json!([1.0, 1000.0]) },
                "bar_height_tip": if spec.id == "GS1_DATABAR_EXPANDED_STACKED" {
                    "单行条高"
                } else {
                    "条码条高"
                },
                "input_syntax": spec.input_syntax,
                "validation_note": spec.validation_note,
                "options": format_options(spec),
            })
        })
        .collect();
    json!({
        "items": items,
        "unsupported_official": [],
        "note": "一维条码与 GS1 DataBar 支持显示文本"
    })
}
