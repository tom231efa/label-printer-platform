/**
 * Unified 47-template catalog queries and on-demand v3 loader.
 *
 * Monochrome templates (35) are fetched on demand by category pack through the injected
 * `StaticAssetTextFetcher` (pointing at backend static `/templates-<category>.json`),
 * prepared via `shared-mono/editor-builtin-templates.ts`, and migrated to schema v3 via
 * `migrateV1ToV3`. Colour and black/red templates (12) are built and migrated via `migrateV2ToV3`.
 */
import {
  COLOR_MODE_RANK,
  migrateV1ToV3,
  type UnifiedColorMode,
  type UnifiedDocument,
  validateUnifiedDocument,
} from "../../model/index.ts";
import {
  type BuiltinTemplateEntry,
  type BuiltinTemplatePackJson,
  prepareBuiltinDocument,
  readTemplatePack,
} from "../../shared-mono/editor-builtin-templates.ts";
import { buildColorTemplateV3, UNIFIED_COLOR_TEMPLATES } from "./color-templates.ts";
import { classifyMediaKind } from "./media-kind.ts";
import {
  getMonoTemplatePackFile,
  UNIFIED_MONO_TEMPLATE_PACKS,
  UNIFIED_MONO_TEMPLATES,
} from "./mono-manifest.ts";
import {
  type CreateUnifiedTemplateLoaderOptions,
  DIE_CUT_GROUP,
  type LoadUnifiedTemplateOptions,
  type MonoTemplateCategoryId,
  resolveStaticAssetPath,
  type TemplateWidthGroup,
  UNIFIED_TEMPLATE_CATEGORIES,
  type UnifiedTemplateCategoryId,
  type UnifiedTemplateFilter,
  type UnifiedTemplateLoader,
  type UnifiedTemplateMeta,
} from "./types.ts";

/** Complete unified catalog of all 47 original built-in templates (35 mono + 8 full-colour + 4 black/red). */
export const UNIFIED_BUILTIN_TEMPLATES: readonly UnifiedTemplateMeta[] = Object.freeze([
  ...UNIFIED_MONO_TEMPLATES,
  ...UNIFIED_COLOR_TEMPLATES,
]);

const TEMPLATE_META_INDEX: ReadonlyMap<string, UnifiedTemplateMeta> = new Map(
  UNIFIED_BUILTIN_TEMPLATES.map((entry) => [entry.id, entry]),
);

const CATEGORY_NAME_INDEX: ReadonlyMap<UnifiedTemplateCategoryId, string> = new Map(
  UNIFIED_TEMPLATE_CATEGORIES.map((category) => [category.id, category.name]),
);

export function getUnifiedTemplateMeta(id: string): UnifiedTemplateMeta | undefined {
  return TEMPLATE_META_INDEX.get(id);
}

export function getUnifiedTemplateCategoryName(id: UnifiedTemplateCategoryId): string {
  return CATEGORY_NAME_INDEX.get(id) ?? "";
}

/** Width group of a template: its continuous tape/roll width in mm, or `"die"` for die-cut labels. */
export function templateWidthGroup(meta: UnifiedTemplateMeta): TemplateWidthGroup {
  return meta.tapeWidthMm !== null ? meta.tapeWidthMm : DIE_CUT_GROUP;
}

/** Returns true when `meta` can be opened directly in `targetMode` without colour downgrade. */
export function isTemplateCompatibleWithMode(
  meta: UnifiedTemplateMeta,
  targetMode: UnifiedColorMode,
): boolean {
  return COLOR_MODE_RANK[meta.colorMode] <= COLOR_MODE_RANK[targetMode];
}

function normalizeText(value: string): string {
  return value.trim().toLowerCase();
}

function colorModeSearchTerms(mode: UnifiedColorMode): readonly string[] {
  if (mode === "monochrome") return ["黑白", "单色", "monochrome", "mono"];
  if (mode === "bicolor_black_red") return ["黑红", "双色", "bicolor"];
  return ["彩色", "全彩", "color", "full_color"];
}

/** Every space-separated term must match name, localized label, category, keywords, id, colour mode, or width. */
export function matchesUnifiedTemplateQuery(
  meta: UnifiedTemplateMeta,
  query: string,
  resolveLabel?: (labelKey: string) => string,
): boolean {
  const terms = normalizeText(query).split(/\s+/).filter(Boolean);
  if (terms.length === 0) return true;
  const localized = meta.labelKey && resolveLabel ? resolveLabel(meta.labelKey) : "";
  const widthToken =
    meta.tapeWidthMm !== null
      ? `${String(meta.tapeWidthMm)}mm`
      : meta.dieCutSizeMm
        ? `模切 ${String(meta.dieCutSizeMm[0])}x${String(meta.dieCutSizeMm[1])}`
        : "模切";
  const haystack = [
    meta.id,
    meta.name,
    localized,
    getUnifiedTemplateCategoryName(meta.category),
    meta.category,
    widthToken,
    ...colorModeSearchTerms(meta.colorMode),
    ...meta.keywords,
  ]
    .map(normalizeText)
    .join(" ");
  return terms.every((term) => haystack.includes(term));
}

function resolveActiveTemplateMediaKind(filter: UnifiedTemplateFilter): string | null {
  const selected = (filter.selectedMediaKind ?? "").trim();
  if (selected) {
    return classifyMediaKind({
      rawKind: selected,
      hasCenterHole: Boolean(filter.hasCenterHole),
    });
  }
  return classifyMediaKind({
    shape: filter.loadedMediaShape,
    rawKind: filter.loadedMediaKind,
    hasCenterHole: Boolean(filter.hasCenterHole),
  });
}

/**
 * Returns true when `meta` should be visible for the active supply filter.
 * General templates (`mediaKinds === null`) are always visible.
 * Special-media templates appear only when `includeSpecialMedia` is true or when the
 * loaded/selected supply matches their `mediaKinds` (and optional `minWidthMm`).
 */
export function isTemplateVisibleForMedia(
  meta: UnifiedTemplateMeta,
  filter: UnifiedTemplateFilter = {},
): boolean {
  if (!meta.mediaKinds || meta.mediaKinds.length === 0) return true;
  if (filter.includeSpecialMedia) return true;
  const activeKind = resolveActiveTemplateMediaKind(filter);
  if (!activeKind) return false;
  const kindMatches =
    meta.mediaKinds.includes(activeKind as (typeof meta.mediaKinds)[number]) ||
    (activeKind === "cd_dvd" && meta.mediaKinds.includes("die_cut_round"));
  if (!kindMatches) return false;
  if (
    meta.minWidthMm !== null &&
    typeof filter.loadedTapeMm === "number" &&
    Number.isFinite(filter.loadedTapeMm) &&
    filter.loadedTapeMm > 0 &&
    filter.loadedTapeMm + 1e-6 < meta.minWidthMm
  ) {
    return false;
  }
  return true;
}

/**
 * Filters the unified template catalog by colour mode, compatibility, category, width group,
 * loaded/selected media kind, source, and search query, optionally floating matching special-media,
 * `loadedTapeMm`, and `preferredColorMode` entries to the front.
 */
export function listUnifiedTemplates(
  filter: UnifiedTemplateFilter = {},
): readonly UnifiedTemplateMeta[] {
  const widthFilter =
    filter.widthGroup !== undefined && filter.widthGroup !== ""
      ? String(filter.widthGroup)
      : filter.rollWidthMm !== undefined
        ? String(filter.rollWidthMm)
        : "";
  const activeMediaKind = resolveActiveTemplateMediaKind(filter);

  const matched = UNIFIED_BUILTIN_TEMPLATES.filter((entry) => {
    if (!isTemplateVisibleForMedia(entry, filter)) return false;
    if (filter.colorMode !== undefined && entry.colorMode !== filter.colorMode) return false;
    if (
      filter.maxColorMode !== undefined &&
      !isTemplateCompatibleWithMode(entry, filter.maxColorMode)
    ) {
      return false;
    }
    if (filter.source !== undefined && entry.source !== filter.source) return false;
    if (filter.category && entry.category !== filter.category) return false;
    if (widthFilter && String(templateWidthGroup(entry)) !== widthFilter) return false;
    if (filter.query && !matchesUnifiedTemplateQuery(entry, filter.query, filter.resolveLabel)) {
      return false;
    }
    return true;
  });

  const hasLoadedTape = typeof filter.loadedTapeMm === "number" && filter.loadedTapeMm > 0;
  const hasPreferredMode = filter.preferredColorMode !== undefined;
  const hasActiveSpecialMedia = Boolean(activeMediaKind);
  if (!hasLoadedTape && !hasPreferredMode && !hasActiveSpecialMedia) return matched;

  return matched
    .map((entry, index) => ({
      entry,
      index,
      mediaFit: hasActiveSpecialMedia && entry.mediaKinds && entry.mediaKinds.length > 0 ? 0 : 1,
      modeFit: hasPreferredMode && entry.colorMode === filter.preferredColorMode ? 0 : 1,
      tapeFit: hasLoadedTape && entry.tapeWidthMm === filter.loadedTapeMm ? 0 : 1,
    }))
    .sort(
      (a, b) =>
        a.mediaFit - b.mediaFit ||
        a.tapeFit - b.tapeFit ||
        a.modeFit - b.modeFit ||
        a.index - b.index,
    )
    .map((row) => row.entry);
}

/** Remaps every object, group, table, and link ID in a v3 document with `newId`. */
function remapUnifiedDocumentIds(doc: UnifiedDocument, newId: () => string): UnifiedDocument {
  const map = new Map<string, string>();
  const fresh = (key: string): string => {
    const existing = map.get(key);
    if (existing !== undefined) return existing;
    const created = newId();
    map.set(key, created);
    return created;
  };

  const groups = doc.groups.map((g) => ({
    ...g,
    id: fresh(`g:${g.id}`),
    parent_id: g.parent_id !== null ? fresh(`g:${g.parent_id}`) : null,
  }));
  const tableGroups = doc.table_groups.map((t) => ({
    ...t,
    id: fresh(`t:${t.id}`),
  }));
  const objects = doc.objects.map((o) => ({
    ...o,
    id: newId(),
    parent_id: o.parent_id !== null ? fresh(`g:${o.parent_id}`) : null,
    ...(o.table_group ? { table_group: fresh(`t:${o.table_group}`) } : {}),
    ...(o.link_id ? { link_id: fresh(`l:${o.link_id}`) } : {}),
  }));

  return {
    ...doc,
    groups,
    table_groups: tableGroups,
    objects,
  };
}

/**
 * Creates a lazy on-demand loader for all 47 unified built-in templates.
 * Monochrome JSON packs are fetched once per category via `fetchText`, cached in memory,
 * and evicted on failure so subsequent calls can retry cleanly.
 */
export function createUnifiedTemplateLoader(
  options: CreateUnifiedTemplateLoaderOptions,
): UnifiedTemplateLoader {
  const { fetchText, basePath = "" } = options;
  const packPromises = new Map<
    MonoTemplateCategoryId,
    Promise<Map<string, BuiltinTemplateEntry>>
  >();
  const loadedPacks = new Map<MonoTemplateCategoryId, Map<string, BuiltinTemplateEntry>>();

  async function loadMonoCategoryPack(
    category: MonoTemplateCategoryId,
  ): Promise<Map<string, BuiltinTemplateEntry>> {
    const cached = loadedPacks.get(category);
    if (cached) return cached;

    let inFlight = packPromises.get(category);
    if (!inFlight) {
      const assetPath = resolveStaticAssetPath(getMonoTemplatePackFile(category), basePath);
      inFlight = fetchText(assetPath)
        .then((rawText) => {
          const parsed = JSON.parse(rawText) as BuiltinTemplatePackJson;
          if (parsed.category !== category) {
            throw new Error(`Template pack category mismatch: expected ${category}`);
          }
          const entries = readTemplatePack(parsed);
          const byId = new Map<string, BuiltinTemplateEntry>();
          for (const entry of entries) {
            byId.set(entry.id, entry);
          }
          loadedPacks.set(category, byId);
          return byId;
        })
        .catch((error: unknown) => {
          packPromises.delete(category);
          throw error;
        });
      packPromises.set(category, inFlight);
    }
    return inFlight;
  }

  return {
    async loadDocument(
      id: string,
      loadOptions: LoadUnifiedTemplateOptions = {},
    ): Promise<UnifiedDocument> {
      const meta = getUnifiedTemplateMeta(id);
      if (!meta) {
        throw new Error(`UNKNOWN_BUILTIN_TEMPLATE: ${id}`);
      }

      if (meta.source === "color") {
        const doc = buildColorTemplateV3(id, loadOptions.newId);
        if (!doc) {
          throw new Error(`UNKNOWN_BUILTIN_TEMPLATE: ${id}`);
        }
        const check = validateUnifiedDocument(doc);
        if (!check.valid) {
          throw new Error(
            `INVALID_BUILTIN_TEMPLATE: ${id} (${check.issues.map((i) => `${i.code}@${i.path}`).join(", ")})`,
          );
        }
        return doc;
      }

      const category = meta.category as MonoTemplateCategoryId;
      const packMap = await loadMonoCategoryPack(category);
      const entry = packMap.get(id);
      if (!entry) {
        throw new Error(`MISSING_MONO_TEMPLATE_ENTRY: ${id}`);
      }

      const preparedV1 = prepareBuiltinDocument(entry, {
        loadedTape: loadOptions.loadedTapeMm ?? null,
        printableCrossMm: loadOptions.printableCrossMm ?? null,
        imageSettings: loadOptions.imageSettings ? { ...loadOptions.imageSettings } : null,
      });
      const migrated = migrateV1ToV3(preparedV1);
      const doc = loadOptions.newId
        ? remapUnifiedDocumentIds(migrated, loadOptions.newId)
        : migrated;
      const check = validateUnifiedDocument(doc);
      if (!check.valid) {
        throw new Error(
          `INVALID_BUILTIN_TEMPLATE: ${id} (${check.issues.map((i) => `${i.code}@${i.path}`).join(", ")})`,
        );
      }
      return doc;
    },

    async preloadMonoPack(category: MonoTemplateCategoryId): Promise<readonly string[]> {
      const packMap = await loadMonoCategoryPack(category);
      return [...packMap.keys()];
    },

    async preloadAllMonoPacks(): Promise<readonly string[]> {
      const packs = await Promise.all(
        UNIFIED_MONO_TEMPLATE_PACKS.map((desc) => loadMonoCategoryPack(desc.category)),
      );
      return packs.flatMap((pack) => [...pack.keys()]);
    },

    isMonoPackLoaded(category: MonoTemplateCategoryId): boolean {
      return loadedPacks.has(category);
    },
  };
}
