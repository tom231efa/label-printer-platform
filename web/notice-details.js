// Operator-friendly detail lookup for expandable error and warning notices.
// Copy stays concise, avoids technical jargon, and follows site-wide terminology.
import { esc } from './editor-model.js';

export const NOTICE_DETAIL_CATALOG = Object.freeze({
  cover_open: {
    what: '设备舱盖未关好，当前无法打印',
    how: '请关好舱盖确认锁扣到位后重试',
  },
  no_media: {
    what: '设备内未检测到耗材，当前无法打印',
    how: '请装入适配耗材并关好舱盖后重试',
  },
  media_end: {
    what: '当前装载的耗材已用尽，无法继续打印',
    how: '请更换新耗材并关好舱盖后同步',
  },
  media_mismatch: {
    what: '所装耗材不适用或与设置不符，已暂停',
    how: '请更换对应耗材或重新匹配设置',
  },
  media_low: {
    what: '当前耗材余量偏低，长批量任务易中断',
    how: '请提前备好新耗材，避免中途用尽',
  },
  paper_jam: {
    what: '出带通道受阻或卡纸，设备已暂停',
    how: '请打开舱盖清理卡纸并重装耗材',
  },
  cutter_fault: {
    what: '裁切机构受阻或刀片未装妥，已停机',
    how: '请断电检查出纸口与刀片后重启',
  },
  overheat: {
    what: '打印头或环境温度过高，已启动保护',
    how: '请暂停使用并等待设备冷却后再试',
  },
  low_battery: {
    what: '设备电量或供电电压不足，无法稳定打印',
    how: '请接通电源适配器或更换电池后重试',
  },
  high_voltage: {
    what: '设备供电电压异常或适配器规格不符',
    how: '请立即断开电源并更换原装电源适配器',
  },
  power_supply_error: {
    what: '打印供电中断或切换，任务已中止',
    how: '请检查电源连接稳定后再重试',
  },
  power_off: {
    what: '设备当前处于关机状态，无法接收任务',
    how: '请打开设备电源开关并重新同步',
  },
  offline_unreachable: {
    what: '暂时无法连上目标设备或响应超时',
    how: '请检查电源与网络连通后刷新重试',
  },
  device_busy: {
    what: '设备或代理正在处理其他任务，暂时忙碌',
    how: '请稍候待当前任务结束后再试',
  },
  hardware_fault: {
    what: '设备报告运行异常，当前已停止打印',
    how: '请查看机身指示灯并重启设备后同步',
  },
  device_advisory: {
    what: '设备发出提醒，当前仍可继续打印',
    how: '请留意设备状态并适时检查维护',
  },
  unknown_state: {
    what: '设备返回了未识别的状态',
    how: '请检查设备状态并重新同步',
  },
  winder_remove: {
    what: '当前任务不能使用复卷机',
    how: '请取下复卷机并重新同步',
  },
  winder_install: {
    what: '当前任务需要使用复卷机',
    how: '请装上复卷机并重新同步',
  },
  device_canceled: {
    what: '本次打印已在设备机身取消',
    how: '如需继续请重新提交打印任务',
  },
  device_wait_action: {
    what: '设备正在等待现场操作，当前已暂停',
    how: '请在机身完成提示操作后重新同步',
  },
  model_mismatch: {
    what: '实际连上的设备型号与登记记录不符',
    how: '请核对连接地址或修改设备登记型号',
  },
  high_res_error: {
    what: '当前供电或耗材不支持高分辨率打印',
    how: '请接通交流电源或切换为标准模式',
  },
  print_interrupted: {
    what: '打印中途中断，部分标签印出情况待核对',
    how: '请核对已印出张数后再决定续打或放弃',
  },
  auth_failed: {
    what: '访问密钥或连接凭据未通过验证',
    how: '请核对密钥或连接密码后重新输入',
  },
  not_logged_in: {
    what: '当前尚未登录管理平台',
    how: '请先输入访问密钥完成登录',
  },
  session_expired: {
    what: '当前登录状态已失效，未保存内容已保留',
    how: '请重新登录后继续当前操作',
  },
  settings_conflict: {
    what: '当前排版或打印设置与设备限制有冲突',
    how: '请先点匹配耗材或调整尺寸与模式',
  },
  printer_disabled: {
    what: '目标设备尚未启用或缺少最新状态',
    how: '请先启用设备并同步状态后再试',
  },
  data_or_file_invalid: {
    what: '所选文件或当前操作不符合格式规则',
    how: '请核对文件格式、大小或对象状态后重试',
  },
  rate_limited: {
    what: '短时间内操作次数过多，已临时限制',
    how: '请等待片刻后再重新提交',
  },
  device_rejected: {
    what: '设备拒绝了本次指令或返回了异常响应',
    how: '请确认设备空闲且设置受支持后重试',
  },
  server_internal: {
    what: '服务暂时未能完成本次请求，数据未损坏',
    how: '请刷新状态或稍后重试，持续发生请查日志',
  },
});

const CODE_CATEGORY_MAP = Object.freeze({
  'error_1:0': 'no_media',
  'error_1:1': 'media_end',
  'error_1:2': 'cutter_fault',
  'error_1:3': 'low_battery',
  'error_1:4': 'device_busy',
  'error_1:5': 'power_off',
  'error_1:6': 'high_voltage',
  'error_2:0': 'media_mismatch',
  'error_2:1': 'device_busy',
  'error_2:2': 'offline_unreachable',
  'error_2:4': 'cover_open',
  'error_2:5': 'overheat',
  'error_2:7': 'hardware_fault',
  'TW:0': 'no_media',
  'TR:144': 'media_mismatch',
  'BR:1': 'media_mismatch',
  'fbpl_1b:0x01': 'cover_open',
  'fbpl_1b:0x02': 'paper_jam',
  'fbpl_1b:0x04': 'no_media',
  'fbpl_1b:0x08': 'no_media',
  'fbpl_1b:0x10': 'device_wait_action',
  'fbpl_1b:0x20': 'device_busy',
  'fbpl_1b:0x80': 'hardware_fault',
  'fbpl_e2:0x60': 'cover_open',
  'fbpl_e2:0x41': 'no_media',
  'fbpl_e2:0x42': 'paper_jam',
  'fbpl_e2:0x44': 'no_media',
  'fbpl_e2:0x48': 'paper_jam',
  'fbpl_e1:0x41': 'overheat',
  'fbpl_e1:0x42': 'overheat',
  'fbpl_e1:0x44': 'hardware_fault',
  'fbpl_e1:0x48': 'cutter_fault',
  'fbpl_e1:0x50': 'settings_conflict',
  'fbpl_msg:0x60': 'device_wait_action',
  'fbpl_msg:0x4B': 'device_wait_action',
  'fbpl_msg:0x4C': 'device_wait_action',
  'fbpl_msg:0x45': 'hardware_fault',
  'fbpl_warn:0x41': 'media_low',
  'fbpl_warn:0x42': 'media_low',
  'fbpl_warn:0x44': 'device_advisory',
  'fbpl_warn:0x48': 'device_busy',
  'fbpl_warn:0x60': 'device_advisory',
  'tube:absent': 'no_media',
  'tube_ribbon:absent': 'no_media',
  'tube_ribbon:depleted': 'media_end',
  model_mismatch: 'model_mismatch',
  door_open: 'cover_open',
  head_open: 'cover_open',
  no_media: 'no_media',
  out_of_paper: 'no_media',
  out_of_ribbon: 'no_media',
  jam: 'paper_jam',
  eject_jam: 'paper_jam',
  paper_jam: 'paper_jam',
  bad_cassette: 'media_mismatch',
  unsupported_roll: 'media_mismatch',
  low_media: 'media_low',
  power_off: 'power_off',
  sequence_error: 'device_busy',
  busy: 'device_busy',
  ready_for_cut: 'device_wait_action',
  device_error: 'hardware_fault',
  status_unknown: 'unknown_state',
  stage_unknown: 'unknown_state',
});

// Regex matchers aligned with unified terminology across backend and both frontends.
const MESSAGE_RULES = [
  [/打印中断|待核对|上次提交未确认|请现场核对|重打会重复|未确认/, 'print_interrupted'],
  [/舱盖未关|舱盖打开|舱盖已打开|打印头舱盖未关|复卷机舱盖未关/, 'cover_open'],
  [/未装标签带|未装标签卷|未装套管碳带|未装 PVC 套管|未装耗材|套管未正确装入|耗材安装异常|无法进纸或无纸|进纸失败或无纸|缺纸|缺碳带|耗材缺失|进纸盒缺失|进纸盒已空/, 'no_media'],
  [/标签带已用完|标签已用完|套管碳带已用完|耗材已用尽|耗材用尽|碳带不足|已用完/, 'media_end'],
  [/切刀故障|半切刀片|全切刀片|半切时切断|半切切断/, 'cutter_fault'],
  [/卡纸|出带异常|送带异常|碳带松弛|碳带卡住|定位异常|未检测到黑标/, 'paper_jam'],
  [/打印头过热|电机过热|环境温度过高|温度异常|冷却中/, 'overheat'],
  [/电源插拔异常|电源适配器断开|电源切换中止/, 'power_supply_error'],
  [/电源电压过高|电源适配器不匹配|电源适配器不兼容|USB 供电不支持/, 'high_voltage'],
  [/电量不足|电量偏低|电池电量耗尽|电池无法充电|电池状态异常|电压不足/, 'low_battery'],
  [/设备已关机|关机中止打印|自动关机中止/, 'power_off'],
  [/已装复卷机/, 'winder_remove'],
  [/未装复卷机/, 'winder_install'],
  [/已在设备上取消/, 'device_canceled'],
  [/需更换标签带|请更换标签卷|不兼容标签带|无法识别标签卷|未识别标签卷|未识别耗材|未识别带宽|不支持的标签卷|不支持该标签卷|不支持该标签规格|不支持大卷耗材|暂不支持非模切大卷耗材|耗材不支持黑红|耗材不支持黑白|耗材不符|耗材不匹配|耗材或分辨率不符|与所选宽度不符|与耗材不符|与装载不符|带宽不符|大卷带不适用|大卷带识别异常|已装清洁带|已装模板带|所装耗材|当前耗材/, 'media_mismatch'],
  [/剩余耗材不足|余量低|标签纸将尽|碳带将尽|耗材将尽|纸张或标签将尽/, 'media_low'],
  [/实际型号与登记型号|型号不符|型号不匹配|不支持该设备型号/, 'model_mismatch'],
  [/高分辨模式错误|不支持当前分辨率/, 'high_res_error'],
  [/等待操作|请滑动切刀裁切|等待手动裁切|等待裁切|等待剥离标签|等待取走标签|等待取下标签|等待按键|已暂停|出纸盒已满/, 'device_wait_action'],
  [/代理繁忙|设备被占用|被占用|设备使用中|设备忙碌|缓冲已满|请等待当前操作完成/, 'device_busy'],
  [/无法连接|响应超时|请求超时|连接中断|通信错误|端口未开启|端口未就绪|代理离线|代理未连接|设备离线|设备脱机|网络错误|网络异常|离线/, 'offline_unreachable'],
  [/未知状态|设备状态未知/, 'unknown_state'],
  [/打印头存在坏点|保养逾期|出纸盒将满|未知耗材|^设备告警(?:：请检查设备状态)?$/, 'device_advisory'],
  [/系统错误|硬件故障|风扇故障|复卷机故障|打印头故障|外接选件不兼容|其他故障|需要维修|设备报错|设备告警|设备状态异常|设备未就绪/, 'hardware_fault'],
  [/设备已停用|已停用或删除|无可用设备|尚未获取设备状态|请先同步/, 'printer_disabled'],
  [/不支持裁切|禁用半切|磁性带禁切|图片尺寸与设备不符|参数不完整|图像生成错误|内存不足|设置已变化|配置已过期|设置已变更|颜色降级|降级|黑红|无法生成可用设置|文字超出|超出|不适配|分片/, 'settings_conflict'],
  [/设备拒绝请求|设备返回异常|设备通信失败|写入.*失败/, 'device_rejected'],
  [/会话已过期|登录已过期|请重新登录/, 'session_expired'],
  [/请登录管理平台|尚未登录|未登录/, 'not_logged_in'],
  [/访问密钥不正确|访问密钥错误|密码错误|密钥错误|认证失败|凭据错误|无权访问|登录失败|会话校验失败|访问地址与站点配置不符|远程访问请使用加密连接/, 'auth_failed'],
  [/请求过于频繁|尝试次数过多|登录过于频繁|活跃会话已达上限/, 'rate_limited'],
  [/文件过大|图片过大|格式不支持|解析失败|导入失败|数据格式无效|不可拖入|不能拖入|无法解码|重名|编码|无法识别|不支持此|对象已锁定/, 'data_or_file_invalid'],
  [/系统内部错误|操作异常中断|操作失败|加载失败|保存失败|同步失败|导出失败|删除失败|预览失败|扫描失败|请求失败|未能完成/, 'server_internal'],
];

function pad2(n) {
  return String(n).padStart(2, '0');
}

/** Formats a unix timestamp (seconds or ms) or Date into local YYYY-MM-DD HH:mm:ss. */
export function formatNoticeTime(value) {
  if (value === null || value === undefined || value === '') return '';
  let date = null;
  if (value instanceof Date) {
    date = value;
  } else if (typeof value === 'number' && Number.isFinite(value) && value > 0) {
    date = new Date(value > 1e11 ? value : value * 1000);
  } else if (typeof value === 'string' && value.trim()) {
    const num = Number(value);
    if (Number.isFinite(num) && num > 0) {
      date = new Date(num > 1e11 ? num : num * 1000);
    } else {
      date = new Date(value);
    }
  }
  if (!date || Number.isNaN(date.getTime())) return '';
  return `${date.getFullYear()}-${pad2(date.getMonth() + 1)}-${pad2(date.getDate())} ${pad2(date.getHours())}:${pad2(date.getMinutes())}:${pad2(date.getSeconds())}`;
}

const EPSON_ER_CATEGORY_MAP = Object.freeze({
  1: 'cutter_fault',
  6: 'no_media',
  21: 'overheat',
  32: 'device_canceled',
  33: 'cover_open',
  34: 'low_battery',
  35: 'power_off',
  36: 'paper_jam',
  48: 'paper_jam',
  64: 'paper_jam',
  65: 'media_end',
  66: 'media_end',
  67: 'paper_jam',
  68: 'overheat',
  69: 'settings_conflict',
  80: 'cutter_fault',
  81: 'cutter_fault',
  82: 'cutter_fault',
  83: 'cutter_fault',
  84: 'cover_open',
  85: 'overheat',
  86: 'hardware_fault',
  87: 'cutter_fault',
  88: 'media_mismatch',
  89: 'media_mismatch',
  92: 'power_off',
  93: 'power_supply_error',
  94: 'winder_remove',
  95: 'winder_install',
  96: 'cutter_fault',
});

/** Infers a stable notice detail category from explicit metadata, status code, text, or HTTP status. */
export function inferNoticeCategory({ message = '', category = '', code = '', http = null } = {}) {
  if (category && Object.hasOwn(NOTICE_DETAIL_CATALOG, category)) return category;
  if (code) {
    const key = String(code).trim();
    if (Object.hasOwn(CODE_CATEGORY_MAP, key)) return CODE_CATEGORY_MAP[key];
    const erMatch = key.match(/^ER2?:(\d+)$/i);
    if (erMatch) {
      const erCode = Number(erMatch[1]);
      return Object.hasOwn(EPSON_ER_CATEGORY_MAP, erCode) ? EPSON_ER_CATEGORY_MAP[erCode] : 'unknown_state';
    }
    if (/^WA:\d+$/i.test(key)) return 'unknown_state';
  }
  const text = String(message ?? '').trim();
  if (text) {
    for (const [re, cat] of MESSAGE_RULES) {
      if (re.test(text)) return cat;
    }
  }
  if (http === 429) return 'rate_limited';
  if (http === 401) {
    if (/过期|重新登录|会话/.test(text)) return 'session_expired';
    if (/请登录|未登录/.test(text)) return 'not_logged_in';
    return 'auth_failed';
  }
  if (http === 403) return 'auth_failed';
  if (typeof http === 'number' && http >= 500) return 'server_internal';
  return null;
}

/**
 * Resolves expandable operator detail for an error or warning message.
 * Returns `null` when the message has no additional helpful explanation so the UI stays non-clickable.
 */
export function resolveNoticeDetail(message, options = {}) {
  if (options && options.detail === null) return null;
  const text = String(message ?? '').trim();
  const deviceName = String(options?.deviceName ?? '').trim();
  const rawState = String(options?.deviceState ?? '').trim();
  const deviceState = rawState && rawState !== text ? rawState : '';
  const occurredAtText = formatNoticeTime(options?.occurredAt);
  const backendAction = String(options?.action ?? '').trim();

  if (options?.detail && typeof options.detail === 'object' && options.detail.what) {
    return {
      category: options.detail.category || options.category || '',
      what: String(options.detail.what),
      how: String(options.detail.how || backendAction || ''),
      deviceName: String(options.detail.deviceName ?? deviceName).trim(),
      deviceState: String(options.detail.deviceState ?? deviceState).trim(),
      occurredAtText: options.detail.occurredAtText || occurredAtText,
    };
  }

  const category = inferNoticeCategory({
    message: text,
    category: options?.category,
    code: options?.code,
    http: options?.http,
  });
  if (!category) return null;
  const entry = NOTICE_DETAIL_CATALOG[category];
  if (!entry) return null;
  return {
    category,
    what: entry.what,
    how: backendAction || entry.how,
    deviceName,
    deviceState,
    occurredAtText,
  };
}

/** Renders the expandable detail body HTML (used by issues popover and job list rows). */
export function renderNoticeDetailHtml(detail) {
  if (!detail) return '';
  const meta = [];
  if (detail.deviceName) meta.push(`<span>设备：${esc(detail.deviceName)}</span>`);
  if (detail.deviceState) meta.push(`<span>设备状态：${esc(detail.deviceState)}</span>`);
  if (detail.occurredAtText) meta.push(`<span>时间：${esc(detail.occurredAtText)}</span>`);
  const metaHtml = meta.length ? `<div class="notice-detail-meta">${meta.join('')}</div>` : '';
  return `<p class="notice-detail-what">${esc(detail.what)}</p>${detail.how ? `<p class="notice-detail-how">${esc(detail.how)}</p>` : ''}${metaHtml}`;
}

/** Builds a DOM node for an expandable detail panel without touching innerHTML on untrusted text. */
export function createNoticeDetailElement(detail, detailId = '') {
  const box = document.createElement('div');
  box.className = 'notice-detail';
  if (detailId) box.id = detailId;
  box.hidden = true;
  const what = document.createElement('p');
  what.className = 'notice-detail-what';
  what.textContent = detail.what;
  box.append(what);
  if (detail.how) {
    const how = document.createElement('p');
    how.className = 'notice-detail-how';
    how.textContent = detail.how;
    box.append(how);
  }
  const metaItems = [];
  if (detail.deviceName) metaItems.push(`设备：${detail.deviceName}`);
  if (detail.deviceState) metaItems.push(`设备状态：${detail.deviceState}`);
  if (detail.occurredAtText) metaItems.push(`时间：${detail.occurredAtText}`);
  if (metaItems.length) {
    const meta = document.createElement('div');
    meta.className = 'notice-detail-meta';
    for (const item of metaItems) {
      const span = document.createElement('span');
      span.textContent = item;
      meta.append(span);
    }
    box.append(meta);
  }
  return box;
}
