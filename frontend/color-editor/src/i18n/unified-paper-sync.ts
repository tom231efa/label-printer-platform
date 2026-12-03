/**
 * Concise Chinese UI labels for unified editor device/supply paper synchronization,
 * page inspector limits, and status bar readouts.
 * Strictly obeys site-wide wording rules (<= 20 chars, no forbidden terms,
 * no exclamation marks, no trailing Chinese periods).
 */
export const UNIFIED_PAPER_SYNC_LABELS_ZH_CN: Readonly<Record<string, string>> = {
  "uPaper.tapeVsPrintable": "耗材 {tape} · 可打印高 {printable}",
  "uPaper.printableHeight": "可打印高 {printable}",
  "uPaper.labelSize": "标签 {width} × {height}",
  "uPaper.mismatchCross": "画布 {doc} / 可打印 {target}",
  "uPaper.mismatchSize": "画布 {doc} / 耗材 {target}",
  "uPaper.matchAction": "匹配",
  "uPaper.matchTip": "按当前耗材更新画布",
  "uPaper.fixedLengthHint": "定长耗材，长度固定",
  "uPaper.uprightHint": "当前设备固定横向尺寸",
  "uPaper.marginFixed": "当前耗材边距固定",
  "uPaper.marginRange": "范围 {min} ~ {max}",
  "uPaper.issueCrossMismatch": "可打印 {target} / 画布 {doc} mm",
  "uPaper.issueSizeMismatch": "耗材 {target} / 画布 {doc} mm",
  "uPaper.pixelTip": "输出 {width} × {height} px",
  "uPaper.marginSummaryTip": "当前实际边距",
  "uPaper.lengthAutoShort": "自动",
  "uPaper.lengthFixedShort": "定长",
};
