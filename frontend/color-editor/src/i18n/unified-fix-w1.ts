/**
 * Chinese UI labels added in wave-3 wiring fixes (UF-17, P-09, P-18, P-20).
 */
export const UNIFIED_FIX_W1_LABELS_ZH_CN: Readonly<Record<string, string>> = {
  // UF-17: library/import downgrade context messaging
  "colorMode.downgrade.lead.template": "当前设备仅支持{mode}",
  "colorMode.downgrade.lead.draft": "当前设备仅支持{mode}",
  "colorMode.downgrade.lead.import": "当前设备仅支持{mode}",
  "colorMode.downgrade.optionCancel.library": "取消将保留原色彩，可稍后换机或降级",

  // P-09 / P-17 / P-18: auto-length, bleed guard, reset aspect
  "uRibbon.page.fitContentLength": "适合内容",
  "uRibbon.page.fitContentLengthTip": "按内容调整标签长度",
  "uRibbon.page.bleedUnsupported50": "当前宽卷不支持出血",
  "uApp.error.fixedLengthNoAutoLength": "定长耗材不支持自动长度",
  "uApp.error.autoLengthNoObjects": "请先添加可见对象",
  "uApp.error.autoLengthOutOfRange": "内容长度超出设备范围",
  "uApp.toast.aspectReset": "已恢复原始比例",
  "uApp.toast.aspectAlreadyOriginal": "当前已是原始比例",
};
