import type { FrameDef, PaintRef, PatternDef, StickerDef, VectorPath } from "../assets/types.ts";
import type { ColorMode } from "../model/index.ts";

export interface CanvasAssetRegistry {
  getSticker(id: string): StickerDef | undefined;
  getPattern(id: string): PatternDef | undefined;
  getFrame(id: string): FrameDef | undefined;
}

export interface AssetRegistryEntries {
  readonly stickers?: readonly StickerDef[];
  readonly patterns?: readonly PatternDef[];
  readonly frames?: readonly FrameDef[];
}

export function createAssetRegistry(entries: AssetRegistryEntries = {}): CanvasAssetRegistry {
  const stickerMap = new Map<string, StickerDef>();
  const patternMap = new Map<string, PatternDef>();
  const frameMap = new Map<string, FrameDef>();

  for (const item of entries.stickers ?? []) {
    stickerMap.set(item.id, item);
  }
  for (const item of entries.patterns ?? []) {
    patternMap.set(item.id, item);
  }
  for (const item of entries.frames ?? []) {
    frameMap.set(item.id, item);
  }

  return {
    getSticker: (id) => stickerMap.get(id),
    getPattern: (id) => patternMap.get(id),
    getFrame: (id) => frameMap.get(id),
  };
}

export const EMPTY_ASSET_REGISTRY: CanvasAssetRegistry = createAssetRegistry();

export function resolvePaintRef(
  paint: PaintRef | null,
  palette: Readonly<Record<string, string>>,
  fallback = "#000000",
): string | null {
  if (paint === null) return null;
  if ("color" in paint) return paint.color;
  return palette[paint.slot] ?? fallback;
}

export function resolveStickerPalette(
  def: StickerDef,
  colorMode: ColorMode,
  overrides: Readonly<Record<string, string>>,
): Record<string, string> {
  const base = colorMode === "bicolor_black_red" ? def.bicolorPalette : def.palette;
  return { ...base, ...overrides };
}

export function drawVectorPaths(
  ctx: CanvasRenderingContext2D,
  paths: readonly VectorPath[],
  palette: Readonly<Record<string, string>>,
  options?: { strokeScale?: number },
): void {
  if (typeof Path2D === "undefined") return;
  const strokeScale = options?.strokeScale ?? 1;
  const baseAlpha = ctx.globalAlpha;

  for (const item of paths) {
    const path = new Path2D(item.d);
    const fill = resolvePaintRef(item.fill, palette);
    const stroke = resolvePaintRef(item.stroke, palette);
    const itemOpacity = item.opacity ?? 1;

    ctx.save();
    ctx.globalAlpha = baseAlpha * itemOpacity;
    if (fill !== null) {
      ctx.fillStyle = fill;
      ctx.fill(path, item.fillRule ?? "nonzero");
    }
    if (stroke !== null && (item.strokeWidth ?? 0) > 0) {
      ctx.strokeStyle = stroke;
      ctx.lineWidth = (item.strokeWidth ?? 1) * strokeScale;
      // The asset contract fixes butt caps and miter joins; artwork is drawn for them.
      ctx.lineJoin = "miter";
      ctx.lineCap = "butt";
      ctx.stroke(path);
    }
    ctx.restore();
  }
}
