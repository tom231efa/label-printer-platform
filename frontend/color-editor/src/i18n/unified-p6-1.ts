/**
 * Chinese UI labels for P6-1 (UnifiedEditorApp assembly, device/supply popover,
 * save-as modal, tiling modal, unified crop modal, and print slot fallback).
 * Kept concise (<= 20 chars) and compliant with site-wide ui-wording guards.
 */
export const UNIFIED_P6_1_LABELS_ZH_CN: Readonly<Record<string, string>> = {
  // Print quick settings
  "uApp.print.quickSettings": "打印设置",
  "uApp.print.quickSettingsTip": "展开打印快捷设置",

  // Device & supply popover
  "uApp.device.title": "设备与耗材",
  "uApp.device.none": "未选设备",
  "uApp.device.empty": "无可用设备",
  "uApp.device.sync": "同步设备",
  "uApp.device.syncing": "同步中…",
  "uApp.device.manage": "去设备页",
  "uApp.device.matchPaper": "匹配耗材尺寸",
  "uApp.device.paperSynced": "已按耗材更新画布",
  "uApp.device.noSupplySize": "未读到耗材尺寸",
  "uApp.device.supplyLine": "{width} mm · {kind}",
  "uApp.device.supplyWidth": "已装 {width} mm",
  "uApp.device.rollConfirm": "62 mm 卷类型",
  "uApp.device.rollSaved": "卷类型已更新",
  "uApp.device.status.ready": "就绪",
  "uApp.device.status.busy": "忙碌",
  "uApp.device.status.offline": "离线",
  "uApp.device.status.warning": "注意",
  "uApp.device.cap.monochrome": "黑白",
  "uApp.device.cap.bicolor_black_red": "黑红",
  "uApp.device.cap.full_color": "彩色",
  "uApp.device.issueOffline": "设备离线，请先同步",
  "uApp.device.issueBusy": "设备忙碌，提交将排队",
  "uApp.device.issueLowRemain": "耗材余量偏低",
  "uApp.device.issueWidthMismatch": "耗材 {loaded} / 画布 {doc} mm",
  "uApp.device.issueConfirmRoll": "请确认 62 mm 卷类型",

  // Save As modal & notices
  "uApp.saveAs.title": "另存为模板",
  "uApp.saveAs.nameLabel": "模板名称",
  "uApp.saveAs.namePlaceholder": "输入模板名称",
  "uApp.saveAs.confirm": "保存",
  "uApp.saveAs.cancel": "取消",
  "uApp.toast.savedAsUnified": "已存为新统一模板",
  "uApp.toast.legacyMigrated": "已迁移为统一文档",
  "uApp.toast.snippetAdded": "已保存到常用片段",
  "uApp.toast.autoLengthApplied": "已自动适应内容长度",
  "uApp.toast.layoutReset": "已重置面板布局",
  "uApp.toast.jsonExported": "已导出 JSON",
  "uApp.toast.recoveryLoaded": "已载入待恢复标签",
  "uApp.toast.recoveryFailed": "无法读取恢复信息",
  "uApp.notice.sessionExpired": "登录过期，草稿已暂存",
  "uApp.notice.localBackup": "检测到未保存本地草稿",
  "uApp.notice.restoreBackup": "恢复草稿",
  "uApp.notice.discardBackup": "忽略",

  // Tiling modal
  "uApp.tiling.title": "分片设置",
  "uApp.tiling.enabled": "启用分片打印",
  "uApp.tiling.width": "总宽度 (mm)",
  "uApp.tiling.height": "总高度 (mm)",
  "uApp.tiling.overlap": "重叠边 (mm)",
  "uApp.tiling.summary": "{cols} × {rows} 共 {total} 片",
  "uApp.tiling.reset": "恢复默认",
  "uApp.tiling.apply": "确定",

  // Unified crop modal
  "uApp.crop.titleCell": "裁剪单元格图片",
  "uApp.crop.noImage": "无图片可裁剪",
};
