/**
 * Chinese UI labels for the unified color mode switcher,
 * device/supply compatibility indicator, and downgrade confirmation dialog.
 */
export const UNIFIED_P2_4_LABELS_ZH_CN: Readonly<Record<string, string>> = {
  // Color mode switcher & names
  "colorMode.label": "色彩模式",
  "colorMode.monochrome": "黑白",
  "colorMode.bicolor_black_red": "黑红",
  "colorMode.full_color": "彩色",
  "colorMode.tip.monochrome": "黑白模式",
  "colorMode.tip.bicolor_black_red": "黑红模式",
  "colorMode.tip.full_color": "彩色模式",
  "colorMode.exceedsSupply": "超出当前耗材",
  "colorMode.issue.exceedsSupply": "色彩超出当前耗材",

  // Downgrade confirmation dialog
  "colorMode.downgrade.title.monochrome": "切换为黑白模式",
  "colorMode.downgrade.title.bicolor_black_red": "切换为黑红模式",
  "colorMode.downgrade.lead.manual": "当前标签含彩色内容",
  "colorMode.downgrade.lead.device": "所选设备仅支持{mode}",
  "colorMode.downgrade.lead.supply": "当前耗材仅支持{mode}",
  "colorMode.downgrade.lead.print": "目标设备仅支持{mode}",
  "colorMode.downgrade.affectedHeading": "受影响内容",
  "colorMode.downgrade.totalCount": "共 {count} 项",
  "colorMode.downgrade.itemCount": "{count} 项",
  "colorMode.downgrade.optionConvert.monochrome": "保留内容，转为黑白显示",
  "colorMode.downgrade.optionConvert.bicolor_black_red": "保留内容，转为黑红显示",
  "colorMode.downgrade.optionRemove": "删除上述彩色元素，保留其余",
  "colorMode.downgrade.optionCancel.manual": "取消将保持原色彩模式",
  "colorMode.downgrade.optionCancel.device": "取消将保留原色彩，仍切换设备",
  "colorMode.downgrade.optionCancel.supply": "取消将保留原色彩，仍切换耗材",
  "colorMode.downgrade.optionCancel.print": "取消将返回，不修改当前标签",
  "colorMode.downgrade.undoHint": "完成后可一步撤销",
  "colorMode.downgrade.action.convert": "转换",
  "colorMode.downgrade.action.remove": "删除彩色元素",
  "colorMode.downgrade.action.cancel": "取消",
  "colorMode.downgrade.close": "关闭",

  // Downgrade impact categories (all 14 DowngradeImpactCategory keys)
  "colorMode.impact.sticker": "贴纸",
  "colorMode.impact.background_image": "照片背景",
  "colorMode.impact.background_pattern": "纹理背景",
  "colorMode.impact.background_color": "彩色背景",
  "colorMode.impact.page_frame": "页面边框",
  "colorMode.impact.image": "图片",
  "colorMode.impact.text": "彩色文字",
  "colorMode.impact.datetime": "日期时间",
  "colorMode.impact.barcode": "条码",
  "colorMode.impact.shape": "彩色形状",
  "colorMode.impact.line": "彩色直线",
  "colorMode.impact.symbol": "彩色符号",
  "colorMode.impact.frame": "对象边框",
  "colorMode.impact.table": "表格配色",

  // Toasts
  "colorMode.toast.converted": "已转换，可撤销",
  "colorMode.toast.removed": "已删除彩色元素",
};
