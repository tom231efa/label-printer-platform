// Operator-facing expandable detail strings for error and warning notices (N3).
// Every value obeys site-wide wording rules (<= 20 chars, no technical jargon, no retired terms).
export const UNIFIED_NOTICE_DETAILS_ZH_CN: Readonly<Record<string, string>> = {
  "uNotice.meta.device": "设备：{name}",
  "uNotice.meta.state": "设备状态：{state}",
  "uNotice.meta.time": "时间：{time}",
  "uNotice.dismiss": "关闭",

  "uNotice.cover_open.what": "设备舱盖未关好，当前无法打印",
  "uNotice.cover_open.how": "请关好舱盖确认锁扣到位后重试",

  "uNotice.no_media.what": "设备内未检测到耗材，当前无法打印",
  "uNotice.no_media.how": "请装入适配耗材并关好舱盖后重试",

  "uNotice.media_end.what": "当前装载的耗材已用尽，无法继续打印",
  "uNotice.media_end.how": "请更换新耗材并关好舱盖后同步",

  "uNotice.media_mismatch.what": "所装耗材不适用或与设置不符，已暂停",
  "uNotice.media_mismatch.how": "请更换对应耗材或重新匹配设置",

  "uNotice.media_low.what": "当前耗材余量偏低，长批量任务易中断",
  "uNotice.media_low.how": "请提前备好新耗材，避免中途用尽",

  "uNotice.paper_jam.what": "出带通道受阻或卡纸，设备已暂停",
  "uNotice.paper_jam.how": "请打开舱盖清理卡纸并重装耗材",

  "uNotice.cutter_fault.what": "裁切机构受阻或刀片未装妥，已停机",
  "uNotice.cutter_fault.how": "请断电检查出纸口与刀片后重启",

  "uNotice.overheat.what": "打印头或环境温度过高，已启动保护",
  "uNotice.overheat.how": "请暂停使用并等待设备冷却后再试",

  "uNotice.low_battery.what": "设备电量或供电电压不足，无法稳定打印",
  "uNotice.low_battery.how": "请接通电源适配器或更换电池后重试",

  "uNotice.high_voltage.what": "设备供电电压异常或适配器规格不符",
  "uNotice.high_voltage.how": "请立即断开电源并更换原装电源适配器",

  "uNotice.power_supply_error.what": "打印供电中断或切换，任务已中止",
  "uNotice.power_supply_error.how": "请检查电源连接稳定后再重试",

  "uNotice.power_off.what": "设备当前处于关机状态，无法接收任务",
  "uNotice.power_off.how": "请打开设备电源开关并重新同步",

  "uNotice.offline_unreachable.what": "暂时无法连上目标设备或响应超时",
  "uNotice.offline_unreachable.how": "请检查电源与网络连通后刷新重试",

  "uNotice.device_busy.what": "设备或代理正在处理其他任务，暂时忙碌",
  "uNotice.device_busy.how": "请稍候待当前任务结束后再试",

  "uNotice.hardware_fault.what": "设备报告运行异常，当前已停止打印",
  "uNotice.hardware_fault.how": "请查看机身指示灯并重启设备后同步",

  "uNotice.device_advisory.what": "设备发出提醒，当前仍可继续打印",
  "uNotice.device_advisory.how": "请留意设备状态并适时检查维护",

  "uNotice.unknown_state.what": "设备返回了未识别的状态",
  "uNotice.unknown_state.how": "请检查设备状态并重新同步",

  "uNotice.winder_remove.what": "当前任务不能使用复卷机",
  "uNotice.winder_remove.how": "请取下复卷机并重新同步",

  "uNotice.winder_install.what": "当前任务需要使用复卷机",
  "uNotice.winder_install.how": "请装上复卷机并重新同步",

  "uNotice.device_canceled.what": "本次打印已在设备机身取消",
  "uNotice.device_canceled.how": "如需继续请重新提交打印任务",

  "uNotice.device_wait_action.what": "设备正在等待现场操作，当前已暂停",
  "uNotice.device_wait_action.how": "请在机身完成提示操作后重新同步",

  "uNotice.model_mismatch.what": "实际连上的设备型号与登记记录不符",
  "uNotice.model_mismatch.how": "请核对连接地址或修改设备登记型号",

  "uNotice.high_res_error.what": "当前供电或耗材不支持高分辨率打印",
  "uNotice.high_res_error.how": "请接通交流电源或切换为标准模式",

  "uNotice.print_interrupted.what": "打印中途中断，部分标签印出情况待核对",
  "uNotice.print_interrupted.how": "请核对已印出张数后再决定续打或放弃",

  "uNotice.auth_failed.what": "访问密钥或连接凭据未通过验证",
  "uNotice.auth_failed.how": "请核对密钥或连接密码后重新输入",

  "uNotice.not_logged_in.what": "当前尚未登录管理平台",
  "uNotice.not_logged_in.how": "请先输入访问密钥完成登录",

  "uNotice.session_expired.what": "当前登录状态已失效，未保存内容已保留",
  "uNotice.session_expired.how": "请重新登录后继续当前操作",

  "uNotice.settings_conflict.what": "当前排版或打印设置与设备限制有冲突",
  "uNotice.settings_conflict.how": "请先点匹配耗材或调整尺寸与模式",

  "uNotice.printer_disabled.what": "目标设备尚未启用或缺少最新状态",
  "uNotice.printer_disabled.how": "请先启用设备并同步状态后再试",

  "uNotice.data_or_file_invalid.what": "所选文件或当前操作不符合格式规则",
  "uNotice.data_or_file_invalid.how": "请核对文件格式、大小或对象状态后重试",

  "uNotice.rate_limited.what": "短时间内操作次数过多，已临时限制",
  "uNotice.rate_limited.how": "请等待片刻后再重新提交",

  "uNotice.device_rejected.what": "设备拒绝了本次指令或返回了异常响应",
  "uNotice.device_rejected.how": "请确认设备空闲且设置受支持后重试",

  "uNotice.server_internal.what": "服务暂时未能完成本次请求，数据未损坏",
  "uNotice.server_internal.how": "请刷新状态或稍后重试，持续发生请查日志",
};
