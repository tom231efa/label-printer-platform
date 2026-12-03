import { t } from "../i18n/index.ts";

export type NoticeDetailCategory =
  | "cover_open"
  | "no_media"
  | "media_end"
  | "media_mismatch"
  | "media_low"
  | "paper_jam"
  | "cutter_fault"
  | "overheat"
  | "low_battery"
  | "high_voltage"
  | "power_supply_error"
  | "power_off"
  | "offline_unreachable"
  | "device_busy"
  | "hardware_fault"
  | "device_advisory"
  | "unknown_state"
  | "winder_remove"
  | "winder_install"
  | "device_canceled"
  | "device_wait_action"
  | "model_mismatch"
  | "high_res_error"
  | "print_interrupted"
  | "auth_failed"
  | "not_logged_in"
  | "session_expired"
  | "settings_conflict"
  | "printer_disabled"
  | "data_or_file_invalid"
  | "rate_limited"
  | "device_rejected"
  | "server_internal";

export interface NoticeDetail {
  readonly category: string;
  readonly what: string;
  readonly how: string;
  readonly deviceName?: string;
  readonly deviceState?: string;
  readonly occurredAtText?: string;
}

export interface NoticeDeviceIssueHint {
  readonly code?: string;
  readonly label?: string;
  readonly action?: string;
  readonly category?: string;
}

export interface NoticeErrorMetaHint {
  readonly message: string;
  readonly category?: string | null;
  readonly http?: number | null;
  readonly occurredAt?: number | string | Date | null;
}

export interface NoticeDetailContext {
  readonly category?: string | null;
  readonly code?: string | null;
  readonly action?: string | null;
  readonly http?: number | null;
  readonly deviceName?: string | null;
  readonly deviceState?: string | null;
  readonly deviceIssues?: readonly NoticeDeviceIssueHint[] | null;
  readonly errorMeta?: NoticeErrorMetaHint | null;
  readonly occurredAt?: number | string | Date | null;
}

const KNOWN_CATEGORIES = new Set<string>([
  "cover_open",
  "no_media",
  "media_end",
  "media_mismatch",
  "media_low",
  "paper_jam",
  "cutter_fault",
  "overheat",
  "low_battery",
  "high_voltage",
  "power_supply_error",
  "power_off",
  "offline_unreachable",
  "device_busy",
  "hardware_fault",
  "device_advisory",
  "unknown_state",
  "winder_remove",
  "winder_install",
  "device_canceled",
  "device_wait_action",
  "model_mismatch",
  "high_res_error",
  "print_interrupted",
  "auth_failed",
  "not_logged_in",
  "session_expired",
  "settings_conflict",
  "printer_disabled",
  "data_or_file_invalid",
  "rate_limited",
  "device_rejected",
  "server_internal",
]);

const CODE_CATEGORY_MAP: Readonly<Record<string, NoticeDetailCategory>> = {
  "error_1:0": "no_media",
  "error_1:1": "media_end",
  "error_1:2": "cutter_fault",
  "error_1:3": "low_battery",
  "error_1:4": "device_busy",
  "error_1:5": "power_off",
  "error_1:6": "high_voltage",
  "error_2:0": "media_mismatch",
  "error_2:1": "device_busy",
  "error_2:2": "offline_unreachable",
  "error_2:4": "cover_open",
  "error_2:5": "overheat",
  "error_2:7": "hardware_fault",
  "TW:0": "no_media",
  "TR:144": "media_mismatch",
  "BR:1": "media_mismatch",
  "fbpl_1b:0x01": "cover_open",
  "fbpl_1b:0x02": "paper_jam",
  "fbpl_1b:0x04": "no_media",
  "fbpl_1b:0x08": "no_media",
  "fbpl_1b:0x10": "device_wait_action",
  "fbpl_1b:0x20": "device_busy",
  "fbpl_1b:0x80": "hardware_fault",
  "fbpl_e2:0x60": "cover_open",
  "fbpl_e2:0x41": "no_media",
  "fbpl_e2:0x42": "paper_jam",
  "fbpl_e2:0x44": "no_media",
  "fbpl_e2:0x48": "paper_jam",
  "fbpl_e1:0x41": "overheat",
  "fbpl_e1:0x42": "overheat",
  "fbpl_e1:0x44": "hardware_fault",
  "fbpl_e1:0x48": "cutter_fault",
  "fbpl_e1:0x50": "settings_conflict",
  "fbpl_msg:0x60": "device_wait_action",
  "fbpl_msg:0x4B": "device_wait_action",
  "fbpl_msg:0x4C": "device_wait_action",
  "fbpl_msg:0x45": "hardware_fault",
  "fbpl_warn:0x41": "media_low",
  "fbpl_warn:0x42": "media_low",
  "fbpl_warn:0x44": "device_advisory",
  "fbpl_warn:0x48": "device_busy",
  "fbpl_warn:0x60": "device_advisory",
  "tube:absent": "no_media",
  "tube_ribbon:absent": "no_media",
  "tube_ribbon:depleted": "media_end",
  model_mismatch: "model_mismatch",
  door_open: "cover_open",
  head_open: "cover_open",
  no_media: "no_media",
  out_of_paper: "no_media",
  out_of_ribbon: "no_media",
  jam: "paper_jam",
  eject_jam: "paper_jam",
  paper_jam: "paper_jam",
  bad_cassette: "media_mismatch",
  unsupported_roll: "media_mismatch",
  low_media: "media_low",
  power_off: "power_off",
  sequence_error: "device_busy",
  busy: "device_busy",
  ready_for_cut: "device_wait_action",
  device_error: "hardware_fault",
  status_unknown: "unknown_state",
  stage_unknown: "unknown_state",
};

const EPSON_ER_CATEGORY_MAP: Readonly<Record<number, NoticeDetailCategory>> = {
  1: "cutter_fault",
  6: "no_media",
  21: "overheat",
  32: "device_canceled",
  33: "cover_open",
  34: "low_battery",
  35: "power_off",
  36: "paper_jam",
  48: "paper_jam",
  64: "paper_jam",
  65: "media_end",
  66: "media_end",
  67: "paper_jam",
  68: "overheat",
  69: "settings_conflict",
  80: "cutter_fault",
  81: "cutter_fault",
  82: "cutter_fault",
  83: "cutter_fault",
  84: "cover_open",
  85: "overheat",
  86: "hardware_fault",
  87: "cutter_fault",
  88: "media_mismatch",
  89: "media_mismatch",
  92: "power_off",
  93: "power_supply_error",
  94: "winder_remove",
  95: "winder_install",
  96: "cutter_fault",
};

const MESSAGE_RULES: ReadonlyArray<readonly [RegExp, NoticeDetailCategory]> = [
  [/打印中断|待核对|上次提交未确认|请现场核对|重打会重复|未确认/, "print_interrupted"],
  [/舱盖未关|舱盖打开|舱盖已打开|打印头舱盖未关|复卷机舱盖未关/, "cover_open"],
  [
    /未装标签带|未装标签卷|未装套管碳带|未装 PVC 套管|未装耗材|套管未正确装入|耗材安装异常|无法进纸或无纸|进纸失败或无纸|缺纸|缺碳带|耗材缺失|进纸盒缺失|进纸盒已空/,
    "no_media",
  ],
  [/标签带已用完|标签已用完|套管碳带已用完|耗材已用尽|耗材用尽|碳带不足|已用完/, "media_end"],
  [/切刀故障|半切刀片|全切刀片|半切时切断|半切切断/, "cutter_fault"],
  [/卡纸|出带异常|送带异常|碳带松弛|碳带卡住|定位异常|未检测到黑标/, "paper_jam"],
  [/打印头过热|电机过热|环境温度过高|温度异常|冷却中/, "overheat"],
  [/电源插拔异常|电源适配器断开|电源切换中止/, "power_supply_error"],
  [/电源电压过高|电源适配器不匹配|电源适配器不兼容|USB 供电不支持/, "high_voltage"],
  [/电量不足|电量偏低|电池电量耗尽|电池无法充电|电池状态异常|电压不足/, "low_battery"],
  [/设备已关机|关机中止打印|自动关机中止/, "power_off"],
  [/已装复卷机/, "winder_remove"],
  [/未装复卷机/, "winder_install"],
  [/已在设备上取消/, "device_canceled"],
  [
    /需更换标签带|请更换标签卷|不兼容标签带|无法识别标签卷|未识别标签卷|未识别耗材|未识别带宽|不支持的标签卷|不支持该标签卷|不支持该标签规格|不支持大卷耗材|暂不支持非模切大卷耗材|耗材不支持黑红|耗材不支持黑白|耗材不符|耗材不匹配|耗材或分辨率不符|与所选宽度不符|与耗材不符|与装载不符|带宽不符|大卷带不适用|大卷带识别异常|已装清洁带|已装模板带|所装耗材|当前耗材/,
    "media_mismatch",
  ],
  [/剩余耗材不足|余量低|标签纸将尽|碳带将尽|耗材将尽|纸张或标签将尽/, "media_low"],
  [/实际型号与登记型号|型号不符|型号不匹配|不支持该设备型号/, "model_mismatch"],
  [/高分辨模式错误|不支持当前分辨率/, "high_res_error"],
  [
    /等待操作|请滑动切刀裁切|等待手动裁切|等待裁切|等待剥离标签|等待取走标签|等待取下标签|等待按键|已暂停|出纸盒已满/,
    "device_wait_action",
  ],
  [/代理繁忙|设备被占用|被占用|设备使用中|设备忙碌|缓冲已满|请等待当前操作完成/, "device_busy"],
  [
    /无法连接|响应超时|请求超时|连接中断|通信错误|端口未开启|端口未就绪|代理离线|代理未连接|设备离线|设备脱机|网络错误|网络异常|离线/,
    "offline_unreachable",
  ],
  [/未知状态|设备状态未知/, "unknown_state"],
  [
    /打印头存在坏点|保养逾期|出纸盒将满|未知耗材|^设备告警(?:：请检查设备状态)?$/,
    "device_advisory",
  ],
  [
    /系统错误|硬件故障|风扇故障|复卷机故障|打印头故障|外接选件不兼容|其他故障|需要维修|设备报错|设备告警|设备状态异常|设备未就绪/,
    "hardware_fault",
  ],
  [/设备已停用|已停用或删除|无可用设备|尚未获取设备状态|请先同步/, "printer_disabled"],
  [
    /不支持裁切|禁用半切|磁性带禁切|图片尺寸与设备不符|参数不完整|图像生成错误|内存不足|设置已变化|配置已过期|设置已变更|颜色降级|降级|黑红|无法生成可用设置|文字超出|超出|不适配|分片/,
    "settings_conflict",
  ],
  [/设备拒绝请求|设备返回异常|设备通信失败|写入.*失败/, "device_rejected"],
  [/会话已过期|登录已过期|请重新登录/, "session_expired"],
  [/请登录管理平台|尚未登录|未登录/, "not_logged_in"],
  [
    /访问密钥不正确|访问密钥错误|密码错误|密钥错误|认证失败|凭据错误|无权访问|登录失败|会话校验失败|访问地址与站点配置不符|远程访问请使用加密连接/,
    "auth_failed",
  ],
  [/请求过于频繁|尝试次数过多|登录过于频繁|活跃会话已达上限/, "rate_limited"],
  [
    /文件过大|图片过大|格式不支持|解析失败|导入失败|数据格式无效|不可拖入|不能拖入|无法解码|重名|编码|无法识别|不支持此|对象已锁定/,
    "data_or_file_invalid",
  ],
  [
    /系统内部错误|操作异常中断|操作失败|加载失败|保存失败|同步失败|导出失败|删除失败|预览失败|扫描失败|请求失败|未能完成/,
    "server_internal",
  ],
];

function pad2(n: number): string {
  return String(n).padStart(2, "0");
}

export function formatNoticeTime(value: number | string | Date | null | undefined): string {
  if (value === null || value === undefined || value === "") return "";
  let date: Date | null = null;
  if (value instanceof Date) {
    date = value;
  } else if (typeof value === "number" && Number.isFinite(value) && value > 0) {
    date = new Date(value > 1e11 ? value : value * 1000);
  } else if (typeof value === "string" && value.trim()) {
    const num = Number(value);
    date =
      Number.isFinite(num) && num > 0 ? new Date(num > 1e11 ? num : num * 1000) : new Date(value);
  }
  if (!date || Number.isNaN(date.getTime())) return "";
  return `${date.getFullYear()}-${pad2(date.getMonth() + 1)}-${pad2(date.getDate())} ${pad2(date.getHours())}:${pad2(date.getMinutes())}:${pad2(date.getSeconds())}`;
}

function findMatchingDeviceIssue(
  text: string,
  issues?: readonly NoticeDeviceIssueHint[] | null,
): NoticeDeviceIssueHint | null {
  if (!text || !issues || issues.length === 0) return null;
  for (const item of issues) {
    const label = item.label?.trim();
    if (!label) continue;
    if (text === label || text.includes(`（${label}）`) || text.startsWith(`${label}：`)) {
      return item;
    }
  }
  return null;
}

function matchErrorMeta(
  text: string,
  meta?: NoticeErrorMetaHint | null,
): NoticeErrorMetaHint | null {
  if (!text || !meta) return null;
  return meta.message.trim() === text ? meta : null;
}

export function inferNoticeCategory(
  message: string,
  context?: NoticeDetailContext,
): NoticeDetailCategory | null {
  const text = message.trim();
  const matchedIssue = findMatchingDeviceIssue(text, context?.deviceIssues);
  const matchedMeta = matchErrorMeta(text, context?.errorMeta);
  const explicit = (context?.category ?? matchedMeta?.category ?? matchedIssue?.category)?.trim();
  if (explicit && KNOWN_CATEGORIES.has(explicit)) {
    return explicit as NoticeDetailCategory;
  }
  const code = (context?.code ?? matchedIssue?.code)?.trim();
  if (code) {
    const mapped = CODE_CATEGORY_MAP[code];
    if (mapped) return mapped;
    const erMatch = code.match(/^ER2?:(\d+)$/i);
    if (erMatch) {
      const erCode = Number(erMatch[1]);
      return EPSON_ER_CATEGORY_MAP[erCode] ?? "unknown_state";
    }
    if (/^WA:\d+$/i.test(code)) return "unknown_state";
  }
  if (text) {
    for (const [re, cat] of MESSAGE_RULES) {
      if (re.test(text)) return cat;
    }
  }
  const http = context?.http ?? matchedMeta?.http;
  if (http === 429) return "rate_limited";
  if (http === 401) {
    if (/过期|重新登录|会话/.test(text)) return "session_expired";
    if (/请登录|未登录/.test(text)) return "not_logged_in";
    return "auth_failed";
  }
  if (http === 403) return "auth_failed";
  if (typeof http === "number" && http >= 500) return "server_internal";
  return null;
}

export function resolveNoticeDetail(
  message: string,
  context?: NoticeDetailContext,
  override?: NoticeDetail | null,
): NoticeDetail | null {
  if (override === null) return null;
  const text = message.trim();
  const deviceName = context?.deviceName?.trim() ?? "";
  const rawState = context?.deviceState?.trim() ?? "";
  const deviceState = rawState && rawState !== text ? rawState : "";
  const matchedMeta = matchErrorMeta(text, context?.errorMeta);
  const occurredAtText = formatNoticeTime(context?.occurredAt ?? matchedMeta?.occurredAt);
  const matchedIssue = findMatchingDeviceIssue(text, context?.deviceIssues);
  const backendAction = (context?.action ?? matchedIssue?.action)?.trim() ?? "";

  if (override) {
    return {
      ...override,
      how: override.how || backendAction,
      deviceName: override.deviceName ?? (deviceName || undefined),
      deviceState: override.deviceState ?? (deviceState || undefined),
      occurredAtText: override.occurredAtText ?? (occurredAtText || undefined),
    };
  }

  const category = inferNoticeCategory(text, context);
  if (!category) return null;
  return {
    category,
    what: t(`uNotice.${category}.what`),
    how: backendAction || t(`uNotice.${category}.how`),
    deviceName: deviceName || undefined,
    deviceState: deviceState || undefined,
    occurredAtText: occurredAtText || undefined,
  };
}
