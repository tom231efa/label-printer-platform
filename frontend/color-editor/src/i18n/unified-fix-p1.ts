/**
 * Additional Chinese UI labels for print-dialog wave-3 fixes
 * (P-01, P-04, P-10, UF-02, UF-09, UF-10, UF-15, UF-20, UF-21, UF-24, UF-25, UF-28).
 *
 * Every entry strictly complies with `zh-CN.test.ts` and `tests/ui-wording-guard.test.mjs`:
 * <= 20 rendered characters, no forbidden terms, no exclamation marks, no trailing periods.
 */
export const UNIFIED_FIX_P1_LABELS_ZH_CN: Readonly<Record<string, string>> = {
  // P-01 monochrome conversion controls
  "uPrint.mono.sauvola": "局部阈值",
  "uPrint.mono.bayer": "有序抖动",
  "uPrint.mono.window": "局部窗口",
  "uPrint.mono.adaptiveK": "灵敏度",

  // UF-02 stopped / no-media device state wording
  "uPrint.warn.stopped": "设备停机，请检查",
  "uPrint.warn.noMedia": "未装标签带",

  // P-10 supply remaining & estimated multi-page usage
  "uPrint.supply.remainLength": "余 {length}",
  "uPrint.supply.remainPercent": "余 {percent}%",
  "uPrint.preview.estimatedUsage": "预计耗材 {length}",

  // UF-15 tile dimension validation
  "uPrint.tile.heightExceeds": "单片高超可打印 {max} mm",
  "uPrint.tile.widthTooSmall": "单片宽须不小于 {min} mm",
  "uPrint.tile.widthTooLarge": "单片宽超上限 {max} mm",

  // UF-21 dual color + width conflict & named match-device toast
  "uPrint.dualConflict": "色彩与带宽均不符",
  "uPrint.downgradeOnly": "仅降级色彩",
  "uPrint.preview.dualConflictHint": "色彩与带宽均不符，请匹配设备",
  "uPrint.matchAppliedNamed": "已切至 {name}",

  // UF-24 resume cut modal original printer status alignment
  "uPrint.resume.origRetryable": "可重试",
  "uPrint.resume.origBlocked": "当前不可重试",
  "uPrint.resume.origBlockedReason": "不可重试（{reason}）",

  // UF-25 preview physical print-area annotation
  "uPrint.preview.printAreaMm": "打印区 {width} × {height} mm",
  "uPrint.preview.printAreaIn": "打印区 {width} × {height} in",
  "uPrint.preview.printAreaTipMargin": "总长 {total}（含边距 {margin}）",
  "uPrint.preview.printAreaTipCanvas": "画布 {width} × {height}",
};
