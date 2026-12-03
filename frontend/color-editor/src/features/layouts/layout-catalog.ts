import type { ActiveDatasetSnapshot } from "../../host/unified-host-types.ts";
import { t } from "../../i18n/index.ts";
import type { MarginContextLike } from "../../shared-mono/editor-model.ts";
import {
  DEFAULT_LAYOUT_COMPAT,
  isStyleSupportedByDevice,
  refineLayoutMediaContext,
  resolveLayoutDeviceMedia,
  styleMediaCompatibility,
} from "./layout-media-compat.ts";
import type {
  LayoutGalleryTab,
  LayoutMediaContext,
  LayoutStyleSpec,
  LayoutStyleVendor,
  LayoutWizardCategory,
} from "./layout-types.ts";
import { SPECIAL_SHAPE_LAYOUT_STYLES } from "./special-shape-specs.ts";

export {
  type DeviceSupportedMediaInfo,
  extractMediaContext,
  isStyleSupportedByDevice,
  preferredSpecialtyStyleIds,
  prioritizeStylesForLoadedMedia,
  refineLayoutMediaContext,
  resolveDeviceSupportedMedia,
  resolveLayoutDeviceMedia,
  styleMediaCompatibility,
} from "./layout-media-compat.ts";

export const MIX_LENGTH_MAX_LINES = 50;
export const MIX_LENGTH_COLUMN = "内容";
export const DEFAULT_MIX_LINES = "标签 A\n中等长度标签 B\n较长的组合长度标签 C";

const DEFAULT_COMPAT = DEFAULT_LAYOUT_COMPAT;

/**
 * Offline fallback catalog of 30 label styles (`general` + 21 professional + 8 special-shape styles).
 * Kept 1-to-1 aligned with backend `src/label_types/catalog.rs`; online sessions use backend data verbatim.
 */
export const BUILTIN_LAYOUT_STYLES: readonly LayoutStyleSpec[] = Object.freeze([
  {
    id: "general",
    name: "通用连续标签",
    category: "常用",
    description: "任意长度的文字、图片和条码标签",
    width_mm: 50,
    height_mm: 18,
    layout: "standard",
    origin: "both",
    official: {
      brother: { name: "新建标签", name_en: "New Label" },
      epson: { name: "横写", name_en: "Horizontal Text" },
    },
    compatibility: DEFAULT_COMPAT.general,
  },
  {
    id: "vertical_text",
    name: "竖写标签",
    category: "常用",
    description: "纵向排布的连续标签",
    width_mm: 50,
    height_mm: 18,
    layout: "standard",
    origin: "epson",
    official: { epson: { name: "竖写", name_en: "Vertical Text" } },
    compatibility: DEFAULT_COMPAT.vertical_text,
  },
  {
    id: "mix_length",
    name: "组合长度",
    category: "常用",
    description: "批量创建不同长度的纯文字标签",
    width_mm: 50,
    height_mm: 18,
    layout: "standard",
    origin: "epson",
    official: { epson: { name: "组合长度", name_en: "Mix-Length" } },
    compatibility: DEFAULT_COMPAT.mix_length,
  },
  {
    id: "ribbon_repeat",
    name: "重复文本",
    category: "常用",
    description: "按间隔平铺重复文本，适合缎带",
    width_mm: 150,
    height_mm: 12,
    layout: "ribbon",
    origin: "epson",
    official: { epson: { name: "重复文本打印", name_en: "Repeat Text Print" } },
    compatibility: DEFAULT_COMPAT.ribbon_repeat,
  },
  {
    id: "import_horizontal",
    name: "数据导入（横向）",
    category: "常用",
    description: "横向标签，应用后打开数据导入",
    width_mm: 50,
    height_mm: 18,
    layout: "standard",
    origin: "epson",
    official: { epson: { name: "拖曳（横写）", name_en: "Import (Horizontal Text)" } },
    compatibility: DEFAULT_COMPAT.import_horizontal,
  },
  {
    id: "import_vertical",
    name: "数据导入（纵向）",
    category: "常用",
    description: "纵向标签，应用后打开数据导入",
    width_mm: 50,
    height_mm: 18,
    layout: "standard",
    origin: "epson",
    official: { epson: { name: "拖曳（竖写）", name_en: "Import (Vertical Text)" } },
    compatibility: DEFAULT_COMPAT.import_vertical,
  },
  {
    id: "asset",
    name: "资产标签",
    category: "常用",
    description: "结构化物品管理，支持绑定字段",
    width_mm: 65,
    height_mm: 24,
    layout: "standard",
    origin: "epson",
    official: { epson: { name: "物品管理", name_en: "Equipment Management" } },
    compatibility: DEFAULT_COMPAT.asset,
  },
  {
    id: "die_cut",
    name: "模切 / 预切标签",
    category: "常用",
    description: "固定宽高的单张标签",
    width_mm: 50,
    height_mm: 30,
    layout: "die_cut",
    origin: "platform",
    requires: "需使用对应尺寸的模切 / 预切耗材",
    compatibility: DEFAULT_COMPAT.die_cut,
  },
  {
    id: "address",
    name: "地址标签",
    category: "常用",
    description: "地址与收件信息多行排版",
    width_mm: 90,
    height_mm: 36,
    layout: "standard",
    origin: "platform",
    compatibility: DEFAULT_COMPAT.address,
  },
  {
    id: "barcode",
    name: "条码标签",
    category: "常用",
    description: "机器可读编码与人眼可读文字",
    width_mm: 60,
    height_mm: 30,
    layout: "standard",
    origin: "platform",
    compatibility: DEFAULT_COMPAT.barcode,
  },
  {
    id: "cable_wrap",
    name: "线缆缠绕",
    category: "线缆",
    description: "按线径计算长度，支持重复排布",
    width_mm: 50,
    height_mm: 24,
    layout: "wrap",
    origin: "both",
    official: {
      brother: { name: "电缆缠绕标签", name_en: "Cable Wrap" },
      epson: { name: "包布", name_en: "Wrap" },
    },
    compatibility: DEFAULT_COMPAT.cable_wrap,
  },
  {
    id: "cable_flag",
    name: "电缆旗帜",
    category: "线缆",
    description: "两侧标识中间绕线，支持双面倒置",
    width_mm: 80,
    height_mm: 18,
    layout: "flag",
    origin: "both",
    official: {
      brother: { name: "电缆标记", name_en: "Cable Flag" },
      epson: { name: "标志旗", name_en: "Flag" },
    },
    compatibility: DEFAULT_COMPAT.cable_flag,
  },
  {
    id: "diecut_flag",
    name: "模切旗帜",
    category: "线缆",
    description: "水平对折，带绕线尾",
    width_mm: 44.87,
    height_mm: 17.92,
    layout: "flag",
    origin: "brother",
    official: { brother: { name: "模切旗帜标签", name_en: "Die-cut Flag" } },
    requires: "需使用模切旗帜耗材",
    compatibility: DEFAULT_COMPAT.diecut_flag,
  },
  {
    id: "self_laminating",
    name: "自覆膜线缆",
    category: "线缆",
    description: "保留透明覆膜区，自动适配打印区",
    width_mm: 53.9,
    height_mm: 24,
    layout: "self_laminating",
    origin: "both",
    official: {
      brother: { name: "自覆膜标签", name_en: "Self-Laminating" },
      epson: { name: "线缆", name_en: "Self-Lam" },
    },
    requires: "需使用自覆膜线缆专用耗材",
    compatibility: DEFAULT_COMPAT.self_laminating,
  },
  {
    id: "heat_shrink",
    name: "热缩管",
    category: "线缆",
    description: "热缩管标识，支持管径预设",
    width_mm: 40,
    height_mm: 18,
    layout: "heat_shrink",
    origin: "both",
    official: {
      brother: { name: "热缩管", name_en: "Heat Shrink Tube" },
      epson: { name: "热缩管", name_en: "Heat Shrink Tube" },
    },
    requires: "需使用热缩管专用耗材",
    compatibility: DEFAULT_COMPAT.heat_shrink,
  },
  {
    id: "pvc_tube",
    name: "PVC 套管",
    category: "线缆",
    description: "PVC 套管标识与管径预设",
    width_mm: 40,
    height_mm: 12,
    layout: "heat_shrink",
    origin: "brother",
    official: { brother: { name: "PVC套管", name_en: "PVC Tube" } },
    requires: "需使用 PVC 套管耗材",
    compatibility: DEFAULT_COMPAT.pvc_tube,
  },
  {
    id: "faceplate",
    name: "面板标识",
    category: "电气",
    description: "面板分格标识，支持分隔样式",
    width_mm: 48,
    height_mm: 12,
    layout: "panel",
    origin: "both",
    official: {
      brother: { name: "面板", name_en: "Faceplate" },
      epson: { name: "面板", name_en: "Faceplate" },
    },
    compatibility: DEFAULT_COMPAT.faceplate,
  },
  {
    id: "patch_panel",
    name: "配线架",
    category: "电气",
    description: "按端口节距分格，支持倍率反序",
    width_mm: 120,
    height_mm: 18,
    layout: "panel",
    origin: "both",
    official: {
      brother: { name: "配线架", name_en: "Patch Panel" },
      epson: { name: "接插板", name_en: "Patch Panel" },
    },
    compatibility: DEFAULT_COMPAT.patch_panel,
  },
  {
    id: "punchdown_block",
    name: "配线块",
    category: "电气",
    description: "打孔块分线对与双排编号",
    width_mm: 100,
    height_mm: 18,
    layout: "panel",
    origin: "both",
    official: {
      brother: { name: "信息模块", name_en: "Punch-Down Block" },
      epson: { name: "打孔区域", name_en: "Punch Block" },
    },
    compatibility: DEFAULT_COMPAT.punchdown_block,
  },
  {
    id: "block_66",
    name: "66 型配线块",
    category: "电气",
    description: "单排分格打线块，支持文字方向",
    width_mm: 100,
    height_mm: 12,
    layout: "panel",
    origin: "epson",
    official: { epson: { name: "区域-66", name_en: "Block-66" } },
    compatibility: DEFAULT_COMPAT.block_66,
  },
  {
    id: "terminal_block",
    name: "端子排",
    category: "电气",
    description: "按端子节距分格，支持分隔倍率",
    width_mm: 100,
    height_mm: 12,
    layout: "terminal",
    origin: "brother",
    official: { brother: { name: "端子块", name_en: "Terminal Block" } },
    compatibility: DEFAULT_COMPAT.terminal_block,
  },
  {
    id: "breaker_box",
    name: "断路器面板",
    category: "电气",
    description: "回路开关分区，支持多倍宽模块",
    width_mm: 100,
    height_mm: 24,
    layout: "panel",
    origin: "brother",
    official: { brother: { name: "断路器盒", name_en: "Breaker Box" } },
    compatibility: DEFAULT_COMPAT.breaker_box,
  },
  ...SPECIAL_SHAPE_LAYOUT_STYLES,
]);

const BROTHER_ADAPTERS: ReadonlySet<string> = new Set([
  "brother_raster",
  "brother_ql",
  "brother_ql2",
  "brother_tdrj",
  "brother_fbpl",
  "brother_vc500w",
]);

/**
 * Resolves the active layout style catalog: uses the backend `/api/label-types` catalog
 * verbatim when online (deduped by id), falling back to `BUILTIN_LAYOUT_STYLES` only offline.
 */
export function mergeLayoutStyleCatalog(
  remoteStyles?: readonly LayoutStyleSpec[] | null,
): readonly LayoutStyleSpec[] {
  if (!remoteStyles || remoteStyles.length === 0) return BUILTIN_LAYOUT_STYLES;
  const seen = new Set<string>();
  const resolved: LayoutStyleSpec[] = [];
  for (const style of remoteStyles) {
    if (!style?.id || seen.has(style.id)) continue;
    seen.add(style.id);
    resolved.push(style);
  }
  return resolved.length > 0 ? resolved : BUILTIN_LAYOUT_STYLES;
}

export function vendorForAdapter(adapter?: string | null): LayoutStyleVendor | null {
  if (adapter && BROTHER_ADAPTERS.has(adapter)) return "brother";
  if (adapter === "epson_labelworks") return "epson";
  return null;
}

export function styleDisplayName(style: LayoutStyleSpec | null | undefined, adapter = ""): string {
  if (!style) return "";
  const vendor = vendorForAdapter(adapter);
  return (vendor && style.official?.[vendor]?.name) || style.name || "";
}

export function styleVendorBadge(style: LayoutStyleSpec | null | undefined, adapter = ""): string {
  if (!style) return "";
  const vendor = vendorForAdapter(adapter);
  if (style.origin === "brother" && vendor !== "brother") return "Brother";
  if (style.origin === "epson" && vendor !== "epson") return "Epson";
  return "";
}

export function filterStylesForAdapter(
  styles: readonly LayoutStyleSpec[],
  adapter = "",
  { showAll = false }: { readonly showAll?: boolean } = {},
): LayoutStyleSpec[] {
  const vendor = vendorForAdapter(adapter);
  if (!vendor || showAll) return [...styles];
  return styles.filter((style) => {
    const origin = style.origin || "platform";
    return origin === "both" || origin === "platform" || origin === vendor;
  });
}

export function hasHiddenVendorStyles(styles: readonly LayoutStyleSpec[], adapter = ""): boolean {
  const vendor = vendorForAdapter(adapter);
  if (!vendor) return false;
  return styles.some((style) => {
    const origin = style.origin || "platform";
    return origin !== "both" && origin !== "platform" && origin !== vendor;
  });
}

export interface LayoutDeviceFilterInput {
  readonly adapter?: string | null;
  readonly marginContext?: MarginContextLike | null;
  readonly mediaContext?: LayoutMediaContext | null;
  readonly showAllVendors?: boolean;
}

/**
 * Filters layout styles by vendor origin and physical device media capabilities.
 * Styles impossible for the active device are excluded even when `showAllVendors` is enabled.
 */
export function filterStylesForDevice(
  styles: readonly LayoutStyleSpec[],
  options: LayoutDeviceFilterInput = {},
): LayoutStyleSpec[] {
  const adapter = options.adapter || options.mediaContext?.adapter || "";
  const byVendor = filterStylesForAdapter(styles, adapter, {
    showAll: Boolean(options.showAllVendors),
  });
  const deviceInfo = resolveLayoutDeviceMedia({
    adapter,
    marginContext: options.marginContext,
    mediaContext: options.mediaContext,
  });
  if (!deviceInfo) return byVendor;
  return byVendor.filter((style) => isStyleSupportedByDevice(style, deviceInfo));
}

/** Returns true when enabling `showAllVendors` would reveal at least one device-supported style. */
export function hasHiddenVendorStylesForDevice(
  styles: readonly LayoutStyleSpec[],
  options: Omit<LayoutDeviceFilterInput, "showAllVendors"> = {},
): boolean {
  const adapter = options.adapter || options.mediaContext?.adapter || "";
  const vendor = vendorForAdapter(adapter);
  if (!vendor) return false;
  const deviceInfo = resolveLayoutDeviceMedia({
    adapter,
    marginContext: options.marginContext,
    mediaContext: options.mediaContext,
  });
  return styles.some((style) => {
    const origin = style.origin || "platform";
    const hiddenByVendor = origin !== "both" && origin !== "platform" && origin !== vendor;
    return hiddenByVendor && isStyleSupportedByDevice(style, deviceInfo);
  });
}

const SHORTCUT_CATEGORY_ORDER: readonly Exclude<LayoutWizardCategory, "all">[] = Object.freeze([
  "cable_wrap",
  "flag",
  "heat_shrink",
  "patch_panel",
  "faceplate",
  "ribbon_repeat",
]);

/** Maps a Ribbon shortcut category (`onOpenLayoutWizard(category?)`) to gallery tab & target styles. */
export function resolveInitialCategoryTarget(category?: LayoutWizardCategory): {
  readonly tab: LayoutGalleryTab;
  readonly preferredStyleId: string | null;
  readonly preferredStyleIds: readonly string[];
} {
  switch (category) {
    case "cable_wrap":
      return { tab: "cable", preferredStyleId: "cable_wrap", preferredStyleIds: ["cable_wrap"] };
    case "flag":
      return {
        tab: "cable",
        preferredStyleId: "cable_flag",
        preferredStyleIds: ["cable_flag", "diecut_flag"],
      };
    case "heat_shrink":
      return {
        tab: "cable",
        preferredStyleId: "heat_shrink",
        preferredStyleIds: ["heat_shrink", "pvc_tube"],
      };
    case "patch_panel":
      return {
        tab: "electrical",
        preferredStyleId: "patch_panel",
        preferredStyleIds: ["patch_panel"],
      };
    case "faceplate":
      return {
        tab: "electrical",
        preferredStyleId: "faceplate",
        preferredStyleIds: ["faceplate"],
      };
    case "ribbon_repeat":
      return {
        tab: "common",
        preferredStyleId: "ribbon_repeat",
        preferredStyleIds: ["ribbon_repeat"],
      };
    default:
      return { tab: "all", preferredStyleId: null, preferredStyleIds: [] };
  }
}

/**
 * Resolves which Ribbon quick-menu layout categories should be displayed for the active device
 * and loaded media. Returns `undefined` when no device is bound so the full menu is shown.
 */
export function resolveAvailableLayoutCategories(params: {
  readonly styles?: readonly LayoutStyleSpec[] | null;
  readonly adapter?: string | null;
  readonly marginContext?: MarginContextLike | null;
  readonly mediaContext?: LayoutMediaContext | null;
}): readonly LayoutWizardCategory[] | undefined {
  const resolvedMedia = refineLayoutMediaContext(params.mediaContext, params.marginContext);
  const adapter = params.adapter || resolvedMedia?.adapter || "";
  const deviceInfo = resolveLayoutDeviceMedia({
    adapter,
    marginContext: params.marginContext,
    mediaContext: resolvedMedia,
  });
  if (!deviceInfo && !resolvedMedia) return undefined;

  const catalog = mergeLayoutStyleCatalog(params.styles);
  const supported = filterStylesForDevice(catalog, {
    adapter,
    marginContext: params.marginContext,
    mediaContext: resolvedMedia,
    showAllVendors: false,
  });

  const categories: LayoutWizardCategory[] = ["all"];
  for (const cat of SHORTCUT_CATEGORY_ORDER) {
    const targetIds = resolveInitialCategoryTarget(cat).preferredStyleIds;
    const candidates = supported.filter((style) => targetIds.includes(style.id));
    if (candidates.length === 0) continue;
    if (
      resolvedMedia &&
      !candidates.some((style) => styleMediaCompatibility(style, resolvedMedia).compatible)
    ) {
      continue;
    }
    categories.push(cat);
  }
  return categories;
}

export function styleGalleryTab(style: LayoutStyleSpec): Exclude<LayoutGalleryTab, "all"> {
  if (style.category === "线缆") return "cable";
  if (style.category === "电气") return "electrical";
  if (style.category === "异形") return "special";
  return "common";
}

export function filterStylesByGalleryTab(
  styles: readonly LayoutStyleSpec[],
  tab: LayoutGalleryTab,
): LayoutStyleSpec[] {
  if (tab === "all") return [...styles];
  return styles.filter((s) => styleGalleryTab(s) === tab);
}

export function groupStylesByCategory(
  styles: readonly LayoutStyleSpec[],
): [string, LayoutStyleSpec[]][] {
  const groups = new Map<string, LayoutStyleSpec[]>();
  for (const style of styles) {
    const cat = style.category || t("uLayout.group.other");
    const bucket = groups.get(cat);
    if (bucket) bucket.push(style);
    else groups.set(cat, [style]);
  }
  return [...groups.entries()];
}

export function styleTooltip(style: LayoutStyleSpec | null | undefined, adapter = ""): string {
  return styleDisplayName(style, adapter);
}

export function parseMixLengthLines(rawText: string): string[] {
  const lines = String(rawText ?? "")
    .split(/\r?\n/)
    .map((line) => line.trim())
    .filter((line) => line.length > 0);
  if (lines.length === 0) throw new Error(t("uLayout.err.mixEmpty"));
  if (lines.length > MIX_LENGTH_MAX_LINES) {
    throw new Error(t("uLayout.err.mixLimit"));
  }
  return lines;
}

export function buildMixLengthDataset(lines: readonly string[]): ActiveDatasetSnapshot {
  return {
    id: null,
    revision: null,
    name: "组合长度",
    data: {
      columns: [MIX_LENGTH_COLUMN],
      rows: lines.map((value) => [String(value)]),
      marked: lines.map(() => false),
      joint_fields: [],
    },
  };
}
