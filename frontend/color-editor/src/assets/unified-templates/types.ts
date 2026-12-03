/**
 * Shared types and category definitions for the unified 47-template built-in catalog
 * (35 monochrome JSON templates loaded on demand + 12 colour/bicolour templates).
 */
import type { MonoImageSettings, UnifiedColorMode, UnifiedDocument } from "../../model/index.ts";

/**
 * Fetches a static text asset served by the backend (for example `"/templates-asset.json"`
 * or `"/assets/<version>/templates-asset.json"`). Injected by `host/` so `assets/` stays
 * free of direct network calls.
 */
export type StaticAssetTextFetcher = (assetPath: string) => Promise<string>;

/** Resolves a backend static asset file name against an optional versioned base path. */
export function resolveStaticAssetPath(fileName: string, basePath = ""): string {
  const cleanFile = fileName.replace(/^\/+/, "");
  const cleanBase = basePath.trim().replace(/\/+$/, "");
  if (!cleanBase || cleanBase === "/") return `/${cleanFile}`;
  return `${cleanBase}/${cleanFile}`;
}

export const MONO_TEMPLATE_CATEGORY_IDS = [
  "asset",
  "cable",
  "storage",
  "archive",
  "office",
  "safety",
  "expiry",
  "home",
] as const;

export type MonoTemplateCategoryId = (typeof MONO_TEMPLATE_CATEGORY_IDS)[number];

export const UNIFIED_TEMPLATE_CATEGORY_IDS = [
  ...MONO_TEMPLATE_CATEGORY_IDS,
  "gift",
  "retail",
  "shipping",
] as const;

export type UnifiedTemplateCategoryId = (typeof UNIFIED_TEMPLATE_CATEGORY_IDS)[number];

export interface UnifiedTemplateCategoryMeta {
  readonly id: UnifiedTemplateCategoryId;
  readonly labelKey: string;
  readonly name: string;
  readonly icon: string;
}

export const UNIFIED_TEMPLATE_CATEGORIES: readonly UnifiedTemplateCategoryMeta[] = Object.freeze([
  { id: "asset", labelKey: "assets.templateCategory.asset", name: "资产", icon: "label" },
  { id: "cable", labelKey: "assets.templateCategory.cable", name: "线缆", icon: "link" },
  { id: "storage", labelKey: "assets.templateCategory.storage", name: "仓储", icon: "table" },
  { id: "archive", labelKey: "assets.templateCategory.archive", name: "档案", icon: "folder" },
  { id: "office", labelKey: "assets.templateCategory.office", name: "铭牌", icon: "document" },
  { id: "safety", labelKey: "assets.templateCategory.safety", name: "警示", icon: "warning" },
  { id: "expiry", labelKey: "assets.templateCategory.expiry", name: "效期", icon: "calendar" },
  { id: "home", labelKey: "assets.templateCategory.home", name: "收纳", icon: "home" },
  { id: "gift", labelKey: "assets.templateCategory.gift", name: "礼赠", icon: "sparkle" },
  { id: "retail", labelKey: "assets.templateCategory.retail", name: "零售", icon: "tag" },
  { id: "shipping", labelKey: "assets.templateCategory.shipping", name: "寄递", icon: "mail" },
]);

/** Width group constant representing die-cut templates without a continuous tape width. */
export const DIE_CUT_GROUP = "die" as const;
export type TemplateWidthGroup = number | typeof DIE_CUT_GROUP;

/** Standard tape widths covered by monochrome continuous-tape templates (mm). */
export const UNIFIED_MONO_TAPE_WIDTHS = Object.freeze([6, 9, 12, 18, 24, 36] as const);

/** Standard roll widths covered by full-colour and black/red templates (mm). */
export const UNIFIED_COLOR_ROLL_WIDTHS = Object.freeze([9, 12, 19, 25, 50, 62] as const);

export type UnifiedTemplateSource = "mono" | "color";

export const UNIFIED_TEMPLATE_MEDIA_KINDS = [
  "tape",
  "fabric",
  "flexible",
  "ribbon",
  "self_laminating",
  "tube",
  "flag",
  "folder",
  "die_cut",
  "die_cut_round",
  "die_cut_oval",
  "cd_dvd",
  "wristband",
  "price_tag",
  "glasses",
  "self_expiring",
] as const;

export type UnifiedTemplateMediaKind = (typeof UNIFIED_TEMPLATE_MEDIA_KINDS)[number];

export interface UnifiedTemplateMeta {
  readonly id: string;
  readonly source: UnifiedTemplateSource;
  readonly colorMode: UnifiedColorMode;
  readonly category: UnifiedTemplateCategoryId;
  /** Optional i18n dictionary key; present for colour templates and fallback-free lookups. */
  readonly labelKey: string | null;
  /** Default Chinese display name (matches mono JSON `name` or `asset-labels.ts`). */
  readonly name: string;
  /** Nominal continuous tape / roll width in mm, or `null` for die-cut labels. */
  readonly tapeWidthMm: number | null;
  /** Physical `[width, height]` in mm for die-cut labels, or `null` for continuous rolls. */
  readonly dieCutSizeMm: readonly [number, number] | null;
  /** Design canvas width in v3 viewport coordinates (mm). */
  readonly widthMm: number;
  /** Design canvas height in v3 viewport coordinates (mm). */
  readonly heightMm: number;
  readonly keywords: readonly string[];
  /** Placeholder field names referenced inside the template (for example `["档号"]`). */
  readonly fields: readonly string[];
  /** Static JSON pack file name under backend static assets, or `null` for in-code templates. */
  readonly packFile: string | null;
  /**
   * Applicable special media kinds (`null` for general templates always shown).
   * Non-empty special-media templates appear only when a matching supply is loaded or manually selected.
   */
  readonly mediaKinds: readonly UnifiedTemplateMediaKind[] | null;
  /** Optional physical shape tag (`"flag"`, `"round"`, `"oval"`, `"wristband"`, `"price_tag"`, `"glasses"`, `"self_expiring"`, `"folder"`, `"rectangular"`). */
  readonly mediaShape: string | null;
  /** Optional minimum loaded nominal width in mm when a template requires wider continuous tape. */
  readonly minWidthMm: number | null;
}

export interface UnifiedMonoTemplatePackDescriptor {
  readonly category: MonoTemplateCategoryId;
  readonly fileName: string;
  readonly expectedCount: number;
}

export interface UnifiedTemplateFilter {
  /** Exact colour-mode match (`"monochrome"` | `"bicolor_black_red"` | `"full_color"`). */
  readonly colorMode?: UnifiedColorMode;
  /** Maximum colour-mode rank allowed without colour downgrade (e.g. bicolor includes mono+bicolor). */
  readonly maxColorMode?: UnifiedColorMode;
  /** Preferred colour mode floated to the front while preserving catalog order within ties. */
  readonly preferredColorMode?: UnifiedColorMode;
  readonly category?: UnifiedTemplateCategoryId | "";
  readonly source?: UnifiedTemplateSource;
  /** Filter by nominal tape/roll width in mm or `"die"` for die-cut templates. */
  readonly widthGroup?: TemplateWidthGroup | string;
  /** Alias for `widthGroup` matching existing `listTemplates` callers. */
  readonly rollWidthMm?: number;
  /** Space-separated multi-term search query across name, category, keywords, id, and width. */
  readonly query?: string;
  /** Loaded tape/roll width in mm; matching templates sort first while preserving catalog order. */
  readonly loadedTapeMm?: number | null;
  /** Active loaded media kind (e.g. `"flag"`, `"wristband"`, `"die_cut_round"`). */
  readonly loadedMediaKind?: string | null;
  /** Manually selected media kind in template library or supply picker; overrides `loadedMediaKind`. */
  readonly selectedMediaKind?: string | null;
  /** Active loaded media shape (`"round"`, `"oval"`, `"wristband"`, `"price_tag"`, `"glasses"`, `"self_expiring"`, `"flag"`, `"folder"`). */
  readonly loadedMediaShape?: string | null;
  /** True when the active round supply has a center spindle keepout hole (e.g. 58 mm CD/DVD). */
  readonly hasCenterHole?: boolean;
  /** When true, includes all special-media templates regardless of loaded/selected supply. */
  readonly includeSpecialMedia?: boolean;
  /** Optional i18n resolver used to match localized `labelKey` text during search. */
  readonly resolveLabel?: (labelKey: string) => string;
}

export interface LoadUnifiedTemplateOptions {
  /** Optional ID factory used for newly created objects/groups/tables. */
  readonly newId?: () => string;
  /** Loaded continuous tape width in mm (used by mono tape scaling when matching template tape). */
  readonly loadedTapeMm?: number | null;
  /** Printable cross-axis height of the loaded tape in mm for mono template scaling. */
  readonly printableCrossMm?: number | null;
  /** Fallback monochrome 1-bit image settings applied when a mono template defines none. */
  readonly imageSettings?: MonoImageSettings | null;
}

export interface CreateUnifiedTemplateLoaderOptions {
  readonly fetchText: StaticAssetTextFetcher;
  /** Optional static asset prefix such as `"/assets/<version>"`. Defaults to root `"/"`. */
  readonly basePath?: string;
}

export interface UnifiedTemplateLoader {
  /** Loads a built-in template by ID and returns a freshly generated, validated v3 document. */
  loadDocument(id: string, options?: LoadUnifiedTemplateOptions): Promise<UnifiedDocument>;
  /** Preloads one monochrome category JSON pack on demand (cached, retryable on failure). */
  preloadMonoPack(category: MonoTemplateCategoryId): Promise<readonly string[]>;
  /** Preloads all 8 monochrome category JSON packs on demand. */
  preloadAllMonoPacks(): Promise<readonly string[]>;
  /** Whether a monochrome category JSON pack is already cached in memory. */
  isMonoPackLoaded(category: MonoTemplateCategoryId): boolean;
}
