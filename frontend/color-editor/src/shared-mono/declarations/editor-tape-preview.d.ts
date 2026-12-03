import type { PoolPrinterSummary, PrintCapabilities } from "../types/print.ts";
import type { SupplyLook, TapePreviewState } from "../types/supply.ts";

export declare const DEFAULT_TAPE_PREVIEW: Readonly<TapePreviewState>;

export declare function resolveTapePreview(options?: {
  printer?: PoolPrinterSummary | null;
  capabilities?: PrintCapabilities | null;
  look?: SupplyLook | Record<string, unknown> | null;
  enabled?: boolean;
}): TapePreviewState;

/** Tints a monochrome RGBA buffer using `preview` colors into a new array; throws an Error on invalid buffer/dimensions. */
export declare function tintMonochromeBuffer(
  rgba: Uint8ClampedArray,
  width: number,
  height: number,
  preview: TapePreviewState,
  options?: { cellPx?: number },
): Uint8ClampedArray;

export declare function paintCanvasWithTapePreview(
  targetCanvas: HTMLCanvasElement,
  sourceCanvas: HTMLCanvasElement,
  preview: TapePreviewState,
  options?: { cssWidth?: number | null },
): void;
