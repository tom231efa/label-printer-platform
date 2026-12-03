import type { OverlayPalette, TapePreviewState } from "../types/supply.ts";

export declare function parseHexRgb(
  hex: string | null | undefined,
): [number, number, number] | null;
export declare function rgbLuminance(rgb: readonly [number, number, number]): number;
export declare function overlayPalette(preview?: TapePreviewState | null): OverlayPalette;
