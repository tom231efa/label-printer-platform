/**
 * Concise Chinese labels for final-review fix package B:
 * - Swap-media hints for device-supported layout styles
 * - Axis-accurate locked size tooltips and empty-label pre-print error
 *
 * Every value obeys site-wide wording rules (<= 20 rendered chars, no forbidden
 * terms, no exclamation marks, no trailing Chinese periods).
 */
export const UNIFIED_FR_B_LABELS_ZH_CN: Readonly<Record<string, string>> = {
  "uLayout.compat.needContinuous": "需换连续耗材",
  "uLayout.compat.needRegular": "需换常规耗材",
  "uInsp.page.fixedCrossHeightHint": "高度随耗材固定",
  "uRibbon.page.fixedCrossHeightTip": "高度随耗材固定",
  "uRibbon.page.autoLengthTip": "自动长度已开启",
  "uPrint.err.emptyLabel": "标签没有内容",
  "uPrint.err.contentClippedBlank": "内容全部超出可打印区",
  "uPrint.err.tileBlank": "第 {tile} 块分片没有可打印内容",
  "issues.doc.objectFullyClipped": "部分对象已完全超出可打印区",
  "issues.doc.objectPartiallyClipped": "部分对象超出可打印区",
};
