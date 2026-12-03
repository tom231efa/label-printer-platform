/**
 * Chinese UI labels for special-shape print dialog, preview, export options,
 * ribbon fixed-size guards, and status bar info severity (F2).
 */
export const UNIFIED_FIX_S2_LABELS_ZH_CN: Readonly<Record<string, string>> = {
  // QL2 special-shape optgroup (S-23)
  "uPrint.ql2.specialShape": "专用异形标签",

  // Export PNG shape presentation options (S-08)
  "uExport.option.shapeLabel": "外形",
  "uExport.option.shapeNone": "原始矩形",
  "uExport.option.shapeNoneTip": "默认矩形整图导出",
  "uExport.option.shapeClip": "按外形裁切",
  "uExport.option.shapeClipTip": "按标签轮廓透明裁切",
  "uExport.option.shapeOutline": "绘出外廓",
  "uExport.option.shapeOutlineTip": "保留整图并画出轮廓",

  // Ribbon PageTab fixed-size & orientation constraints
  "uRibbon.page.width": "宽",
  "uRibbon.page.height": "高",
  "uRibbon.page.fixedSizeTip": "当前耗材尺寸固定",
  "uRibbon.page.fixedCrossTip": "宽度随耗材固定",
  "uRibbon.page.fixedLengthTip": "定长耗材不可自动调长",
  "uRibbon.page.uprightNoRotateTip": "当前机型不可切换方向",

  // Status bar info severity label
  "issues.severity.info": "提示",
};
