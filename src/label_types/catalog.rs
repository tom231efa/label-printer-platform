//! Merged label style catalog with Brother and Epson official terminology mappings.
use serde_json::{Map, Value, json};

struct SoftwareName {
    product: &'static str,
    name: &'static str,
}

struct VendorOfficial {
    name: &'static str,
    name_en: Option<&'static str>,
    software: &'static [SoftwareName],
}

struct Compatibility {
    min_width_mm: Option<f64>,
    max_width_mm: Option<f64>,
    media_kinds: &'static [&'static str],
}

struct StyleEntry {
    id: &'static str,
    name: &'static str,
    category: &'static str,
    description: &'static str,
    width_mm: f64,
    height_mm: f64,
    layout: &'static str,
    origin: &'static str,
    brother: Option<VendorOfficial>,
    epson: Option<VendorOfficial>,
    requires: Option<&'static str>,
    compat: Compatibility,
}

const K_GENERAL: &[&str] = &[
    "tape",
    "fabric",
    "flexible",
    "ribbon",
    "self_laminating",
    "tube",
    "flag",
    "folder",
    "die_cut",
    "die_cut_round",
    "die_cut_oval",
    "cd_dvd",
    "wristband",
    "price_tag",
    "glasses",
    "self_expiring",
];
const K_TEXT_STRIP: &[&str] = &["tape", "fabric", "flexible", "ribbon"];
const K_RIBBON: &[&str] = &["ribbon", "tape", "fabric"];
const K_CARD: &[&str] = &[
    "tape",
    "flexible",
    "die_cut",
    "die_cut_round",
    "die_cut_oval",
];
const K_DIE_CUT: &[&str] = &["die_cut", "die_cut_round", "die_cut_oval", "cd_dvd"];
const K_WRAP: &[&str] = &["tape", "flexible", "self_laminating"];
const K_TAPE_CABLE: &[&str] = &["tape", "flexible"];
const K_FLAG: &[&str] = &["flag"];
const K_SELF_LAM: &[&str] = &["self_laminating", "tape", "flexible"];
const K_TUBE: &[&str] = &["tube"];
const K_ROUND: &[&str] = &["die_cut_round", "cd_dvd"];
const K_CD_DVD: &[&str] = &["cd_dvd"];
const K_OVAL: &[&str] = &["die_cut_oval"];
const K_WRISTBAND: &[&str] = &["wristband"];
const K_PRICE_TAG: &[&str] = &["price_tag"];
const K_GLASSES: &[&str] = &["glasses"];
const K_SELF_EXPIRING: &[&str] = &["self_expiring"];
const K_FOLDER: &[&str] = &["folder", "tape"];

const fn compat(
    min_width_mm: Option<f64>,
    max_width_mm: Option<f64>,
    media_kinds: &'static [&'static str],
) -> Compatibility {
    Compatibility {
        min_width_mm,
        max_width_mm,
        media_kinds,
    }
}

const fn sw(product: &'static str, name: &'static str) -> SoftwareName {
    SoftwareName { product, name }
}

const fn pte6(name: &'static str) -> SoftwareName {
    sw("P-touch Editor 6.13", name)
}

const fn le3(name: &'static str) -> SoftwareName {
    sw("Label Editor 3.0", name)
}

const fn official(
    name: &'static str,
    name_en: &'static str,
    software: &'static [SoftwareName],
) -> Option<VendorOfficial> {
    Some(VendorOfficial {
        name,
        name_en: Some(name_en),
        software,
    })
}

const STYLES: &[StyleEntry] = &[
    StyleEntry {
        id: "general",
        name: "通用连续标签",
        category: "常用",
        description: "任意长度的文字、图片和条码标签",
        width_mm: 50.0,
        height_mm: 18.0,
        layout: "standard",
        origin: "both",
        brother: official(
            "新建标签",
            "New Label",
            &[
                sw("P-touch Editor 6.13", "新建标签"),
                sw("P-touch Editor 5.4", "General"),
                sw("Cable Label Tool 1.0.101", "普通"),
            ],
        ),
        epson: official(
            "横写",
            "Horizontal Text",
            &[
                sw("Label Editor 2.11", "横写"),
                sw("Label Editor 3.0", "Horizontal Text"),
            ],
        ),
        requires: None,
        compat: compat(None, None, K_GENERAL),
    },
    StyleEntry {
        id: "vertical_text",
        name: "竖写标签",
        category: "常用",
        description: "纵向排布的连续标签",
        width_mm: 50.0,
        height_mm: 18.0,
        layout: "standard",
        origin: "epson",
        brother: None,
        epson: official(
            "竖写",
            "Vertical Text",
            &[
                sw("Label Editor 2.11", "竖写"),
                sw("Label Editor 3.0", "Vertical Text"),
            ],
        ),
        requires: None,
        compat: compat(None, None, K_TEXT_STRIP),
    },
    StyleEntry {
        id: "mix_length",
        name: "组合长度",
        category: "常用",
        description: "批量创建不同长度的纯文字标签",
        width_mm: 50.0,
        height_mm: 18.0,
        layout: "standard",
        origin: "epson",
        brother: None,
        epson: official(
            "组合长度",
            "Mix-Length",
            &[
                sw("Label Editor 2.11", "组合长度"),
                sw("Label Editor 3.0", "Mix-Length"),
            ],
        ),
        requires: None,
        compat: compat(None, None, K_TEXT_STRIP),
    },
    StyleEntry {
        id: "ribbon_repeat",
        name: "重复文本",
        category: "常用",
        description: "按间隔平铺重复文本，适合缎带",
        width_mm: 150.0,
        height_mm: 12.0,
        layout: "ribbon",
        origin: "epson",
        brother: None,
        epson: official(
            "重复文本打印",
            "Repeat Text Print",
            &[
                sw("Label Editor 2.11", "重复文本打印"),
                sw("Label Editor 3.0", "Repeat Text Print"),
            ],
        ),
        requires: None,
        compat: compat(Some(9.0), None, K_RIBBON),
    },
    StyleEntry {
        id: "import_horizontal",
        name: "数据导入（横向）",
        category: "常用",
        description: "横向标签，应用后打开数据导入",
        width_mm: 50.0,
        height_mm: 18.0,
        layout: "standard",
        origin: "epson",
        brother: None,
        epson: official(
            "拖曳（横写）",
            "Import (Horizontal Text)",
            &[
                sw("Label Editor 2.11", "拖曳（横写）"),
                sw("Label Editor 3.0", "Import (Horizontal Text)"),
            ],
        ),
        requires: None,
        compat: compat(None, None, K_GENERAL),
    },
    StyleEntry {
        id: "import_vertical",
        name: "数据导入（纵向）",
        category: "常用",
        description: "纵向标签，应用后打开数据导入",
        width_mm: 50.0,
        height_mm: 18.0,
        layout: "standard",
        origin: "epson",
        brother: None,
        epson: official(
            "拖曳（竖写）",
            "Import (Vertical Text)",
            &[
                sw("Label Editor 2.11", "拖曳（竖写）"),
                sw("Label Editor 3.0", "Import (Vertical Text)"),
            ],
        ),
        requires: None,
        compat: compat(None, None, K_TEXT_STRIP),
    },
    StyleEntry {
        id: "asset",
        name: "资产标签",
        category: "常用",
        description: "结构化物品管理，支持绑定字段",
        width_mm: 65.0,
        height_mm: 24.0,
        layout: "standard",
        origin: "epson",
        brother: None,
        epson: official(
            "物品管理",
            "Equipment Management",
            &[
                sw("Label Editor 2.11", "物品管理"),
                sw("Label Editor 3.0", "Equipment Management"),
            ],
        ),
        requires: None,
        compat: compat(Some(12.0), None, K_CARD),
    },
    StyleEntry {
        id: "die_cut",
        name: "模切 / 预切标签",
        category: "常用",
        description: "固定宽高的单张标签",
        width_mm: 50.0,
        height_mm: 30.0,
        layout: "die_cut",
        origin: "platform",
        brother: None,
        epson: None,
        requires: Some("需使用对应尺寸的模切 / 预切耗材"),
        compat: compat(None, None, K_DIE_CUT),
    },
    StyleEntry {
        id: "address",
        name: "地址标签",
        category: "常用",
        description: "地址与收件信息多行排版",
        width_mm: 90.0,
        height_mm: 36.0,
        layout: "standard",
        origin: "platform",
        brother: None,
        epson: None,
        requires: None,
        compat: compat(Some(18.0), None, K_CARD),
    },
    StyleEntry {
        id: "barcode",
        name: "条码标签",
        category: "常用",
        description: "机器可读编码与人眼可读文字",
        width_mm: 60.0,
        height_mm: 30.0,
        layout: "standard",
        origin: "platform",
        brother: None,
        epson: None,
        requires: None,
        compat: compat(Some(12.0), None, K_CARD),
    },
    StyleEntry {
        id: "cable_wrap",
        name: "线缆缠绕",
        category: "线缆",
        description: "按线径计算长度，支持重复排布",
        width_mm: 50.0,
        height_mm: 24.0,
        layout: "wrap",
        origin: "both",
        brother: official(
            "电缆缠绕标签",
            "Cable Wrap",
            &[
                sw("P-touch Editor 6.13", "电缆缠绕标签"),
                sw("P-touch Editor 5.4", "Cable Wrap"),
                sw("Cable Label Tool 1.0.101", "电缆缠绕标签"),
            ],
        ),
        epson: official(
            "包布",
            "Wrap",
            &[
                sw("Label Editor 2.11", "包布"),
                sw("Label Editor 3.0", "Wrap"),
            ],
        ),
        requires: None,
        compat: compat(Some(9.0), None, K_WRAP),
    },
    StyleEntry {
        id: "cable_flag",
        name: "电缆旗帜",
        category: "线缆",
        description: "两侧标识中间绕线，支持双面倒置",
        width_mm: 80.0,
        height_mm: 18.0,
        layout: "flag",
        origin: "both",
        brother: official(
            "电缆标记",
            "Cable Flag",
            &[
                sw("P-touch Editor 6.13", "电缆标记"),
                sw("P-touch Editor 5.4", "Cable Flag"),
                sw("Cable Label Tool 1.0.101", "电缆旗帜标签"),
            ],
        ),
        epson: official(
            "标志旗",
            "Flag",
            &[
                sw("Label Editor 2.11", "标志旗"),
                sw("Label Editor 3.0", "Flag"),
            ],
        ),
        requires: None,
        compat: compat(Some(9.0), None, K_TAPE_CABLE),
    },
    StyleEntry {
        id: "diecut_flag",
        name: "模切旗帜",
        category: "线缆",
        description: "水平对折，带绕线尾",
        width_mm: 44.87,
        height_mm: 17.92,
        layout: "flag",
        origin: "brother",
        brother: official(
            "模切旗帜标签",
            "Die-cut Flag",
            &[
                sw("P-touch Editor 6.13", "模切旗帜标签"),
                sw("P-touch Editor 5.4", "Die-cut Flag"),
                sw("Cable Label Tool 1.0.101", "模切旗帜标签"),
            ],
        ),
        epson: None,
        requires: Some("需使用模切旗帜耗材"),
        compat: compat(None, None, K_FLAG),
    },
    StyleEntry {
        id: "self_laminating",
        name: "自覆膜线缆",
        category: "线缆",
        description: "保留透明覆膜区，自动适配打印区",
        width_mm: 53.9,
        height_mm: 24.0,
        layout: "self_laminating",
        origin: "both",
        brother: official(
            "自覆膜标签",
            "Self-Laminating",
            &[
                sw("P-touch Editor 6.13", "自覆膜标签"),
                sw("P-touch Editor 5.4", "Self-Laminating"),
            ],
        ),
        epson: official(
            "线缆",
            "Self-Lam",
            &[
                sw("Label Editor 2.11", "线缆"),
                sw("Label Editor 3.0", "Self-Lam"),
            ],
        ),
        requires: Some("需使用自覆膜线缆专用耗材"),
        compat: compat(Some(18.0), None, K_SELF_LAM),
    },
    StyleEntry {
        id: "heat_shrink",
        name: "热缩管",
        category: "线缆",
        description: "热缩管标识，支持管径预设",
        width_mm: 40.0,
        height_mm: 18.0,
        layout: "heat_shrink",
        origin: "both",
        brother: official(
            "热缩管",
            "Heat Shrink Tube",
            &[
                sw("P-touch Editor 6.13", "热缩管"),
                sw("P-touch Editor 5.4", "Heat Shrink Tube"),
                sw("Cable Label Tool 1.0.101", "热缩管"),
            ],
        ),
        epson: official(
            "热缩管",
            "Heat Shrink Tube",
            &[
                sw("Label Editor 2.11", "热缩管"),
                sw("Label Editor 3.0", "Heat Shrink Tube"),
            ],
        ),
        requires: Some("需使用热缩管专用耗材"),
        compat: compat(None, None, K_TUBE),
    },
    StyleEntry {
        id: "pvc_tube",
        name: "PVC 套管",
        category: "线缆",
        description: "PVC 套管标识与管径预设",
        width_mm: 40.0,
        height_mm: 12.0,
        layout: "heat_shrink",
        origin: "brother",
        brother: official(
            "PVC套管",
            "PVC Tube",
            &[
                sw("P-touch Editor 5.4", "PVC Tube"),
                sw("Cable Label Tool 1.0.101", "PVC套管"),
            ],
        ),
        epson: None,
        requires: Some("需使用 PVC 套管耗材"),
        compat: compat(None, None, K_TUBE),
    },
    StyleEntry {
        id: "faceplate",
        name: "面板标识",
        category: "电气",
        description: "面板分格标识，支持分隔样式",
        width_mm: 48.0,
        height_mm: 12.0,
        layout: "panel",
        origin: "both",
        brother: official(
            "面板",
            "Faceplate",
            &[
                sw("P-touch Editor 6.13", "面板"),
                sw("P-touch Editor 5.4", "Faceplate"),
                sw("Cable Label Tool 1.0.101", "面板"),
            ],
        ),
        epson: official(
            "面板",
            "Faceplate",
            &[
                sw("Label Editor 2.11", "面板"),
                sw("Label Editor 3.0", "Faceplate"),
            ],
        ),
        requires: None,
        compat: compat(Some(6.0), None, K_TAPE_CABLE),
    },
    StyleEntry {
        id: "patch_panel",
        name: "配线架",
        category: "电气",
        description: "按端口节距分格，支持倍率反序",
        width_mm: 120.0,
        height_mm: 18.0,
        layout: "panel",
        origin: "both",
        brother: official(
            "配线架",
            "Patch Panel",
            &[
                sw("P-touch Editor 6.13", "配线架"),
                sw("P-touch Editor 5.4", "Patch Panel"),
                sw("Cable Label Tool 1.0.101", "配线架"),
            ],
        ),
        epson: official(
            "接插板",
            "Patch Panel",
            &[
                sw("Label Editor 2.11", "接插板"),
                sw("Label Editor 3.0", "Patch Panel"),
            ],
        ),
        requires: None,
        compat: compat(Some(9.0), None, K_TAPE_CABLE),
    },
    StyleEntry {
        id: "punchdown_block",
        name: "配线块",
        category: "电气",
        description: "打孔块分线对与双排编号",
        width_mm: 100.0,
        height_mm: 18.0,
        layout: "panel",
        origin: "both",
        brother: official(
            "信息模块",
            "Punch-Down Block",
            &[
                sw("P-touch Editor 6.13", "信息模块"),
                sw("P-touch Editor 5.4", "Punch-Down Block"),
                sw("Cable Label Tool 1.0.101", "信息模块"),
            ],
        ),
        epson: official(
            "打孔区域",
            "Punch Block",
            &[
                sw("Label Editor 2.11", "打孔区域"),
                sw("Label Editor 3.0", "Punch Block"),
            ],
        ),
        requires: None,
        compat: compat(Some(12.0), None, K_TAPE_CABLE),
    },
    StyleEntry {
        id: "block_66",
        name: "66 型配线块",
        category: "电气",
        description: "单排分格打线块，支持文字方向",
        width_mm: 100.0,
        height_mm: 12.0,
        layout: "panel",
        origin: "epson",
        brother: None,
        epson: official(
            "区域-66",
            "Block-66",
            &[
                sw("Label Editor 2.11", "区域-66"),
                sw("Label Editor 3.0", "Block-66"),
            ],
        ),
        requires: None,
        compat: compat(Some(6.0), None, K_TAPE_CABLE),
    },
    StyleEntry {
        id: "terminal_block",
        name: "端子排",
        category: "电气",
        description: "按端子节距分格，支持分隔倍率",
        width_mm: 100.0,
        height_mm: 12.0,
        layout: "terminal",
        origin: "brother",
        brother: official(
            "端子块",
            "Terminal Block",
            &[sw("P-touch Editor 6.13", "端子块")],
        ),
        epson: None,
        requires: None,
        compat: compat(Some(6.0), None, K_TAPE_CABLE),
    },
    StyleEntry {
        id: "breaker_box",
        name: "断路器面板",
        category: "电气",
        description: "回路开关分区，支持多倍宽模块",
        width_mm: 100.0,
        height_mm: 24.0,
        layout: "panel",
        origin: "brother",
        brother: official(
            "断路器盒",
            "Breaker Box",
            &[sw("P-touch Editor 6.13", "断路器盒")],
        ),
        epson: None,
        requires: None,
        compat: compat(Some(12.0), None, K_TAPE_CABLE),
    },
    StyleEntry {
        id: "round_label",
        name: "圆形标签",
        category: "异形",
        description: "圆形模切标签，文字居中排版",
        width_mm: 19.98,
        height_mm: 19.98,
        layout: "round",
        origin: "both",
        brother: official("圆形标签", "Round Label", &[pte6("圆形标签")]),
        epson: official("圆形模切", "Round Die-Cut", &[le3("Round Die-Cut")]),
        requires: Some("需使用圆形模切耗材"),
        compat: compat(None, None, K_ROUND),
    },
    StyleEntry {
        id: "cd_dvd_label",
        name: "光盘标签",
        category: "异形",
        description: "光盘圆标，避开中心孔上下排版",
        width_mm: 52.32,
        height_mm: 52.32,
        layout: "cd_dvd",
        origin: "brother",
        brother: official("光盘标签", "CD/DVD Label", &[pte6("光盘标签")]),
        epson: None,
        requires: Some("需使用光盘圆形耗材"),
        compat: compat(None, None, K_CD_DVD),
    },
    StyleEntry {
        id: "oval_label",
        name: "椭圆标签",
        category: "异形",
        description: "椭圆模切标签，内容居中排版",
        width_mm: 37.96,
        height_mm: 24.98,
        layout: "oval",
        origin: "epson",
        brother: None,
        epson: official("椭圆模切", "Oval Die-Cut", &[le3("Oval Die-Cut")]),
        requires: Some("需使用椭圆模切耗材"),
        compat: compat(None, None, K_OVAL),
    },
    StyleEntry {
        id: "wristband",
        name: "腕带标签",
        category: "异形",
        description: "活动腕带标签，两端留非打印尾",
        width_mm: 138.01,
        height_mm: 21.42,
        layout: "wristband",
        origin: "brother",
        brother: official("腕带标签", "Wristband", &[pte6("腕带标签")]),
        epson: None,
        requires: Some("需使用腕带耗材"),
        compat: compat(None, None, K_WRISTBAND),
    },
    StyleEntry {
        id: "price_tag",
        name: "折叠价签",
        category: "异形",
        description: "水平中折价签，支持背面倒置",
        width_mm: 53.93,
        height_mm: 20.15,
        layout: "price_tag",
        origin: "brother",
        brother: official("折叠价签", "Folded Price Tag", &[pte6("折叠价签")]),
        epson: None,
        requires: Some("需使用折叠价签耗材"),
        compat: compat(None, None, K_PRICE_TAG),
    },
    StyleEntry {
        id: "glasses_tag",
        name: "眼镜标签",
        category: "异形",
        description: "水平中折眼镜签，支持背面倒置",
        width_mm: 32.0,
        height_mm: 15.16,
        layout: "glasses_tag",
        origin: "brother",
        brother: official("眼镜标签", "Glasses Tag", &[pte6("眼镜标签")]),
        epson: None,
        requires: Some("需使用眼镜标签耗材"),
        compat: compat(None, None, K_GLASSES),
    },
    StyleEntry {
        id: "self_expiring",
        name: "自失效标签",
        category: "异形",
        description: "访客自失效标签，支持二维码",
        width_mm: 65.11,
        height_mm: 44.03,
        layout: "self_expiring",
        origin: "brother",
        brother: official("自失效标签", "Self-Expiring Badge", &[pte6("自失效标签")]),
        epson: None,
        requires: Some("需使用自失效标签耗材"),
        compat: compat(None, None, K_SELF_EXPIRING),
    },
    StyleEntry {
        id: "folder_index",
        name: "文件夹索引",
        category: "异形",
        description: "水平中折双面文件夹索引",
        width_mm: 60.0,
        height_mm: 15.24,
        layout: "folder_index",
        origin: "epson",
        brother: None,
        epson: official(
            "文件夹标签",
            "Folder Index",
            &[sw("Label Editor 2.11", "文件夹"), le3("Index")],
        ),
        requires: Some("需使用索引带或常规标签带"),
        compat: compat(Some(18.0), None, K_FOLDER),
    },
];

fn vendor_json(info: &VendorOfficial) -> Value {
    let mut obj = Map::new();
    obj.insert("name".into(), json!(info.name));
    if let Some(name_en) = info.name_en {
        obj.insert("name_en".into(), json!(name_en));
    }
    let software: Vec<Value> = info
        .software
        .iter()
        .map(|entry| json!({ "product": entry.product, "name": entry.name }))
        .collect();
    obj.insert("software".into(), Value::Array(software));
    Value::Object(obj)
}

fn style_json(entry: &StyleEntry) -> Value {
    let mut official_map = Map::new();
    if let Some(ref brother) = entry.brother {
        official_map.insert("brother".into(), vendor_json(brother));
    }
    if let Some(ref epson) = entry.epson {
        official_map.insert("epson".into(), vendor_json(epson));
    }
    let mut compat_map = Map::new();
    if let Some(min_w) = entry.compat.min_width_mm {
        compat_map.insert("min_width_mm".into(), json!(min_w));
    }
    if let Some(max_w) = entry.compat.max_width_mm {
        compat_map.insert("max_width_mm".into(), json!(max_w));
    }
    compat_map.insert("media_kinds".into(), json!(entry.compat.media_kinds));
    let mut obj = Map::new();
    obj.insert("id".into(), json!(entry.id));
    obj.insert("name".into(), json!(entry.name));
    obj.insert("category".into(), json!(entry.category));
    obj.insert("description".into(), json!(entry.description));
    obj.insert("width_mm".into(), json!(entry.width_mm));
    obj.insert("height_mm".into(), json!(entry.height_mm));
    obj.insert("layout".into(), json!(entry.layout));
    obj.insert("fields".into(), json!(["编号", "名称"]));
    obj.insert("origin".into(), json!(entry.origin));
    obj.insert("official".into(), Value::Object(official_map));
    obj.insert("compatibility".into(), Value::Object(compat_map));
    if let Some(requires) = entry.requires {
        obj.insert("requires".into(), json!(requires));
    }
    Value::Object(obj)
}

pub fn items() -> Vec<Value> {
    STYLES.iter().map(style_json).collect()
}
