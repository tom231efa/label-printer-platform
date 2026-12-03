/**
 * Unified 160-symbol catalog and on-demand loader.
 *
 * All 160 original monochrome vector symbols remain in `web/symbols-*.json` and are served
 * as static backend assets, loaded lazily at runtime via an injected `StaticAssetTextFetcher`.
 * No symbol JSON packs are copied or bundled into the editor entry.
 */
import { MONO_BLACK, normalizeHexColor, type UnifiedColorMode } from "../model/index.ts";
import {
  buildSymbolLibrary,
  compileSymbol,
  drawSymbolLayers,
  type SymbolLibrary as SharedSymbolLibrary,
  SYMBOL_GRID,
  SYMBOL_ID_PATTERN,
  SYMBOL_PACKS,
  type SymbolPackJson,
  searchSymbols,
  symbolSvg,
  validateSymbolObject,
} from "../shared-mono/editor-symbols.ts";
import { resolveSymbolInkColor } from "./symbol-vector.ts";
import { resolveStaticAssetPath, type StaticAssetTextFetcher } from "./unified-templates/types.ts";

export {
  buildSymbolPaintLayers,
  computeSymbolBoxFit,
  documentHasSymbols,
  hasSymbolInLibrary,
  type ResolvedSymbolBoxFit,
  type ResolvedSymbolGraphic,
  type ResolvedSymbolInkLayer,
  resolveSymbolInkColor,
  resolveSymbolRenderOpacity,
  resolveUnifiedSymbolGraphic,
  type SymbolLayerLike,
  type SymbolLibraryLike,
  type SymbolRecordLike,
} from "./symbol-vector.ts";
export {
  SYMBOL_GRID as UNIFIED_SYMBOL_GRID,
  SYMBOL_ID_PATTERN as UNIFIED_SYMBOL_ID_PATTERN,
  validateSymbolObject,
};

export const UNIFIED_SYMBOL_CATEGORY_IDS = [
  "electric",
  "warning",
  "chemical",
  "logistics",
  "cable",
  "office",
  "device",
  "arrows",
  "marks",
  "life",
] as const;

export type UnifiedSymbolCategoryId = (typeof UNIFIED_SYMBOL_CATEGORY_IDS)[number];

export interface UnifiedSymbolPackMeta {
  readonly category: UnifiedSymbolCategoryId;
  readonly labelKey: string;
  readonly name: string;
  readonly fileName: string;
  readonly expectedCount: number;
}

/** Lightweight metadata manifest for the 10 symbol packs (160 original symbols total). */
export const UNIFIED_SYMBOL_PACK_MANIFEST: readonly UnifiedSymbolPackMeta[] = Object.freeze([
  {
    category: "electric",
    labelKey: "assets.symbolCategory.electric",
    name: "电工安全",
    fileName: "symbols-electric.json",
    expectedCount: 21,
  },
  {
    category: "warning",
    labelKey: "assets.symbolCategory.warning",
    name: "通用警示",
    fileName: "symbols-warning.json",
    expectedCount: 17,
  },
  {
    category: "chemical",
    labelKey: "assets.symbolCategory.chemical",
    name: "化学品危害",
    fileName: "symbols-chemical.json",
    expectedCount: 9,
  },
  {
    category: "logistics",
    labelKey: "assets.symbolCategory.logistics",
    name: "仓储物流",
    fileName: "symbols-logistics.json",
    expectedCount: 19,
  },
  {
    category: "cable",
    labelKey: "assets.symbolCategory.cable",
    name: "线缆与端口",
    fileName: "symbols-cable.json",
    expectedCount: 17,
  },
  {
    category: "office",
    labelKey: "assets.symbolCategory.office",
    name: "办公档案",
    fileName: "symbols-office.json",
    expectedCount: 18,
  },
  {
    category: "device",
    labelKey: "assets.symbolCategory.device",
    name: "设备标识",
    fileName: "symbols-device.json",
    expectedCount: 17,
  },
  {
    category: "arrows",
    labelKey: "assets.symbolCategory.arrows",
    name: "箭头",
    fileName: "symbols-arrows.json",
    expectedCount: 13,
  },
  {
    category: "marks",
    labelKey: "assets.symbolCategory.marks",
    name: "标号",
    fileName: "symbols-marks.json",
    expectedCount: 13,
  },
  {
    category: "life",
    labelKey: "assets.symbolCategory.life",
    name: "常用生活",
    fileName: "symbols-life.json",
    expectedCount: 16,
  },
]);

export const UNIFIED_SYMBOL_TOTAL_COUNT = UNIFIED_SYMBOL_PACK_MANIFEST.reduce(
  (sum, pack) => sum + pack.expectedCount,
  0,
);

const PACK_META_INDEX: ReadonlyMap<string, UnifiedSymbolPackMeta> = new Map(
  UNIFIED_SYMBOL_PACK_MANIFEST.map((pack) => [pack.category, pack]),
);

export function getSymbolPackMeta(
  category: UnifiedSymbolCategoryId,
): UnifiedSymbolPackMeta | undefined {
  return PACK_META_INDEX.get(category);
}

/** Accurate runtime layer shape emitted by `web/editor-symbols.js::compileSymbol`. */
export interface UnifiedSymbolLayer {
  readonly cut: boolean;
  readonly paths: readonly string[];
}

export interface UnifiedSymbolRecord {
  readonly id: string;
  readonly name: string;
  readonly category: UnifiedSymbolCategoryId;
  readonly categoryName: string;
  readonly zh: readonly string[];
  readonly en: readonly string[];
  readonly d: string;
  readonly layers: readonly UnifiedSymbolLayer[];
}

export interface UnifiedSymbolCategory {
  readonly id: UnifiedSymbolCategoryId;
  readonly name: string;
  readonly symbols: readonly UnifiedSymbolRecord[];
}

export interface UnifiedSymbolLibrary {
  readonly categories: readonly UnifiedSymbolCategory[];
  readonly byId: ReadonlyMap<string, UnifiedSymbolRecord>;
  readonly all: readonly UnifiedSymbolRecord[];
}

export interface UnifiedSymbolFilter {
  readonly category?: UnifiedSymbolCategoryId | "";
  readonly query?: string;
  readonly colorMode?: UnifiedColorMode;
}

export interface CreateUnifiedSymbolLoaderOptions {
  readonly fetchText: StaticAssetTextFetcher;
  /** Optional static asset prefix such as `"/assets/<version>"`. Defaults to root `"/"`. */
  readonly basePath?: string;
}

export interface UnifiedSymbolLoader {
  /** Loads all 10 symbol packs (reusing any packs already fetched individually). */
  loadAll(): Promise<UnifiedSymbolLibrary>;
  /** Loads one category pack on demand (`symbols-<category>.json`). */
  loadPack(category: UnifiedSymbolCategoryId): Promise<UnifiedSymbolCategory>;
  /** Returns the full symbol library once `loadAll()` has completed, else `null`. */
  getLoadedLibrary(): UnifiedSymbolLibrary | null;
  /** Looks up a symbol from either the full library or any individually loaded pack. */
  getLoadedSymbol(id: string): UnifiedSymbolRecord | undefined;
  /** Whether a given category pack has already been loaded. */
  isPackLoaded(category: UnifiedSymbolCategoryId): boolean;
}

/** All 160 original symbols are available in monochrome, black/red, and full-colour modes. */
export function isSymbolAvailableInMode(_colorMode: UnifiedColorMode): boolean {
  return true;
}

/** Resolves a symbol's ink colour according to the active document colour mode. */
export function resolveSymbolColorForMode(
  color: string | undefined,
  colorMode: UnifiedColorMode,
): string {
  return resolveSymbolInkColor(color, colorMode);
}

/** Compiles a symbol DSL string into drawable/knockout outline layers. */
export function compileUnifiedSymbol(d: string): readonly UnifiedSymbolLayer[] {
  return compileSymbol(d);
}

/** Builds a searchable `UnifiedSymbolLibrary` from parsed `symbols-*.json` pack objects. */
export function buildUnifiedSymbolLibrary(packs: readonly SymbolPackJson[]): UnifiedSymbolLibrary {
  return buildSymbolLibrary([...packs]) as unknown as UnifiedSymbolLibrary;
}

/** Searches and filters a loaded symbol library by query and/or category. */
export function searchUnifiedSymbols(
  library: UnifiedSymbolLibrary | null | undefined,
  filter: UnifiedSymbolFilter = {},
): readonly UnifiedSymbolRecord[] {
  if (!library) return [];
  if (filter.colorMode !== undefined && !isSymbolAvailableInMode(filter.colorMode)) {
    return [];
  }
  const query = (filter.query ?? "").trim();
  const base =
    query.length > 0
      ? (searchSymbols(
          library as unknown as SharedSymbolLibrary,
          query,
        ) as unknown as readonly UnifiedSymbolRecord[])
      : library.all;
  if (!filter.category) return base;
  return base.filter((symbol) => symbol.category === filter.category);
}

/** Generates inline SVG markup for a symbol, optionally tinted with a colour valid for `colorMode`. */
export function renderUnifiedSymbolSvg(
  symbol: UnifiedSymbolRecord,
  options: { className?: string; color?: string; colorMode?: UnifiedColorMode } = {},
): string {
  const svg = symbolSvg(symbol, options.className ? { className: options.className } : undefined);
  if (!options.color && !options.colorMode) return svg;
  const resolved = resolveSymbolColorForMode(options.color, options.colorMode ?? "full_color");
  return svg.replace('fill="currentColor"', `fill="${resolved}"`);
}

/**
 * Draws compiled symbol layers onto a 2D canvas context.
 * Delegates straight to `web/editor-symbols.js::drawSymbolLayers` for black ink to preserve
 * exact pixel parity, and applies the same knockout clipping path for coloured ink.
 */
export function drawUnifiedSymbolLayers(
  ctx: CanvasRenderingContext2D,
  layers: readonly UnifiedSymbolLayer[],
  width: number,
  height: number,
  color: string = MONO_BLACK,
): void {
  const normalized = normalizeHexColor(color)?.slice(0, 7) ?? MONO_BLACK;
  if (normalized === MONO_BLACK) {
    drawSymbolLayers(ctx, layers, width, height);
    return;
  }
  const grid = SYMBOL_GRID;
  const scale = Math.min(width, height) / grid;
  ctx.save();
  ctx.translate((width - grid * scale) / 2, (height - grid * scale) / 2);
  ctx.scale(scale, scale);
  ctx.fillStyle = normalized;
  for (let i = 0; i < layers.length; i += 1) {
    const layer = layers[i];
    if (!layer || layer.cut) continue;
    ctx.save();
    for (let j = i + 1; j < layers.length; j += 1) {
      const later = layers[j];
      if (!later?.cut) continue;
      for (const d of later.paths) {
        const outside = new Path2D();
        outside.rect(-grid, -grid, 3 * grid, 3 * grid);
        outside.addPath(new Path2D(d));
        ctx.clip(outside, "evenodd");
      }
    }
    for (const d of layer.paths) {
      ctx.fill(new Path2D(d));
    }
    ctx.restore();
  }
  ctx.restore();
}

function validatePackJson(raw: unknown, expectedCategory: UnifiedSymbolCategoryId): SymbolPackJson {
  if (typeof raw !== "object" || raw === null) {
    throw new Error(`Invalid symbol pack payload for ${expectedCategory}`);
  }
  const obj = raw as Record<string, unknown>;
  if (
    obj.category !== expectedCategory ||
    typeof obj.name !== "string" ||
    !obj.name.trim() ||
    !Array.isArray(obj.symbols) ||
    obj.symbols.length === 0
  ) {
    throw new Error(`Malformed symbol pack: ${expectedCategory}`);
  }
  return obj as unknown as SymbolPackJson;
}

/**
 * Creates a lazy loader for the 160-symbol library backed by backend static JSON assets.
 * Individual packs are fetched at most once, shared with `loadAll()`, and evicted on failure
 * so callers can retry cleanly.
 */
export function createUnifiedSymbolLoader(
  options: CreateUnifiedSymbolLoaderOptions,
): UnifiedSymbolLoader {
  const { fetchText, basePath = "" } = options;
  const rawPackPromises = new Map<UnifiedSymbolCategoryId, Promise<SymbolPackJson>>();
  const loadedCategories = new Map<UnifiedSymbolCategoryId, UnifiedSymbolCategory>();
  const loadedById = new Map<string, UnifiedSymbolRecord>();
  let fullLibraryPromise: Promise<UnifiedSymbolLibrary> | null = null;
  let fullLibrary: UnifiedSymbolLibrary | null = null;

  function fetchRawPack(category: UnifiedSymbolCategoryId): Promise<SymbolPackJson> {
    const meta = getSymbolPackMeta(category);
    if (!meta) {
      return Promise.reject(new Error(`Unknown symbol pack category: ${category}`));
    }
    let promise = rawPackPromises.get(category);
    if (!promise) {
      const assetPath = resolveStaticAssetPath(meta.fileName, basePath);
      promise = fetchText(assetPath)
        .then((text) => validatePackJson(JSON.parse(text), category))
        .catch((error: unknown) => {
          rawPackPromises.delete(category);
          throw error;
        });
      rawPackPromises.set(category, promise);
    }
    return promise;
  }

  return {
    async loadPack(category: UnifiedSymbolCategoryId): Promise<UnifiedSymbolCategory> {
      const existing = loadedCategories.get(category);
      if (existing) return existing;

      const packJson = await fetchRawPack(category);
      const partialLib = buildUnifiedSymbolLibrary([packJson]);
      const builtCategory = partialLib.categories[0];
      if (!builtCategory) {
        throw new Error(`Empty symbol pack: ${category}`);
      }
      loadedCategories.set(category, builtCategory);
      for (const sym of builtCategory.symbols) {
        loadedById.set(sym.id, sym);
      }
      return builtCategory;
    },

    loadAll(): Promise<UnifiedSymbolLibrary> {
      if (fullLibrary) return Promise.resolve(fullLibrary);
      if (!fullLibraryPromise) {
        const canonicalOrder = SYMBOL_PACKS as readonly UnifiedSymbolCategoryId[];
        fullLibraryPromise = Promise.all(canonicalOrder.map((cat) => fetchRawPack(cat)))
          .then((packs) => {
            const library = buildUnifiedSymbolLibrary(packs);
            fullLibrary = library;
            for (const cat of library.categories) {
              loadedCategories.set(cat.id, cat);
            }
            for (const sym of library.all) {
              loadedById.set(sym.id, sym);
            }
            return library;
          })
          .catch((error: unknown) => {
            fullLibraryPromise = null;
            throw error;
          });
      }
      return fullLibraryPromise;
    },

    getLoadedLibrary(): UnifiedSymbolLibrary | null {
      return fullLibrary;
    },

    getLoadedSymbol(id: string): UnifiedSymbolRecord | undefined {
      return fullLibrary?.byId.get(id) ?? loadedById.get(id);
    },

    isPackLoaded(category: UnifiedSymbolCategoryId): boolean {
      return loadedCategories.has(category);
    },
  };
}
