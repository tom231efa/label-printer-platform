/**
 * Adapter registering the 12 original full-colour (8) and black/red (4) templates
 * in the unified v3 built-in catalog via `migrateV2ToV3`, without duplicating layouts.
 */
import { migrateV2ToV3, type UnifiedDocument } from "../../model/index.ts";
import { BICOLOR_TEMPLATES } from "../templates/bicolor.ts";
import { FULL_COLOR_TEMPLATES } from "../templates/full-color.ts";
import type { TemplateDef } from "../types.ts";
import type { UnifiedTemplateCategoryId, UnifiedTemplateMeta } from "./types.ts";

interface ColorTemplateMetaAnnotation {
  readonly category: UnifiedTemplateCategoryId;
  readonly name: string;
  readonly widthMm: number;
  readonly heightMm: number;
  readonly keywords: readonly string[];
}

const COLOR_TEMPLATE_ANNOTATIONS: Readonly<Record<string, ColorTemplateMetaAnnotation>> = {
  "template-cable-tag": {
    category: "cable",
    name: "线缆标",
    widthMm: 40,
    heightMm: 9,
    keywords: ["线缆", "网线", "交换机", "端口", "彩色", "cable"],
  },
  "template-name-tag": {
    category: "office",
    name: "姓名贴",
    widthMm: 50,
    heightMm: 12,
    keywords: ["姓名", "姓名贴", "名牌", "学生", "物品", "花朵"],
  },
  "template-freezer-date": {
    category: "expiry",
    name: "冷冻日期",
    widthMm: 60,
    heightMm: 19,
    keywords: ["冷冻", "保质期", "日期", "食品", "冰箱", "效期"],
  },
  "template-storage-box": {
    category: "home",
    name: "收纳贴",
    widthMm: 70,
    heightMm: 25,
    keywords: ["收纳", "收纳箱", "衣柜", "整理", "储物", "家用"],
  },
  "template-spice-jar": {
    category: "home",
    name: "调料贴",
    widthMm: 40,
    heightMm: 25,
    keywords: ["调料", "厨房", "瓶罐", "开封", "家用", "调味"],
  },
  "template-gift-tag": {
    category: "gift",
    name: "礼物贴",
    widthMm: 50,
    heightMm: 50,
    keywords: ["礼物", "礼赠", "生日", "祝福", "贺卡", "庆祝"],
  },
  "template-price-tag": {
    category: "retail",
    name: "价签",
    widthMm: 60,
    heightMm: 50,
    keywords: ["价签", "价格", "商品", "零售", "门店", "标价"],
  },
  "template-address": {
    category: "shipping",
    name: "地址贴",
    widthMm: 85,
    heightMm: 50,
    keywords: ["地址", "收件人", "快递", "寄递", "邮编", "物流"],
  },
  "template-fragile": {
    category: "safety",
    name: "易碎警示",
    widthMm: 100,
    heightMm: 62,
    keywords: ["易碎", "警示", "小心轻放", "黑红", "双色", "物流"],
  },
  "template-maintenance": {
    category: "safety",
    name: "检修警示",
    widthMm: 100,
    heightMm: 62,
    keywords: ["检修", "警示", "禁止启动", "设备", "黑红", "安全"],
  },
  "template-shelf-location": {
    category: "storage",
    name: "货位标",
    widthMm: 80,
    heightMm: 62,
    keywords: ["货位", "仓库", "货架", "库位", "黑红", "仓储"],
  },
  "template-event-badge": {
    category: "office",
    name: "会议胸牌",
    widthMm: 90,
    heightMm: 62,
    keywords: ["胸牌", "会议", "姓名", "铭牌", "活动", "黑红"],
  },
};

const ALL_COLOR_V2_TEMPLATES: readonly TemplateDef[] = [
  ...FULL_COLOR_TEMPLATES,
  ...BICOLOR_TEMPLATES,
];

const COLOR_V2_INDEX: ReadonlyMap<string, TemplateDef> = new Map(
  ALL_COLOR_V2_TEMPLATES.map((t) => [t.id, t]),
);

function toColorTemplateMeta(def: TemplateDef): UnifiedTemplateMeta {
  const meta = COLOR_TEMPLATE_ANNOTATIONS[def.id];
  if (!meta) {
    throw new Error(`Missing unified catalog metadata for colour template: ${def.id}`);
  }
  return Object.freeze({
    id: def.id,
    source: "color",
    colorMode: def.colorMode,
    category: meta.category,
    labelKey: def.labelKey,
    name: meta.name,
    tapeWidthMm: def.rollWidthMm,
    dieCutSizeMm: null,
    widthMm: meta.widthMm,
    heightMm: meta.heightMm,
    keywords: Object.freeze([...meta.keywords]),
    fields: Object.freeze([]),
    packFile: null,
    mediaKinds: null,
    mediaShape: null,
    minWidthMm: null,
  });
}

export const UNIFIED_COLOR_TEMPLATES: readonly UnifiedTemplateMeta[] = Object.freeze(
  ALL_COLOR_V2_TEMPLATES.map(toColorTemplateMeta),
);

function createDefaultIdFactory(): () => string {
  let seq = 0;
  return () => {
    if (typeof globalThis.crypto?.randomUUID === "function") {
      return globalThis.crypto.randomUUID();
    }
    seq += 1;
    return `tpl_${Date.now().toString(36)}_${String(seq)}`;
  };
}

/**
 * Builds a fresh v3 `UnifiedDocument` for one of the 12 colour/bicolour built-in templates.
 * Returns `null` if `id` is not a colour/bicolour template.
 */
export function buildColorTemplateV3(id: string, newId?: () => string): UnifiedDocument | null {
  const def = COLOR_V2_INDEX.get(id);
  if (!def) return null;
  const v2Doc = def.build(newId ?? createDefaultIdFactory());
  return migrateV2ToV3(v2Doc);
}
