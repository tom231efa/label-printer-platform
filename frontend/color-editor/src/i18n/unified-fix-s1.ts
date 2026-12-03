/**
 * Chinese UI labels for special-shape canvas guides, shape overflow & supply checks,
 * fixed cross-axis size locking, and VC-500W manual cut lines (F1).
 */
export const UNIFIED_FIX_S1_LABELS_ZH_CN: Readonly<Record<string, string>> = {
  // Canvas special-shape guide labels
  "canvas.shape.noPrint": "禁打区",
  "canvas.shape.cutout": "镂空区",
  "canvas.shape.rfidInlay": "芯片区",
  "canvas.shape.expiringOverlay": "显色区",
  "canvas.shape.clasp": "扣位区",
  "canvas.shape.sensorMark": "感应区",
  "canvas.shape.laminateZone": "透明覆膜区",
  "canvas.shape.nonPrintTail": "非打印尾",
  "canvas.shape.foldLine": "折线",
  "canvas.shape.perforation": "穿孔线",
  "canvas.shape.invertBack": "背面 180°",
  "canvas.shape.tab": "标签页",
  "canvas.shape.cutLine": "剪裁线",

  // Status bar shape overflow & special-supply hints (<= 15 chars)
  "issues.doc.shapeOutlineOverflow": "对象超出标签轮廓",
  "issues.doc.centerHoleOverflow": "对象压在中心孔上",
  "issues.doc.keepoutMaskOverflow": "对象落入禁打区域",
  "issues.doc.keepoutWarnOverlap": "对象遮挡特殊功能区",
  "issues.doc.laminateZoneOverflow": "对象落入透明覆膜区",
  "issues.doc.foldLineCross": "对象跨过折痕线",
  "issues.doc.multiColumnGapOverflow": "对象落入列间隙",
  "issues.doc.pageFrameOutlineOverflow": "页面边框超出标签轮廓",
  "issues.doc.pageFrameNoFeasibleContour": "可用区域不足，未显示边框",
  "issues.doc.pageFrameShapeUnsupported": "当前边框不支持圆或椭圆",
  "issues.doc.pageFrameCenterHoleOverflow": "页面边框压在中心孔上",
  "issues.doc.pageFrameKeepoutOverflow": "页面边框落入禁打区域",
  "issues.doc.pageFrameLaminateOverflow": "页面边框落入透明覆膜区",
  "issues.doc.pageFrameGapOverflow": "页面边框落入列间隙",
  "issues.doc.cutLineEdgeInset": "剪裁线距边缘过近",
  "issues.supply.manualCut": "此耗材需剪刀裁切",
  "issues.supply.mirrorTransfer": "转印耗材需开启镜像",
  "uApp.device.issueRegisteredWidthMismatch": "装载与登记带宽不符",

  // Page inspector size locking & manual cut lines (S-14, S-15)
  "uInsp.page.fixedCrossHint": "宽度随耗材固定",
  "uInsp.page.fixedSizeHint": "当前耗材尺寸固定",
  "uInsp.page.cutLines": "手动剪裁线",
  "uInsp.page.cutLineClear": "清除剪裁线",
  "uInsp.page.cutLine.rectangle": "矩形",
  "uInsp.page.cutLine.rounded_rectangle": "圆角矩形",
  "uInsp.page.cutLine.circle": "圆形",
  "uInsp.page.cutLine.triangle": "三角形",
  "uInsp.page.cutLine.hexagon": "六边形",
  "uInsp.page.cutLine.star": "星形",
  "uInsp.page.cutLine.line": "直线",
};
