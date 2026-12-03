//! Additive error metadata classification for API JSON error responses.
//!
//! Keeps existing short `"error"` strings completely untouched while emitting stable
//! `error_category` and `occurred_at` fields that frontends use to look up operator-friendly
//! expandable details.

use axum::http::StatusCode;
use std::time::{SystemTime, UNIX_EPOCH};

/// Current UNIX timestamp in seconds for error response metadata.
pub fn now_unix_seconds() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn contains_any(text: &str, patterns: &[&str]) -> bool {
    patterns.iter().any(|p| text.contains(p))
}

/// Classifies an `(http_status, user_message)` pair into a stable category key for UI detail
/// lookup. Returns `None` for self-explanatory single-field validation prompts so those error
/// boxes stay non-expandable.
pub fn infer_error_category(status: StatusCode, message: &str) -> Option<&'static str> {
    let text = message.trim();
    if text.is_empty() {
        return None;
    }

    // Specific device-state & print-interruption categories first.
    if contains_any(
        text,
        &["打印中断", "待核对", "上次提交未确认", "请现场核对"],
    ) {
        return Some("print_interrupted");
    }
    if contains_any(
        text,
        &[
            "舱盖未关",
            "舱盖打开",
            "舱盖已打开",
            "打印头舱盖未关",
            "复卷机舱盖未关",
        ],
    ) {
        return Some("cover_open");
    }
    if contains_any(
        text,
        &[
            "未装标签带",
            "未装标签卷",
            "未装套管碳带",
            "未装 PVC 套管",
            "未装耗材",
            "套管未正确装入",
            "耗材安装异常",
            "无法进纸或无纸",
            "进纸失败或无纸",
            "缺纸",
            "缺碳带",
            "耗材缺失",
            "进纸盒缺失",
            "进纸盒已空",
        ],
    ) {
        return Some("no_media");
    }
    if contains_any(
        text,
        &[
            "标签带已用完",
            "标签已用完",
            "套管碳带已用完",
            "耗材已用尽",
            "耗材用尽",
            "碳带不足",
            "已用完",
        ],
    ) {
        return Some("media_end");
    }
    if contains_any(
        text,
        &["切刀故障", "半切刀片", "全切刀片", "半切时切断", "半切切断"],
    ) {
        return Some("cutter_fault");
    }
    if contains_any(
        text,
        &[
            "卡纸",
            "出带异常",
            "送带异常",
            "碳带松弛",
            "碳带卡住",
            "定位异常",
            "未检测到黑标",
        ],
    ) {
        return Some("paper_jam");
    }
    if contains_any(
        text,
        &[
            "打印头过热",
            "电机过热",
            "环境温度过高",
            "温度异常",
            "冷却中",
        ],
    ) {
        return Some("overheat");
    }
    if contains_any(text, &["电源插拔异常", "电源适配器断开", "电源切换中止"]) {
        return Some("power_supply_error");
    }
    if contains_any(
        text,
        &[
            "电源电压过高",
            "电源适配器不匹配",
            "电源适配器不兼容",
            "USB 供电不支持",
        ],
    ) {
        return Some("high_voltage");
    }
    if contains_any(
        text,
        &[
            "电量不足",
            "电量偏低",
            "电池电量耗尽",
            "电池无法充电",
            "电池状态异常",
            "电压不足",
        ],
    ) {
        return Some("low_battery");
    }
    if contains_any(text, &["设备已关机", "关机中止打印", "自动关机中止"]) {
        return Some("power_off");
    }
    if contains_any(text, &["已装复卷机"]) {
        return Some("winder_remove");
    }
    if contains_any(text, &["未装复卷机"]) {
        return Some("winder_install");
    }
    if contains_any(text, &["已在设备上取消"]) {
        return Some("device_canceled");
    }
    if contains_any(
        text,
        &[
            "需更换标签带",
            "请更换标签卷",
            "不兼容标签带",
            "无法识别标签卷",
            "未识别标签卷",
            "未识别耗材",
            "未识别带宽",
            "不支持的标签卷规格",
            "不支持该标签卷",
            "不支持该标签规格",
            "耗材不支持黑红",
            "耗材不支持黑白",
            "耗材不符",
            "耗材不匹配",
            "耗材或分辨率不符",
            "与所选宽度不符",
            "与耗材不符",
            "与装载不符",
            "带宽不符",
            "大卷带不适用",
            "大卷带识别异常",
            "不支持大卷耗材",
            "暂不支持非模切大卷耗材",
            "已装清洁带",
            "已装模板带",
        ],
    ) {
        return Some("media_mismatch");
    }
    if contains_any(
        text,
        &[
            "剩余耗材不足",
            "余量低",
            "标签纸将尽",
            "碳带将尽",
            "耗材将尽",
            "纸张或标签将尽",
        ],
    ) {
        return Some("media_low");
    }
    if contains_any(
        text,
        &[
            "实际型号与登记型号",
            "型号不符",
            "型号不匹配",
            "不支持该设备型号",
        ],
    ) {
        return Some("model_mismatch");
    }
    if contains_any(text, &["高分辨模式错误", "不支持当前分辨率"]) {
        return Some("high_res_error");
    }
    if contains_any(
        text,
        &[
            "等待操作",
            "请滑动切刀裁切",
            "等待手动裁切",
            "等待裁切",
            "等待剥离标签",
            "等待取走标签",
            "等待取下标签",
            "等待按键",
            "已暂停",
            "出纸盒已满",
        ],
    ) {
        return Some("device_wait_action");
    }
    if contains_any(
        text,
        &[
            "代理繁忙",
            "设备被占用",
            "设备使用中",
            "设备忙碌",
            "缓冲已满",
            "请等待当前操作完成",
        ],
    ) {
        return Some("device_busy");
    }
    if contains_any(
        text,
        &[
            "无法连接设备",
            "设备响应超时",
            "设备连接中断",
            "通信错误",
            "打印端口未开启",
            "端口未就绪",
            "代理离线",
            "代理未连接",
            "设备脱机",
            "离线",
        ],
    ) {
        return Some("offline_unreachable");
    }
    if contains_any(text, &["未知状态", "设备状态未知"]) {
        return Some("unknown_state");
    }
    if contains_any(
        text,
        &["打印头存在坏点", "保养逾期", "出纸盒将满", "未知耗材"],
    ) || text == "设备告警"
        || text == "设备告警：请检查设备状态"
    {
        return Some("device_advisory");
    }
    if contains_any(
        text,
        &[
            "系统错误",
            "硬件故障",
            "风扇故障",
            "复卷机故障",
            "打印头故障",
            "外接选件不兼容",
            "其他故障",
            "需要维修",
            "设备报错",
            "设备告警",
            "设备状态异常",
            "设备未就绪",
        ],
    ) {
        return Some("hardware_fault");
    }
    if contains_any(
        text,
        &[
            "设备已停用",
            "已停用或删除",
            "无可用设备",
            "尚未获取设备状态",
        ],
    ) {
        return Some("printer_disabled");
    }
    if contains_any(
        text,
        &[
            "不支持裁切",
            "禁用半切",
            "磁性带禁切",
            "图片尺寸与设备不符",
            "参数不完整",
            "图像生成错误",
            "内存不足",
            "设置已变化",
            "配置已过期",
        ],
    ) {
        return Some("settings_conflict");
    }
    if contains_any(
        text,
        &["设备拒绝请求", "设备返回异常", "设备通信失败", "写入"],
    ) && contains_any(text, &["拒绝", "异常", "失败"])
    {
        return Some("device_rejected");
    }
    if contains_any(
        text,
        &[
            "文件过大",
            "图片过大",
            "格式不支持",
            "不支持此文件格式",
            "不支持此",
            "不支持该图片格式",
            "不是有效的 PNG 文件",
            "文件数据无效",
            "解析失败",
            "导入失败",
            "数据格式无效",
        ],
    ) {
        return Some("data_or_file_invalid");
    }

    // Explicit auth & rate-limiting text rules before status fallbacks.
    if status == StatusCode::TOO_MANY_REQUESTS
        || contains_any(
            text,
            &[
                "请求过于频繁",
                "尝试次数过多",
                "登录过于频繁",
                "活跃会话已达上限",
            ],
        )
    {
        return Some("rate_limited");
    }
    if contains_any(text, &["会话已过期", "登录已过期", "请重新登录"]) {
        return Some("session_expired");
    }
    if contains_any(text, &["请登录管理平台", "尚未登录", "未登录"]) {
        return Some("not_logged_in");
    }
    if status == StatusCode::UNAUTHORIZED {
        return Some("auth_failed");
    }
    if status == StatusCode::FORBIDDEN
        || contains_any(
            text,
            &[
                "无权访问",
                "访问密钥不正确",
                "访问密钥错误",
                "密码错误",
                "密钥错误",
                "会话校验失败",
            ],
        )
    {
        return Some("auth_failed");
    }
    if status.is_server_error() || contains_any(text, &["系统内部错误", "操作异常中断"])
    {
        return Some("server_internal");
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_device_states_and_keeps_simple_validations_non_expandable() {
        assert_eq!(
            infer_error_category(StatusCode::CONFLICT, "舱盖未关"),
            Some("cover_open")
        );
        assert_eq!(
            infer_error_category(StatusCode::CONFLICT, "打印头舱盖未关"),
            Some("cover_open")
        );
        assert_eq!(
            infer_error_category(StatusCode::CONFLICT, "复卷机舱盖未关"),
            Some("cover_open")
        );
        assert_eq!(
            infer_error_category(StatusCode::CONFLICT, "未装套管碳带"),
            Some("no_media")
        );
        assert_eq!(
            infer_error_category(StatusCode::CONFLICT, "未装标签带"),
            Some("no_media")
        );
        assert_eq!(
            infer_error_category(StatusCode::CONFLICT, "标签带已用完"),
            Some("media_end")
        );
        assert_eq!(
            infer_error_category(StatusCode::CONFLICT, "切刀故障"),
            Some("cutter_fault")
        );
        assert_eq!(
            infer_error_category(StatusCode::CONFLICT, "打印头过热"),
            Some("overheat")
        );
        assert_eq!(
            infer_error_category(StatusCode::CONFLICT, "电量不足"),
            Some("low_battery")
        );
        assert_eq!(
            infer_error_category(StatusCode::BAD_GATEWAY, "设备响应超时"),
            Some("offline_unreachable")
        );
        assert_eq!(
            infer_error_category(StatusCode::CONFLICT, "代理繁忙"),
            Some("device_busy")
        );
        assert_eq!(
            infer_error_category(
                StatusCode::CONFLICT,
                "打印中断（无法连接设备），已完 1/3 张"
            ),
            Some("print_interrupted")
        );
        assert_eq!(
            infer_error_category(StatusCode::UNAUTHORIZED, "访问密钥错误"),
            Some("auth_failed")
        );
        assert_eq!(
            infer_error_category(StatusCode::UNAUTHORIZED, "访问密钥不正确"),
            Some("auth_failed")
        );
        assert_eq!(
            infer_error_category(StatusCode::UNAUTHORIZED, "请登录管理平台"),
            Some("not_logged_in")
        );
        assert_eq!(
            infer_error_category(StatusCode::UNAUTHORIZED, "登录已过期，请重新登录"),
            Some("session_expired")
        );
        assert_eq!(
            infer_error_category(StatusCode::BAD_REQUEST, "该设备不支持此文件格式"),
            Some("data_or_file_invalid")
        );
        assert_eq!(
            infer_error_category(StatusCode::TOO_MANY_REQUESTS, "请稍后再试"),
            Some("rate_limited")
        );
        assert_eq!(
            infer_error_category(
                StatusCode::INTERNAL_SERVER_ERROR,
                "系统内部错误，请稍后重试"
            ),
            Some("server_internal")
        );
        assert_eq!(
            infer_error_category(StatusCode::CONFLICT, "打印头存在坏点"),
            Some("device_advisory")
        );
        assert_eq!(
            infer_error_category(StatusCode::CONFLICT, "保养逾期"),
            Some("device_advisory")
        );
        assert_eq!(
            infer_error_category(StatusCode::CONFLICT, "出纸盒将满"),
            Some("device_advisory")
        );
        assert_eq!(
            infer_error_category(StatusCode::CONFLICT, "未知耗材"),
            Some("device_advisory")
        );
        assert_eq!(
            infer_error_category(StatusCode::CONFLICT, "不支持大卷耗材"),
            Some("media_mismatch")
        );
        assert_eq!(
            infer_error_category(StatusCode::CONFLICT, "设备告警"),
            Some("device_advisory")
        );
        assert_eq!(
            infer_error_category(StatusCode::CONFLICT, "设备告警：硬件异常"),
            Some("hardware_fault")
        );
        // Simple empty-field prompts stay non-expandable (None).
        assert_eq!(
            infer_error_category(StatusCode::BAD_REQUEST, "请填写名称"),
            None
        );
        assert_eq!(
            infer_error_category(StatusCode::BAD_REQUEST, "请选择机型"),
            None
        );
    }
}
