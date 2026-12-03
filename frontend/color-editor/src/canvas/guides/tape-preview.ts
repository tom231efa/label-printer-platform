import { t } from "../../i18n/index.ts";
import type { UnifiedColorMode } from "../../model/index.ts";
import { type OverlayPalette, overlayPalette } from "../../shared-mono/editor-overlay-palette.ts";
import {
  DEFAULT_TAPE_PREVIEW,
  resolveTapePreview,
  type TapePreviewState,
  tintMonochromeBuffer,
} from "../../shared-mono/editor-tape-preview.ts";
import { createOffscreenCanvas } from "../image-processing.ts";

export type TapePreviewPresetId =
  | "white_black"
  | "black_white"
  | "yellow_black"
  | "red_white"
  | "blue_white"
  | "green_white"
  | "clear_black"
  | "clear_white"
  | "black_gold";

export interface TapePreviewPreset {
  readonly id: TapePreviewPresetId;
  readonly labelKey: string;
  readonly tapeRgb: string;
  readonly inkRgb: string;
  readonly finish: "plain" | "clear" | "matte_clear" | "metallic";
}

export const TAPE_PREVIEW_PRESETS: readonly TapePreviewPreset[] = [
  {
    id: "white_black",
    labelKey: "canvas.tapePreview.whiteBlack",
    tapeRgb: "#FFFFFF",
    inkRgb: "#000000",
    finish: "plain",
  },
  {
    id: "black_white",
    labelKey: "canvas.tapePreview.blackWhite",
    tapeRgb: "#141414",
    inkRgb: "#FFFFFF",
    finish: "plain",
  },
  {
    id: "yellow_black",
    labelKey: "canvas.tapePreview.yellowBlack",
    tapeRgb: "#FFD400",
    inkRgb: "#000000",
    finish: "plain",
  },
  {
    id: "red_white",
    labelKey: "canvas.tapePreview.redWhite",
    tapeRgb: "#D62828",
    inkRgb: "#FFFFFF",
    finish: "plain",
  },
  {
    id: "blue_white",
    labelKey: "canvas.tapePreview.blueWhite",
    tapeRgb: "#1D4ED8",
    inkRgb: "#FFFFFF",
    finish: "plain",
  },
  {
    id: "green_white",
    labelKey: "canvas.tapePreview.greenWhite",
    tapeRgb: "#15803D",
    inkRgb: "#FFFFFF",
    finish: "plain",
  },
  {
    id: "clear_black",
    labelKey: "canvas.tapePreview.clearBlack",
    tapeRgb: "#FFFFFF",
    inkRgb: "#000000",
    finish: "clear",
  },
  {
    id: "clear_white",
    labelKey: "canvas.tapePreview.clearWhite",
    tapeRgb: "#FFFFFF",
    inkRgb: "#FFFFFF",
    finish: "clear",
  },
  {
    id: "black_gold",
    labelKey: "canvas.tapePreview.blackGold",
    tapeRgb: "#141414",
    inkRgb: "#D4AF37",
    finish: "metallic",
  },
];

export interface TapePreviewInput {
  readonly enabled?: boolean;
  readonly presetId?: TapePreviewPresetId | null;
  readonly tapeRgb?: string | null;
  readonly inkRgb?: string | null;
  readonly finish?: string | null;
  readonly label?: string | null;
  readonly look?: Record<string, unknown> | null;
  readonly printer?: Record<string, unknown> | null;
  readonly capabilities?: Record<string, unknown> | null;
}

function isResolvedTapePreviewState(
  value: TapePreviewInput | TapePreviewState,
): value is TapePreviewState {
  return (
    "active" in value &&
    typeof value.active === "boolean" &&
    "darkSurface" in value &&
    typeof value.darkSurface === "boolean" &&
    "tapeRgb" in value &&
    typeof value.tapeRgb === "string" &&
    "inkRgb" in value &&
    typeof value.inkRgb === "string"
  );
}

/**
 * Resolves the screen-only consumable tape & ink preview palette for a unified document.
 * Only applies in monochrome mode so full-color and bicolor artwork stays faithful.
 */
export function resolveUnifiedTapePreview(
  input: TapePreviewInput | TapePreviewState | null | undefined,
  colorMode: UnifiedColorMode,
): TapePreviewState {
  if (!input || colorMode !== "monochrome") {
    return DEFAULT_TAPE_PREVIEW;
  }
  if (isResolvedTapePreviewState(input)) {
    return input.active ? input : DEFAULT_TAPE_PREVIEW;
  }
  if (input.enabled === false) {
    return DEFAULT_TAPE_PREVIEW;
  }

  let resolvedLook: Record<string, unknown> | null = input.look ?? null;
  let explicitLabel = input.label ?? "";

  if (!resolvedLook && input.presetId) {
    const preset = TAPE_PREVIEW_PRESETS.find((item) => item.id === input.presetId);
    if (preset) {
      explicitLabel = explicitLabel || t(preset.labelKey);
      resolvedLook = {
        kind: "tape",
        width_mm: 24,
        tape: { rgb: preset.tapeRgb, finish: preset.finish, name: explicitLabel },
        text: { rgb: preset.inkRgb, name: "" },
      };
    }
  } else if (!resolvedLook && (input.tapeRgb || input.inkRgb)) {
    resolvedLook = {
      kind: "tape",
      width_mm: 24,
      tape: input.tapeRgb
        ? { rgb: input.tapeRgb, finish: input.finish ?? "plain", name: explicitLabel }
        : null,
      text: input.inkRgb ? { rgb: input.inkRgb, name: "" } : null,
    };
  }

  const state = resolveTapePreview({
    enabled: true,
    look: resolvedLook,
    printer: (input.printer ?? null) as unknown as Parameters<
      typeof resolveTapePreview
    >[0] extends infer O
      ? O extends { printer?: infer P }
        ? P
        : never
      : never,
    capabilities: (input.capabilities ?? null) as unknown as Parameters<
      typeof resolveTapePreview
    >[0] extends infer O
      ? O extends { capabilities?: infer C }
        ? C
        : never
      : never,
  });

  if (explicitLabel && !state.label) {
    return { ...state, label: explicitLabel };
  }
  return state;
}

/** Returns overlay guide/grid/selection colors adapted for light or dark tape backgrounds. */
export function getUnifiedOverlayPalette(preview: TapePreviewState | null): OverlayPalette {
  return overlayPalette(preview);
}

/**
 * Produces a tinted offscreen monochrome preview canvas using shared-mono's exact
 * `tintMonochromeBuffer` pixel mapper (white -> tape ground / clear checker, black -> ink color).
 */
export function renderTapePreviewCanvas(
  sourceCanvas: HTMLCanvasElement,
  preview: TapePreviewState,
  cssWidth?: number,
): HTMLCanvasElement | null {
  if (!preview.active) return null;
  const width = Math.trunc(sourceCanvas.width);
  const height = Math.trunc(sourceCanvas.height);
  if (width < 1 || height < 1) return null;

  const sourceCtx = sourceCanvas.getContext("2d", { willReadFrequently: true });
  if (!sourceCtx || typeof sourceCtx.getImageData !== "function") return null;

  const targetCanvas = createOffscreenCanvas(width, height);
  const targetCtx = targetCanvas?.getContext("2d");
  if (!targetCanvas || !targetCtx || typeof targetCtx.putImageData !== "function") {
    return null;
  }

  const imageData = sourceCtx.getImageData(0, 0, width, height);
  const cellPx =
    cssWidth !== undefined && Number.isFinite(cssWidth) && cssWidth > 0
      ? Math.max(4, Math.round((8 * width) / cssWidth))
      : 8;
  const tinted = tintMonochromeBuffer(imageData.data, width, height, preview, { cellPx });
  imageData.data.set(tinted);
  targetCtx.putImageData(imageData, 0, 0);
  return targetCanvas;
}
