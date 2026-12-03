import type { StoreErrorCode } from "../store/index.ts";
import { ASSET_LABELS_ZH_CN, STICKER_SLOT_LABELS_ZH_CN } from "./asset-labels.ts";
import { STORE_ERROR_MESSAGES_ZH_CN } from "./error-messages.ts";
import { UNIFIED_ENTRY_LABELS_ZH_CN } from "./unified-entry.ts";
import { UNIFIED_FIX_D1_LABELS_ZH_CN } from "./unified-fix-d1.ts";
import { UNIFIED_FIX_E1_LABELS_ZH_CN } from "./unified-fix-e1.ts";
import { UNIFIED_FIX_F1_LABELS_ZH_CN } from "./unified-fix-f1.ts";
import { UNIFIED_FIX_F2_LABELS_ZH_CN } from "./unified-fix-f2.ts";
import { UNIFIED_FIX_I1_LABELS_ZH_CN } from "./unified-fix-i1.ts";
import { UNIFIED_FIX_L1_LABELS_ZH_CN } from "./unified-fix-l1.ts";
import { UNIFIED_FIX_O1_LABELS_ZH_CN } from "./unified-fix-o1.ts";
import { UNIFIED_FIX_P1_LABELS_ZH_CN } from "./unified-fix-p1.ts";
import { UNIFIED_FIX_R1_LABELS_ZH_CN } from "./unified-fix-r1.ts";
import { UNIFIED_FIX_S1_LABELS_ZH_CN } from "./unified-fix-s1.ts";
import { UNIFIED_FIX_S2_LABELS_ZH_CN } from "./unified-fix-s2.ts";
import { UNIFIED_FIX_S3_LABELS_ZH_CN } from "./unified-fix-s3.ts";
import { UNIFIED_FIX_V1_LABELS_ZH_CN } from "./unified-fix-v1.ts";
import { UNIFIED_FIX_V2_LABELS_ZH_CN } from "./unified-fix-v2.ts";
import { UNIFIED_FIX_V3_LABELS_ZH_CN } from "./unified-fix-v3.ts";
import { UNIFIED_FIX_W1_LABELS_ZH_CN } from "./unified-fix-w1.ts";
import { UNIFIED_FR_B_LABELS_ZH_CN } from "./unified-fr-b.ts";
import { UNIFIED_NOTICE_DETAILS_ZH_CN } from "./unified-notice-details.ts";
import { UNIFIED_P2_2_ZH_CN } from "./unified-p2-2.ts";
import { UNIFIED_P2_3_LABELS_ZH_CN } from "./unified-p2-3.ts";
import { UNIFIED_P2_4_LABELS_ZH_CN } from "./unified-p2-4.ts";
import { UNIFIED_P2_5_LABELS_ZH_CN } from "./unified-p2-5.ts";
import { UNIFIED_P3_1_LABELS_ZH_CN } from "./unified-p3-1.ts";
import { UNIFIED_P3_2_LABELS_ZH_CN } from "./unified-p3-2.ts";
import { UNIFIED_P3_3_LABELS_ZH_CN } from "./unified-p3-3.ts";
import { UNIFIED_P3_4_LABELS_ZH_CN } from "./unified-p3-4.ts";
import { UNIFIED_P3_5_LABELS_ZH_CN } from "./unified-p3-5.ts";
import { UNIFIED_P4_1_LABELS_ZH_CN } from "./unified-p4-1.ts";
import { UNIFIED_P4_2_LABELS_ZH_CN } from "./unified-p4-2.ts";
import { UNIFIED_P4_3_LABELS_ZH_CN } from "./unified-p4-3.ts";
import { UNIFIED_P4_4_LABELS_ZH_CN } from "./unified-p4-4.ts";
import { UNIFIED_P5_1_LABELS_ZH_CN } from "./unified-p5-1.ts";
import { UNIFIED_P5_2_LABELS_ZH_CN } from "./unified-p5-2.ts";
import { UNIFIED_P6_1_LABELS_ZH_CN } from "./unified-p6-1.ts";
import { UNIFIED_PAPER_SYNC_LABELS_ZH_CN } from "./unified-paper-sync.ts";
import { UNIFIED_POLISH_LABELS_ZH_CN } from "./unified-polish.ts";
import { UNIFIED_PRECUT_LABELS_ZH_CN } from "./unified-precut.ts";
import { UNIFIED_SS_F4_LABELS_ZH_CN } from "./unified-ss-f4.ts";
import { UNIFIED_SS_F5_LABELS_ZH_CN } from "./unified-ss-f5.ts";
import { UNIFIED_SS_F6_LABELS_ZH_CN } from "./unified-ss-f6.ts";
import { UNIFIED_USER_DEFAULTS_LABELS_ZH_CN } from "./unified-user-defaults.ts";

export const UI_LABELS_ZH_CN: Readonly<Record<string, string>> = {
  ...UNIFIED_P2_4_LABELS_ZH_CN,
  // Shell & status bar
  "shell.untitled": "未命名标签",
  "shell.mode.fullColor": "彩色",
  "shell.mode.bicolor": "黑红",
  "shell.state.paused": "暂停自动保存",
  "shell.status.size": "{width} × {length} mm",
  "shell.dismiss": "关闭",

  // Ribbon actions & tooltips
  "ribbon.undo": "撤销",
  "ribbon.redo": "重做",
  "ribbon.duplicate": "创建副本",
  "ribbon.delete": "删除",
  "ribbon.selectAll": "全选",
  "ribbon.align.left": "左对齐",
  "ribbon.align.centerX": "水平居中",
  "ribbon.align.right": "右对齐",
  "ribbon.align.top": "顶对齐",
  "ribbon.align.centerY": "垂直居中",
  "ribbon.align.bottom": "底对齐",
  "ribbon.distribute.horizontal": "水平分布",
  "ribbon.distribute.vertical": "垂直分布",
  "ribbon.order.front": "置于顶层",
  "ribbon.order.forward": "上移一层",
  "ribbon.order.backward": "下移一层",
  "ribbon.order.back": "置于底层",
  "ribbon.uploadFailed": "图片上传失败",
  "ribbon.actionFailed": "操作未能完成",

  // Shared background & layer labels
  "sidebar.background.clear": "删除背景图",
  "sidebar.background.patternPrimary": "图案色",
  "sidebar.background.patternSecondary": "底色",
  "sidebar.background.patternScale": "缩放",
  "sidebar.background.patternRotation": "角度",
  "sidebar.layers.lock": "锁定",
  "sidebar.layers.unlock": "解锁",

  // Object default names
  "object.type.text": "文字",
  "object.type.image": "图片",
  "object.type.shape": "形状",
  "object.type.line": "直线",
  "object.type.sticker": "贴纸",

  // Inspector - document & frame
  "inspector.document.autoLength": "自动长度",
  "inspector.document.orientation": "方向",
  "inspector.document.horizontal": "横向",
  "inspector.document.vertical": "纵向",
  "inspector.document.margin.none": "无",
  "inspector.document.margin.small": "小",
  "inspector.document.margin.medium": "中",
  "inspector.document.margin.large": "大",
  "inspector.document.margin.custom": "自定义",
  "inspector.frame.primary": "主色",
  "inspector.frame.secondary": "辅色",
  "inspector.frame.weight": "线宽",
  "inspector.frame.inset": "内边距",
  "inspector.frame.remove": "删除边框",

  // Inspector - multi selection
  "inspector.multi.align": "对齐与分布",
  "inspector.multi.transform": "变换与操作",

  // Inspector - common transform
  "inspector.common.lockedNotice": "对象已锁定",
  "inspector.common.unlock": "解锁",
  "inspector.common.positionSize": "位置与尺寸",
  "inspector.common.x": "X",
  "inspector.common.y": "Y",
  "inspector.common.width": "宽",
  "inspector.common.height": "高",
  "inspector.common.rotation": "旋转",
  "inspector.common.rotateLeft": "左旋 90°",
  "inspector.common.rotateRight": "右旋 90°",
  "inspector.common.flip": "翻转",
  "inspector.common.flipX": "水平翻转",
  "inspector.common.flipY": "垂直翻转",
  "inspector.common.opacity": "不透明度",

  // Inspector - text
  "inspector.text.content": "内容",
  "inspector.text.contentPlaceholder": "输入文字",
  "inspector.text.font": "字体",
  "inspector.text.font.sans": "系统无衬线",
  "inspector.text.font.yahei": "黑体",
  "inspector.text.font.song": "宋体",
  "inspector.text.font.kai": "楷体",
  "inspector.text.font.serif": "系统衬线",
  "inspector.text.font.mono": "等宽字体",
  "inspector.text.size": "字号",
  "inspector.text.lineHeight": "行高",
  "inspector.text.letterSpacing": "字距",
  "inspector.text.style": "样式",
  "inspector.text.bold": "粗体",
  "inspector.text.italic": "斜体",
  "inspector.text.underline": "下划线",
  "inspector.text.vertical": "竖排",
  "inspector.text.align": "对齐",
  "inspector.text.color": "文字颜色",
  "inspector.text.deco": "文字装饰",
  "inspector.text.deco.none": "无效果",
  "inspector.text.deco.outline": "描边",
  "inspector.text.deco.shadow": "阴影",
  "inspector.text.deco.shadow_outline": "描边与阴影",
  "inspector.text.strokeColor": "描边颜色",
  "inspector.text.strokeWidth": "描边宽度",
  "inspector.text.shadowColor": "阴影颜色",
  "inspector.text.shadowBlur": "柔化",
  "inspector.text.shadowOffsetX": "水平偏移",
  "inspector.text.shadowOffsetY": "垂直偏移",

  // Inspector - image
  "inspector.image.crop": "裁剪图片",
  "inspector.image.resetCrop": "重置裁剪",
  "inspector.image.replace": "更换图片",
  "inspector.image.fit": "适配方式",
  "inspector.image.fit.cover": "铺满",
  "inspector.image.fit.contain": "完整",
  "inspector.image.fit.stretch": "拉伸",
  "inspector.image.fitRatio": "原图比例",
  "inspector.image.fitSafe": "适应边距",
  "inspector.image.fitCanvas": "铺满画布",
  "inspector.image.trim": "形状蒙版",
  "inspector.image.trim.rectangle": "矩形",
  "inspector.image.trim.ellipse": "椭圆",
  "inspector.image.trim.heart": "心形",
  "inspector.image.trim.star": "星形",
  "inspector.image.trim.explosion": "爆炸",
  "inspector.image.trim.scalloped": "扇贝",
  "inspector.image.trim.zigzagged": "锯齿",
  "inspector.image.trim.banner": "横幅",
  "inspector.image.filter": "滤镜",
  "inspector.image.filter.none": "原图",
  "inspector.image.filter.mono": "黑白",
  "inspector.image.filter.fade": "褪色",
  "inspector.image.filter.vivid": "鲜明",
  "inspector.image.filter.warm_red": "暖红",
  "inspector.image.filter.cool_blue": "冷蓝",
  "inspector.image.brightness": "亮度",
  "inspector.image.contrast": "对比度",
  "inspector.image.saturation": "饱和度",
  "inspector.image.resetFilter": "重置滤镜",
  "inspector.image.bicolorMode": "黑红处理",
  "inspector.image.bicolorMode.threshold": "清晰边界",
  "inspector.image.bicolorMode.dither": "照片抖动",

  // Inspector - shape & line
  "inspector.shape.fill": "填充",
  "inspector.shape.noFill": "无填充",
  "inspector.shape.stroke": "描边",
  "inspector.shape.strokeWidth": "线宽",
  "inspector.line.color": "颜色",

  // Inspector - sticker
  "inspector.sticker.title": "贴纸属性",
  "inspector.sticker.colors": "贴纸配色",
  "inspector.sticker.resetPalette": "重置配色",

  // Color picker
  "color.black": "黑色",
  "color.red": "红色",
  "color.white": "白色",
  "color.hex": "色值",
  "color.pick": "选择颜色",

  // Crop modal
  "crop.title": "裁剪图片",
  "crop.aspect": "比例",
  "crop.aspect.current": "当前",
  "crop.aspect.original": "原图",
  "crop.aspect.square": "1:1",
  "crop.aspect.4_3": "4:3",
  "crop.aspect.16_9": "16:9",
  "crop.zoom": "缩放",
  "crop.reset": "重置",
  "crop.cancel": "取消",
  "crop.confirm": "确定",
  "crop.loading": "正在加载图片…",
  "crop.loadFailed": "图片加载失败",

  // Host services & notifications
  "host.error.assetEmpty": "图片不能为空",
  "host.error.assetTooLarge": "图片过大，请压缩后重试",
  "host.error.assetIdInvalid": "图片无效",
  "host.error.templateIdInvalid": "模板无效",
  "host.error.draftIdInvalid": "草稿无效",
  "host.error.draftTooLarge": "草稿过大",
  "host.error.draftConflict": "草稿已在别处修改",
  "host.error.draftSavingBusy": "正在保存草稿",
  "host.error.draftRestoreInvalid": "草稿无法恢复",
  "host.error.templateRestoreInvalid": "模板无法打开",
  "host.error.documentInvalid": "文档内容无效",
  "host.error.sessionExpired": "登录已过期",
  "host.error.printerRequired": "请选择设备",
  "host.error.requestFailed": "操作失败",
  "host.toast.templateSaved": "模板已保存",
  "host.toast.templateDeleted": "模板已删除",
  "host.toast.draftSaved": "草稿已保存",
  "host.toast.draftRestored": "草稿已恢复",
  "host.toast.draftDeleted": "草稿已删除",
  "host.toast.localBackupRestored": "已恢复未保存草稿",
  "host.toast.newDocument": "已新建标签",
  "host.toast.imageUploaded": "已插入图片",

  // Print controls & device status
  "print.remain": "约余 {percent}%",
  "print.remainLength": "余 {length}",
  "print.rollConfirm.bicolor": "黑红卷",
  "print.rollConfirm.mono": "黑白卷",
  "print.modeLabel": "模式",
  "print.mode.vivid": "鲜艳",
  "print.mode.color": "标准",
  "print.mode.standard": "标准",
  "print.mode.high_quality": "高品质",
  "print.mode.high_resolution": "高分辨率",
  "print.mode.fast": "高速",
  "print.mode.medium": "中速",
  "print.mode.slow": "低速",
  "print.brightnessLabel": "亮度",
  "print.colorBalanceRed": "红色",
  "print.colorBalanceGreen": "绿色",
  "print.colorBalanceBlue": "蓝色",
  "print.resetColor": "重置",
  "print.cutModeLabel": "切刀",
  "print.cut.full": "全切",
  "print.cut.fullBicolor": "全切",
  "print.cut.half": "半切",
  "print.cut.none": "不切割",
  ...UNIFIED_P2_3_LABELS_ZH_CN,
  ...UNIFIED_P3_5_LABELS_ZH_CN,
  ...UNIFIED_P3_3_LABELS_ZH_CN,
  ...UNIFIED_P3_1_LABELS_ZH_CN,
  ...UNIFIED_P3_2_LABELS_ZH_CN,
  ...UNIFIED_P3_4_LABELS_ZH_CN,
  ...UNIFIED_P4_2_LABELS_ZH_CN,
  ...UNIFIED_P4_1_LABELS_ZH_CN,
  ...UNIFIED_P4_3_LABELS_ZH_CN,
  ...UNIFIED_P4_4_LABELS_ZH_CN,
  ...UNIFIED_P5_1_LABELS_ZH_CN,
  ...UNIFIED_P5_2_LABELS_ZH_CN,
  ...UNIFIED_P6_1_LABELS_ZH_CN,
  ...UNIFIED_PAPER_SYNC_LABELS_ZH_CN,
  ...UNIFIED_ENTRY_LABELS_ZH_CN,
  ...UNIFIED_POLISH_LABELS_ZH_CN,
  ...UNIFIED_FIX_V1_LABELS_ZH_CN,
  ...UNIFIED_FIX_V2_LABELS_ZH_CN,
  ...UNIFIED_FIX_V3_LABELS_ZH_CN,
  ...UNIFIED_FIX_F1_LABELS_ZH_CN,
  ...UNIFIED_FIX_I1_LABELS_ZH_CN,
  ...UNIFIED_FIX_F2_LABELS_ZH_CN,
  ...UNIFIED_FIX_E1_LABELS_ZH_CN,
  ...UNIFIED_FIX_O1_LABELS_ZH_CN,
  ...UNIFIED_FIX_D1_LABELS_ZH_CN,
  ...UNIFIED_FIX_P1_LABELS_ZH_CN,
  ...UNIFIED_FIX_W1_LABELS_ZH_CN,
  ...UNIFIED_FIX_S1_LABELS_ZH_CN,
  ...UNIFIED_FIX_S2_LABELS_ZH_CN,
  ...UNIFIED_FIX_S3_LABELS_ZH_CN,
  ...UNIFIED_FIX_R1_LABELS_ZH_CN,
  ...UNIFIED_FIX_L1_LABELS_ZH_CN,
  ...UNIFIED_SS_F4_LABELS_ZH_CN,
  ...UNIFIED_USER_DEFAULTS_LABELS_ZH_CN,
  ...UNIFIED_SS_F5_LABELS_ZH_CN,
  ...UNIFIED_SS_F6_LABELS_ZH_CN,
  ...UNIFIED_FR_B_LABELS_ZH_CN,
  ...UNIFIED_PRECUT_LABELS_ZH_CN,
  ...UNIFIED_NOTICE_DETAILS_ZH_CN,
};

export const ZH_CN: Readonly<Record<string, string>> = {
  ...UI_LABELS_ZH_CN,
  ...ASSET_LABELS_ZH_CN,
  ...UNIFIED_P2_5_LABELS_ZH_CN,
  ...UNIFIED_P2_2_ZH_CN,
};

export function t(key: string, params?: Readonly<Record<string, string | number>>): string {
  let text = ZH_CN[key] ?? key;
  if (params) {
    for (const [paramKey, value] of Object.entries(params)) {
      text = text.replaceAll(`{${paramKey}}`, String(value));
    }
  }
  return text;
}

export function translateStoreError(code: StoreErrorCode): string {
  return STORE_ERROR_MESSAGES_ZH_CN[code] ?? UI_LABELS_ZH_CN["ribbon.actionFailed"] ?? code;
}

export function translateStickerSlot(slot: string): string {
  return STICKER_SLOT_LABELS_ZH_CN[slot] ?? slot;
}
