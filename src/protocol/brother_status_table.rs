//! Canonical Brother P-touch 32-byte status tables (Raster Command Reference 1.02 pp. 24-31;
//! PT-E550W / PT-P750W Raster Reference p. 26).
use crate::protocol::device_state::StatusSeverity;

#[derive(Debug, Clone, Copy)]
pub struct BitRule {
    pub field: &'static str,
    pub bit: u8,
    pub mask: u8,
    pub official_name: &'static str,
    pub label: &'static str,
    pub action: &'static str,
    pub recoverable_busy: bool,
    pub category: &'static str,
}

#[derive(Debug, Clone, Copy)]
pub struct CodeRule {
    pub code: u8,
    pub official_name: &'static str,
    pub label: &'static str,
    pub action: &'static str,
    pub severity: StatusSeverity,
    pub recoverable_busy: bool,
    pub category: &'static str,
}

#[derive(Debug, Clone, Copy)]
pub struct PhaseRule {
    pub phase_type: u8,
    pub phase_number: u16,
    pub official_name: &'static str,
    pub label: &'static str,
    pub action: &'static str,
    pub severity: StatusSeverity,
    pub recoverable_busy: bool,
    pub category: &'static str,
}

const fn bit(
    field: &'static str,
    bit: u8,
    official_name: &'static str,
    label: &'static str,
    action: &'static str,
    recoverable_busy: bool,
    category: &'static str,
) -> BitRule {
    BitRule {
        field,
        bit,
        mask: 1 << bit,
        official_name,
        label,
        action,
        recoverable_busy,
        category,
    }
}

const fn code(
    code: u8,
    official_name: &'static str,
    label: &'static str,
    action: &'static str,
    severity: StatusSeverity,
    recoverable_busy: bool,
    category: &'static str,
) -> CodeRule {
    CodeRule {
        code,
        official_name,
        label,
        action,
        severity,
        recoverable_busy,
        category,
    }
}

const fn phase(
    (phase_type, phase_number): (u8, u16),
    official_name: &'static str,
    label: &'static str,
    action: &'static str,
    severity: StatusSeverity,
    recoverable_busy: bool,
    category: &'static str,
) -> PhaseRule {
    PhaseRule {
        phase_type,
        phase_number,
        official_name,
        label,
        action,
        severity,
        recoverable_busy,
        category,
    }
}

pub const ERROR_1_TABLE: &[BitRule] = &[
    bit(
        "error_1",
        0,
        "No media",
        "未装标签带",
        "请装入标签带并关好舱盖",
        false,
        "no_media",
    ),
    bit(
        "error_1",
        1,
        "End of media",
        "标签带已用完",
        "请更换标签带并重新同步",
        false,
        "media_end",
    ),
    bit(
        "error_1",
        2,
        "Cutter jam",
        "切刀故障",
        "请检查切刀并清除卡住的标签带",
        false,
        "cutter_fault",
    ),
    bit(
        "error_1",
        3,
        "Weak batteries",
        "电量不足",
        "请更换电池或接通电源",
        false,
        "low_battery",
    ),
    bit(
        "error_1",
        4,
        "Printer in use",
        "设备使用中",
        "设备忙碌，请稍候",
        true,
        "device_busy",
    ),
    bit(
        "error_1",
        5,
        "Machine turned off",
        "设备已关机",
        "请打开电源并重新同步",
        false,
        "power_off",
    ),
    bit(
        "error_1",
        6,
        "High-voltage adapter",
        "电源电压过高",
        "请断开电源并更换原装电源适配器",
        false,
        "high_voltage",
    ),
];

pub const ERROR_2_TABLE: &[BitRule] = &[
    bit(
        "error_2",
        0,
        "Replace media / Wrong media",
        "需更换标签带",
        "当前标签带不可用，请更换",
        false,
        "media_mismatch",
    ),
    bit(
        "error_2",
        1,
        "Expansion buffer full",
        "扩展缓冲已满",
        "设备缓冲已满，请稍候",
        true,
        "device_busy",
    ),
    bit(
        "error_2",
        2,
        "Communication error",
        "通信错误",
        "请检查网络连接并重新同步",
        false,
        "offline_unreachable",
    ),
    bit(
        "error_2",
        3,
        "Communication buffer full",
        "通信缓冲已满",
        "设备缓冲已满，请稍候",
        true,
        "device_busy",
    ),
    bit(
        "error_2",
        4,
        "Cover open",
        "舱盖未关",
        "请关好舱盖",
        false,
        "cover_open",
    ),
    bit(
        "error_2",
        5,
        "Overheating",
        "打印头过热",
        "请等待打印头冷却",
        false,
        "overheat",
    ),
    bit(
        "error_2",
        6,
        "Black marking not detected",
        "未检测到黑标",
        "请检查标签带位置或更换带盒",
        false,
        "paper_jam",
    ),
    bit(
        "error_2",
        7,
        "System error",
        "系统错误",
        "请重启设备",
        false,
        "hardware_fault",
    ),
];

pub const EXTENDED_ERROR_TABLE: &[CodeRule] = &[
    code(
        0x10,
        "FLe tape end",
        "FLe 模切旗帜已用完",
        "请更换新的 FLe 模切旗帜盒",
        StatusSeverity::Error,
        false,
        "media_end",
    ),
    code(
        0x1d,
        "High-resolution / draft printing error",
        "高分辨模式错误",
        "请改用标准模式或接通电源",
        StatusSeverity::Error,
        false,
        "high_res_error",
    ),
    code(
        0x1e,
        "Adapter pull/insert error",
        "电源插拔异常",
        "请检查电源连接并重新同步",
        StatusSeverity::Error,
        false,
        "power_supply_error",
    ),
    code(
        0x21,
        "Incompatible media",
        "不兼容标签带",
        "请更换支持的标签带",
        StatusSeverity::Error,
        false,
        "media_mismatch",
    ),
    code(
        0x27,
        "Unsupported USB Power Source",
        "USB 供电不支持",
        "请更换支持的 USB 电源",
        StatusSeverity::Error,
        false,
        "high_voltage",
    ),
];

pub const STATE_TYPE_TABLE: &[CodeRule] = &[
    code(
        0x00,
        "Reply to status request",
        "状态查询响应",
        "",
        StatusSeverity::Ok,
        false,
        "device_busy",
    ),
    code(
        0x01,
        "Printing completed",
        "打印完成",
        "上一张刚完成，请稍候",
        StatusSeverity::Info,
        true,
        "device_busy",
    ),
    code(
        0x02,
        "Error occurred",
        "设备报错",
        "请检查设备并排除故障",
        StatusSeverity::Error,
        false,
        "hardware_fault",
    ),
    code(
        0x04,
        "Turned off",
        "设备已关机",
        "请打开电源并重新同步",
        StatusSeverity::Error,
        false,
        "power_off",
    ),
    code(
        0x05,
        "Notification",
        "状态通知",
        "设备处理中，请稍候",
        StatusSeverity::Info,
        true,
        "device_busy",
    ),
    code(
        0x06,
        "Phase change",
        "阶段变化",
        "设备切换中，请稍候",
        StatusSeverity::Info,
        true,
        "device_busy",
    ),
];

pub const PHASE_TABLE: &[PhaseRule] = &[
    phase(
        (0x00, 0x0000),
        "Waiting to receive",
        "就绪",
        "",
        StatusSeverity::Ok,
        false,
        "device_busy",
    ),
    phase(
        (0x00, 0x0001),
        "Feeding",
        "进带中",
        "正在进带，请稍候",
        StatusSeverity::Info,
        true,
        "device_busy",
    ),
    phase(
        (0x01, 0x0000),
        "Printing",
        "打印中",
        "正在打印，请稍候",
        StatusSeverity::Info,
        true,
        "device_busy",
    ),
    phase(
        (0x01, 0x0014),
        "Cover open while receiving",
        "接收时舱盖打开",
        "请关好舱盖并核对输出",
        StatusSeverity::Error,
        false,
        "cover_open",
    ),
];

pub const NOTIFICATION_TABLE: &[CodeRule] = &[
    code(
        0x00,
        "Not available",
        "无通知",
        "",
        StatusSeverity::Ok,
        false,
        "device_busy",
    ),
    code(
        0x01,
        "Cover open",
        "舱盖未关",
        "请关好舱盖",
        StatusSeverity::Error,
        false,
        "cover_open",
    ),
    code(
        0x02,
        "Cover closed",
        "舱盖已关好",
        "舱盖已关好，等待识别标签带",
        StatusSeverity::Info,
        true,
        "device_busy",
    ),
    code(
        0x03,
        "Cooling (started)",
        "冷却中",
        "打印头冷却中，完成后继续",
        StatusSeverity::Info,
        true,
        "overheat",
    ),
    code(
        0x04,
        "Cooling (finished)",
        "冷却完成",
        "冷却完成，等待就绪",
        StatusSeverity::Info,
        true,
        "device_busy",
    ),
    code(
        0x0b,
        "Cut wait (started)",
        "等待手动裁切",
        "请手动裁切标签后继续",
        StatusSeverity::Info,
        true,
        "device_wait_action",
    ),
    code(
        0x0c,
        "Cut wait (finished)",
        "手动裁切完成",
        "已裁切，等待继续",
        StatusSeverity::Info,
        true,
        "device_busy",
    ),
];

pub fn lookup_bit(field: &str, bit_index: u8) -> Option<&'static BitRule> {
    let table = if field == "error_1" {
        ERROR_1_TABLE
    } else {
        ERROR_2_TABLE
    };
    table.iter().find(|rule| rule.bit == bit_index)
}

pub fn lookup_extended(code_val: u8) -> Option<&'static CodeRule> {
    EXTENDED_ERROR_TABLE
        .iter()
        .find(|rule| rule.code == code_val)
}

pub fn lookup_state_type(code_val: u8) -> Option<&'static CodeRule> {
    STATE_TYPE_TABLE.iter().find(|rule| rule.code == code_val)
}

pub fn lookup_phase(phase_type: u8, phase_number: u16) -> Option<&'static PhaseRule> {
    PHASE_TABLE
        .iter()
        .find(|rule| rule.phase_type == phase_type && rule.phase_number == phase_number)
}

pub fn lookup_notification(code_val: u8) -> Option<&'static CodeRule> {
    NOTIFICATION_TABLE.iter().find(|rule| rule.code == code_val)
}

#[derive(Debug, Clone, Copy)]
pub struct WebStatusRule {
    pub names: &'static [&'static str],
    pub state_category: &'static str,
    pub code: &'static str,
    pub label: &'static str,
    pub severity: StatusSeverity,
    pub recoverable_busy: bool,
    pub action: &'static str,
    pub issue_category: &'static str,
}

const fn web_stopped(
    names: &'static [&'static str],
    code: &'static str,
    label: &'static str,
    severity: StatusSeverity,
    action: &'static str,
    issue_category: &'static str,
) -> WebStatusRule {
    WebStatusRule {
        names,
        state_category: "stopped",
        code,
        label,
        severity,
        recoverable_busy: false,
        action,
        issue_category,
    }
}

const fn web_busy(
    names: &'static [&'static str],
    code: &'static str,
    label: &'static str,
    action: &'static str,
    issue_category: &'static str,
) -> WebStatusRule {
    WebStatusRule {
        names,
        state_category: "busy",
        code,
        label,
        severity: StatusSeverity::Info,
        recoverable_busy: true,
        action,
        issue_category,
    }
}

pub const WEB_STATUS_TABLE: &[WebStatusRule] = &[
    web_stopped(
        &[
            "COVER OPEN",
            "TAPE COVER OPEN",
            "DOOR OPEN",
            "TOP COVER OPEN",
        ],
        "web_status:cover_open",
        "舱盖未关",
        StatusSeverity::Error,
        "请关好舱盖",
        "cover_open",
    ),
    web_stopped(
        &[
            "NO MEDIA",
            "NO TAPE",
            "NO CASSETTE",
            "TAPE EMPTY",
            "EMPTY",
            "NO PAPER",
        ],
        "web_status:no_media",
        "未装标签带",
        StatusSeverity::Error,
        "请装入标签带并关好舱盖",
        "no_media",
    ),
    web_stopped(
        &["END OF MEDIA", "TAPE END", "MEDIA END", "OUT OF PAPER"],
        "web_status:media_end",
        "标签带已用完",
        StatusSeverity::Error,
        "请更换新标签带",
        "media_end",
    ),
    web_stopped(
        &[
            "REPLACE MEDIA",
            "WRONG MEDIA",
            "WRONG TAPE",
            "INCOMPATIBLE MEDIA",
            "INCOMPATIBLE TAPE",
            "MEDIA ERROR",
            "TAPE ERROR",
        ],
        "web_status:media_mismatch",
        "不兼容标签带",
        StatusSeverity::Error,
        "请更换支持的标签带",
        "media_mismatch",
    ),
    web_stopped(
        &["CUTTER JAM", "CUTTER ERROR"],
        "web_status:cutter_jam",
        "切刀故障",
        StatusSeverity::Error,
        "请关机检查切刀后重启",
        "cutter_fault",
    ),
    web_stopped(
        &["JAM", "TAPE JAM", "PAPER JAM", "MEDIA JAM"],
        "web_status:paper_jam",
        "标签卡纸",
        StatusSeverity::Error,
        "请打开舱盖清理卡纸",
        "paper_jam",
    ),
    web_stopped(
        &[
            "OVERHEATING",
            "OVERHEAT",
            "HEAD OVERHEAT",
            "HIGH TEMPERATURE",
        ],
        "web_status:overheat",
        "打印头过热",
        StatusSeverity::Error,
        "请等待设备冷却后再试",
        "overheat",
    ),
    web_busy(
        &["COOLING", "COOL DOWN"],
        "web_status:cooling",
        "冷却中",
        "请等待设备冷却",
        "overheat",
    ),
    web_stopped(
        &[
            "WEAK BATTERIES",
            "LOW BATTERY",
            "BATTERY LOW",
            "BATTERY WEAK",
        ],
        "web_status:low_battery",
        "电量不足",
        StatusSeverity::Error,
        "请接通电源或更换电池",
        "low_battery",
    ),
    web_stopped(
        &[
            "HIGH-VOLTAGE ADAPTER",
            "HIGH VOLTAGE ADAPTER",
            "HIGH VOLTAGE",
        ],
        "web_status:high_voltage",
        "电源电压异常",
        StatusSeverity::Error,
        "请更换原装电源适配器",
        "high_voltage",
    ),
    web_busy(
        &["PRINTING"],
        "web_status:printing",
        "打印中",
        "正在打印，请稍候",
        "device_busy",
    ),
    web_busy(
        &["FEEDING", "TAPE FEEDING"],
        "web_status:feeding",
        "进带中",
        "正在进带，请稍候",
        "device_busy",
    ),
    web_busy(
        &[
            "RECEIVING",
            "RECEIVING DATA",
            "BUSY",
            "PRINTER IN USE",
            "PLEASE WAIT",
            "BUFFER FULL",
            "PROCESSING",
            "INITIALIZING",
        ],
        "web_status:busy",
        "设备忙碌",
        "设备忙碌，请稍候",
        "device_busy",
    ),
    web_stopped(
        &["PAUSED", "PAUSE"],
        "web_status:paused",
        "已暂停",
        StatusSeverity::Warn,
        "请在设备端解除暂停后重试",
        "device_wait_action",
    ),
    web_stopped(
        &["OFFLINE", "COMMUNICATION ERROR"],
        "web_status:offline",
        "设备脱机",
        StatusSeverity::Error,
        "请检查连接并重新同步",
        "offline_unreachable",
    ),
    web_stopped(
        &["POWER OFF", "TURNED OFF"],
        "web_status:power_off",
        "设备已关机",
        StatusSeverity::Error,
        "请打开设备电源",
        "power_off",
    ),
    web_stopped(
        &[
            "SYSTEM ERROR",
            "HARDWARE ERROR",
            "PRINTER ERROR",
            "MACHINE ERROR",
            "ERROR",
        ],
        "web_status:system_error",
        "系统错误",
        StatusSeverity::Error,
        "请重启设备后重新同步",
        "hardware_fault",
    ),
];

pub fn lookup_web_status(normalized: &str) -> Option<&'static WebStatusRule> {
    WEB_STATUS_TABLE
        .iter()
        .find(|rule| rule.names.contains(&normalized))
}
