/**
 * Unified 32-frame catalog integrating the 20 original monochrome geometric frames
 * (available in all modes as both page frames and standalone objects) with the 12
 * original two-tone colour/bicolour page frames (available in black/red and full-colour).
 */
import {
  BICOLOR_BLACK,
  BICOLOR_RED,
  isPageFrameStyleSupportedForLabelShape,
  type LabelShape,
  MONO_BLACK,
  MONO_WHITE,
  UNIFIED_MONO_FRAME_IDS,
  type UnifiedColorMode,
  type UnifiedMonoFrameId,
  type UnifiedPageFrameSpec,
} from "../model/index.ts";
import {
  DEFAULT_FRAME_STROKE_MM,
  drawFrameObject,
  FRAME_CORNER_RANGE,
  FRAME_IDS,
  FRAME_STROKE_RANGE,
  FRAME_STYLES,
  type FrameStyleSpec,
  framePaths,
  frameStyle,
  frameSvg,
  repeatCount,
  validateFrameObject,
} from "../shared-mono/editor-frames.ts";
import { renderContourMonoFramePaths } from "./frames/contour-frame-paths.ts";
import { FRAME_WEIGHT_RANGE, FRAMES } from "./frames/frame-generators.ts";
import type { FrameDef, FrameRenderInput, TwoToneDefaults, VectorPath } from "./types.ts";

export {
  DEFAULT_FRAME_STROKE_MM,
  drawFrameObject,
  FRAME_CORNER_RANGE,
  FRAME_IDS,
  FRAME_STROKE_RANGE,
  FRAME_STYLES,
  FRAME_WEIGHT_RANGE,
  framePaths,
  frameStyle,
  frameSvg,
  repeatCount,
  validateFrameObject,
};

export type UnifiedFrameKind = "mono" | "color";
export type UnifiedFrameScope = "page" | "object";

export interface UnifiedFrameEntry extends FrameDef {
  readonly kind: UnifiedFrameKind;
  /** Default Chinese name for monochrome frames; colour frames use `labelKey` in i18n. */
  readonly name?: string;
  readonly availableInModes: readonly UnifiedColorMode[];
  readonly supportsPageFrame: boolean;
  readonly supportsObjectFrame: boolean;
  readonly monoDefaults: TwoToneDefaults;
  readonly defaultStrokeMm?: number;
  readonly defaultCornerMm?: number;
  readonly fixedCorner?: boolean;
}

export interface UnifiedFrameFilter {
  readonly colorMode?: UnifiedColorMode;
  readonly kind?: UnifiedFrameKind;
  /** `"page"` lists adaptive page frames; `"object"` lists standalone insertable frame objects. */
  readonly scope?: UnifiedFrameScope;
  /** Active label shape; hides corner-decorated page frames on round/oval die-cut labels. */
  readonly labelShape?: LabelShape | null;
  readonly query?: string;
  readonly resolveLabel?: (labelKey: string) => string;
}

const MONO_DEFAULTS: TwoToneDefaults = Object.freeze({
  primary: MONO_BLACK,
  secondary: MONO_WHITE,
});

const MONO_BICOLOR_DEFAULTS: TwoToneDefaults = Object.freeze({
  primary: BICOLOR_BLACK,
  secondary: BICOLOR_RED,
});

const ALL_MODES: readonly UnifiedColorMode[] = Object.freeze([
  "monochrome",
  "bicolor_black_red",
  "full_color",
]);

const COLOR_ONLY_MODES: readonly UnifiedColorMode[] = Object.freeze([
  "bicolor_black_red",
  "full_color",
]);

const SVG_TOKEN_RE = /[MLHVAZ]|-?(?:\d+\.?\d*|\.\d+)(?:e[-+]?\d+)?/g;

function formatScaled(value: number): string {
  const rounded = Math.round(value * 10000) / 10000;
  return Object.is(rounded, -0) ? "0" : String(rounded);
}

/**
 * Scales an SVG path emitted by `web/editor-frames.js` (absolute M/L/H/V/A/Z commands)
 * from high-resolution grid units back into millimetres.
 */
function scaleMonoPathToMm(d: string, invScale: number): string {
  const tokens = d.match(SVG_TOKEN_RE);
  if (!tokens || tokens.length === 0) return "";
  const out: string[] = [];
  let i = 0;
  let cmd = "";

  const nextNum = (): number => {
    const raw = tokens[i];
    i += 1;
    return Number(raw);
  };
  const hasNum = (): boolean => i < tokens.length && !/^[A-Z]$/.test(tokens[i] ?? "");

  while (i < tokens.length) {
    const tok = tokens[i] ?? "";
    if (/^[A-Z]$/.test(tok)) {
      cmd = tok;
      i += 1;
      if (cmd === "Z") {
        out.push("Z");
        continue;
      }
      out.push(cmd);
    }
    if (cmd === "M" || cmd === "L") {
      while (hasNum()) {
        const x = nextNum() * invScale;
        const y = nextNum() * invScale;
        out.push(`${formatScaled(x)} ${formatScaled(y)}`);
        if (hasNum()) out.push("L");
      }
    } else if (cmd === "H" || cmd === "V") {
      while (hasNum()) {
        out.push(formatScaled(nextNum() * invScale));
      }
    } else if (cmd === "A") {
      while (hasNum()) {
        const rx = nextNum() * invScale;
        const ry = nextNum() * invScale;
        const rot = nextNum();
        const large = nextNum();
        const sweep = nextNum();
        const x = nextNum() * invScale;
        const y = nextNum() * invScale;
        out.push(
          `${formatScaled(rx)} ${formatScaled(ry)} ${String(rot)} ${String(large)} ${String(sweep)} ${formatScaled(x)} ${formatScaled(y)}`,
        );
      }
    }
  }
  return out.join(" ").replace(/ ([MLHVAZ])/g, "$1");
}

/** Renders a monochrome geometric frame as millimeter-space `VectorPath[]` for page-frame use. */
export function renderMonoFrameAsPagePaths(
  style: FrameStyleSpec,
  input: FrameRenderInput,
): readonly VectorPath[] {
  const { widthMm: w, heightMm: h } = input;
  if (!(Number.isFinite(w) && Number.isFinite(h) && w > 0 && h > 0)) return [];

  const rawWeight = Number.isFinite(input.strokeScale) ? input.strokeScale : 1;
  const weight = Math.min(FRAME_WEIGHT_RANGE.max, Math.max(FRAME_WEIGHT_RANGE.min, rawWeight));
  const minSide = Math.min(w, h);
  const designScale = Math.min(1, minSide / 6);
  if (input.contour === "round" || input.contour === "oval") {
    const strokeMm = DEFAULT_FRAME_STROKE_MM * weight * designScale;
    const cornerMm = (style.corner_mm || 2) * designScale;
    const contourPaths = renderContourMonoFramePaths(style.id, w, h, strokeMm, cornerMm);
    if (contourPaths !== null) {
      return contourPaths.filter((p) => p.d.length > 0);
    }
  }
  const gridScale = Math.max(10, Math.ceil(24 / minSide));

  const W = w * gridScale;
  const H = h * gridScale;
  const s = Math.max(1, DEFAULT_FRAME_STROKE_MM * weight * designScale * gridScale);
  const c = Math.max(s, (style.corner_mm || 2) * designScale * gridScale);
  const invScale = 1 / gridScale;

  return framePaths(style.id, W, H, s, c).map((d) => ({
    d: scaleMonoPathToMm(d, invScale),
    fill: { slot: "primary" },
    stroke: null,
  }));
}

/** The 20 original monochrome geometric frames adapted to the unified catalog contract. */
export const UNIFIED_MONO_FRAMES: readonly UnifiedFrameEntry[] = Object.freeze(
  FRAME_STYLES.map((style) =>
    Object.freeze({
      id: style.id,
      kind: "mono" as const,
      labelKey: `assets.monoFrame.${style.id}`,
      name: style.name,
      availableInModes: ALL_MODES,
      supportsPageFrame: true,
      supportsObjectFrame: true,
      defaults: MONO_DEFAULTS,
      bicolorDefaults: MONO_BICOLOR_DEFAULTS,
      monoDefaults: MONO_DEFAULTS,
      defaultStrokeMm: DEFAULT_FRAME_STROKE_MM,
      defaultCornerMm: style.corner_mm,
      fixedCorner: Boolean(style.fixedCorner),
      render: (input: FrameRenderInput) => renderMonoFrameAsPagePaths(style, input),
    }),
  ),
);

/** The 12 original two-tone colour/bicolour adaptive page frames. */
export const UNIFIED_COLOR_FRAMES: readonly UnifiedFrameEntry[] = Object.freeze(
  FRAMES.map((frame) =>
    Object.freeze({
      ...frame,
      kind: "color" as const,
      availableInModes: COLOR_ONLY_MODES,
      supportsPageFrame: true,
      supportsObjectFrame: false,
      monoDefaults: MONO_DEFAULTS,
    }),
  ),
);

/** All 32 original frames (20 monochrome geometric + 12 two-tone colour/bicolour). */
export const UNIFIED_FRAMES: readonly UnifiedFrameEntry[] = Object.freeze([
  ...UNIFIED_MONO_FRAMES,
  ...UNIFIED_COLOR_FRAMES,
]);

const UNIFIED_FRAME_INDEX: ReadonlyMap<string, UnifiedFrameEntry> = new Map(
  UNIFIED_FRAMES.map((entry) => [entry.id, entry]),
);

const MONO_FRAME_ID_SET: ReadonlySet<string> = new Set(UNIFIED_MONO_FRAME_IDS);
const COLOR_FRAME_ID_SET: ReadonlySet<string> = new Set(UNIFIED_COLOR_FRAMES.map((f) => f.id));

export function getUnifiedFrame(id: string): UnifiedFrameEntry | undefined {
  return UNIFIED_FRAME_INDEX.get(id);
}

export function isMonoFrameId(id: string): id is UnifiedMonoFrameId {
  return MONO_FRAME_ID_SET.has(id);
}

export function isColorFrameId(id: string): boolean {
  return COLOR_FRAME_ID_SET.has(id);
}

export function isFrameAvailableInMode(
  frame: UnifiedFrameEntry,
  colorMode: UnifiedColorMode,
  scope: UnifiedFrameScope = "page",
): boolean {
  if (scope === "object" && !frame.supportsObjectFrame) return false;
  if (scope === "page" && !frame.supportsPageFrame) return false;
  return frame.availableInModes.includes(colorMode);
}

/** Lists and searches unified frames filtered by colour mode, kind, scope, and query. */
export function listUnifiedFrames(filter: UnifiedFrameFilter = {}): readonly UnifiedFrameEntry[] {
  const scope = filter.scope ?? "page";
  const terms = (filter.query ?? "").trim().toLowerCase().split(/\s+/).filter(Boolean);

  return UNIFIED_FRAMES.filter((frame) => {
    if (filter.kind !== undefined && frame.kind !== filter.kind) return false;
    if (filter.colorMode !== undefined) {
      if (!isFrameAvailableInMode(frame, filter.colorMode, scope)) return false;
    } else if (scope === "object" && !frame.supportsObjectFrame) {
      return false;
    } else if (scope === "page" && !frame.supportsPageFrame) {
      return false;
    }
    if (scope === "page" && filter.labelShape != null) {
      if (!isPageFrameStyleSupportedForLabelShape(frame.id, filter.labelShape)) return false;
    }
    if (terms.length > 0) {
      const label = filter.resolveLabel ? filter.resolveLabel(frame.labelKey) : "";
      const haystack = [frame.id, frame.name ?? "", label, frame.kind].join(" ").toLowerCase();
      if (!terms.every((term) => haystack.includes(term))) return false;
    }
    return true;
  });
}

/** Default primary/secondary colours for a frame in the given colour mode. */
export function resolveUnifiedFrameDefaults(
  frame: UnifiedFrameEntry,
  colorMode: UnifiedColorMode,
): TwoToneDefaults {
  if (colorMode === "monochrome") return frame.monoDefaults;
  if (colorMode === "bicolor_black_red") return frame.bicolorDefaults;
  return frame.defaults;
}

/**
 * Builds a valid v3 `UnifiedPageFrameSpec` for `frameId` in `colorMode`.
 * Returns `null` if `frameId` is unknown or unavailable as a page frame in `colorMode`.
 */
export function createPageFrameSpec(
  frameId: string,
  colorMode: UnifiedColorMode,
  options: { insetMm?: number; strokeScale?: number } = {},
): UnifiedPageFrameSpec | null {
  const entry = getUnifiedFrame(frameId);
  if (!entry || !isFrameAvailableInMode(entry, colorMode, "page")) return null;
  const colors = resolveUnifiedFrameDefaults(entry, colorMode);
  const insetMm =
    typeof options.insetMm === "number" && Number.isFinite(options.insetMm)
      ? Math.max(0, Math.min(50, options.insetMm))
      : 0;
  const strokeScale =
    typeof options.strokeScale === "number" && Number.isFinite(options.strokeScale)
      ? Math.max(FRAME_WEIGHT_RANGE.min, Math.min(FRAME_WEIGHT_RANGE.max, options.strokeScale))
      : 1;

  return {
    frame_id: entry.id,
    primary_color: colors.primary,
    secondary_color: colors.secondary,
    inset_mm: insetMm,
    stroke_scale: strokeScale,
  };
}
