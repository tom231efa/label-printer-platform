/**
 * Pure shared vector resolution layer for symbol objects.
 *
 * Used identically by both the Konva/Canvas2D renderer (`canvas/mono-bridge/mono-draw-media.ts`
 * + `UnifiedSymbolFrameNode.tsx`) and SVG thumbnail renderers (`features/library/TemplateThumb*`),
 * guaranteeing one source of truth for symbol lookup, compiled ink/knockout layers, aspect-preserving
 * box fitting, colour-mode mapping, opacity, flip, and rotation.
 */
import {
  getModeCapabilities,
  MONO_BLACK,
  mapColorForMode,
  type UnifiedColorMode,
  type UnifiedDocument,
  type UnifiedSymbolObject,
} from "../model/index.ts";
import { SYMBOL_GRID } from "../shared-mono/editor-symbols.ts";

export interface SymbolLayerLike {
  readonly cut: boolean;
  readonly paths: readonly string[];
}

export interface SymbolRecordLike {
  readonly id: string;
  readonly d?: string;
  readonly layers: readonly SymbolLayerLike[];
}

export interface SymbolLibraryLike {
  readonly byId: ReadonlyMap<string, SymbolRecordLike>;
}

/** One visible ink layer paired with all subsequent knockout paths that cut through it. */
export interface ResolvedSymbolInkLayer {
  readonly inkPaths: readonly string[];
  readonly cutPaths: readonly string[];
}

export interface ResolvedSymbolBoxFit {
  readonly grid: number;
  readonly scale: number;
  readonly offsetX: number;
  readonly offsetY: number;
}

export interface ResolvedSymbolGraphic {
  readonly id: string;
  readonly grid: number;
  readonly rawLayers: readonly SymbolLayerLike[];
  readonly paintLayers: readonly ResolvedSymbolInkLayer[];
  readonly color: string;
  readonly opacity: number;
  readonly rotationDeg: number;
  readonly flipX: boolean;
  readonly flipY: boolean;
}

const PAINT_LAYER_CACHE = new WeakMap<
  readonly SymbolLayerLike[],
  readonly ResolvedSymbolInkLayer[]
>();

/** Returns whether `symbolId` exists in `symbolLibrary`. */
export function hasSymbolInLibrary(
  symbolId: string,
  symbolLibrary: SymbolLibraryLike | null | undefined,
): boolean {
  return Boolean(symbolLibrary?.byId.has(symbolId));
}

/** Returns true when `doc` contains at least one `symbol` object. */
export function documentHasSymbols(
  doc: Pick<UnifiedDocument, "objects"> | null | undefined,
): boolean {
  return Boolean(doc?.objects.some((obj) => obj.type === "symbol"));
}

/**
 * Resolves a symbol's effective ink colour for `colorMode`:
 * - `monochrome`: always `#000000`
 * - `bicolor_black_red`: mapped into `#000000` / `#D62828` / `#FFFFFF`
 * - `full_color`: normalized `#RRGGBB` object colour (fallback `#000000`)
 */
export function resolveSymbolInkColor(
  color: string | undefined,
  colorMode: UnifiedColorMode,
): string {
  if (colorMode === "monochrome") return MONO_BLACK;
  const candidate = color?.trim() || MONO_BLACK;
  return mapColorForMode(candidate, colorMode, { allowWhite: true });
}

/** Resolves effective render opacity (`1` outside full-colour mode). */
export function resolveSymbolRenderOpacity(opacity: number, colorMode: UnifiedColorMode): number {
  if (!getModeCapabilities(colorMode).supportsOpacity) return 1;
  if (!Number.isFinite(opacity)) return 1;
  return Math.max(0, Math.min(1, opacity));
}

/**
 * Pairs each visible ink layer with the knockout paths from all later `cut` layers.
 * Matches `web/editor-symbols.js::drawSymbolLayers` and `symbolSvg` exactly.
 */
export function buildSymbolPaintLayers(
  layers: readonly SymbolLayerLike[],
): readonly ResolvedSymbolInkLayer[] {
  const cached = PAINT_LAYER_CACHE.get(layers);
  if (cached) return cached;

  const result: ResolvedSymbolInkLayer[] = [];
  for (let i = 0; i < layers.length; i += 1) {
    const layer = layers[i];
    if (!layer || layer.cut || layer.paths.length === 0) continue;
    const cutPaths: string[] = [];
    for (let j = i + 1; j < layers.length; j += 1) {
      const later = layers[j];
      if (later?.cut && later.paths.length > 0) {
        cutPaths.push(...later.paths);
      }
    }
    result.push({
      inkPaths: layer.paths,
      cutPaths,
    });
  }

  PAINT_LAYER_CACHE.set(layers, result);
  return result;
}

/**
 * Computes aspect-preserving centred fit of the `48 × 48` symbol grid inside a `width × height` box.
 * Identical to `web/editor-symbols.js::drawSymbolLayers`.
 */
export function computeSymbolBoxFit(width: number, height: number): ResolvedSymbolBoxFit {
  const safeW = Number.isFinite(width) && width > 0 ? width : 0;
  const safeH = Number.isFinite(height) && height > 0 ? height : 0;
  const scale = Math.min(safeW, safeH) / SYMBOL_GRID;
  return {
    grid: SYMBOL_GRID,
    scale,
    offsetX: (safeW - SYMBOL_GRID * scale) / 2,
    offsetY: (safeH - SYMBOL_GRID * scale) / 2,
  };
}

/**
 * Resolves a `UnifiedSymbolObject` against `symbolLibrary` into vector paint layers, colour,
 * opacity, rotation, and flip flags. Returns `null` when the symbol ID is absent or invalid.
 */
export function resolveUnifiedSymbolGraphic(
  obj: Pick<
    UnifiedSymbolObject,
    "symbol_id" | "color" | "opacity" | "rotation_deg" | "flip_x" | "flip_y"
  >,
  colorMode: UnifiedColorMode,
  symbolLibrary: SymbolLibraryLike | null | undefined,
): ResolvedSymbolGraphic | null {
  const record = symbolLibrary?.byId.get(obj.symbol_id);
  if (!record) return null;

  let rawLayers: readonly SymbolLayerLike[];
  try {
    rawLayers = record.layers;
  } catch {
    return null;
  }
  const paintLayers = buildSymbolPaintLayers(rawLayers);
  if (paintLayers.length === 0) return null;

  return {
    id: record.id,
    grid: SYMBOL_GRID,
    rawLayers,
    paintLayers,
    color: resolveSymbolInkColor(obj.color, colorMode),
    opacity: resolveSymbolRenderOpacity(obj.opacity, colorMode),
    rotationDeg: Number.isFinite(obj.rotation_deg) ? obj.rotation_deg : 0,
    flipX: Boolean(obj.flip_x),
    flipY: Boolean(obj.flip_y),
  };
}
