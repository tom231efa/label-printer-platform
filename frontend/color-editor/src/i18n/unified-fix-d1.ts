/**
 * Concise zh-CN labels for Wave 3 device status semantics, single-device sync,
 * and supply remain readouts (UF-02, UF-10, P-10).
 */
export const UNIFIED_FIX_D1_LABELS_ZH_CN: Readonly<Record<string, string>> = {
  "uApp.device.status.stopped": "停机",
  "uApp.device.status.agentBusy": "代理繁忙",
  "uApp.device.status.unknown": "未知",
  "uApp.device.issueStopped": "设备停机，请检查后重试",
  "uApp.device.issueStoppedReason": "停机：{reason}",
  "uApp.device.issueAgentBusy": "代理繁忙，请稍候",
  "uApp.device.issueUnknown": "状态未知，请先同步",
  "uApp.device.syncDone": "已同步设备状态",
  "uApp.device.syncFailed": "设备同步失败",
};
