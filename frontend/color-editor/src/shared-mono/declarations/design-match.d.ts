import type { NativePieceGeometry, PrintModeProfile } from "../types/print.ts";

/** Computes native piece target dimensions; throws an Error when `piece` or `profile` is invalid or out of range. */
export declare function nativePieceGeometry(
  piece: { width: number; height: number },
  profile: PrintModeProfile | null | undefined,
): NativePieceGeometry;

/** Pads a rendered monochrome PNG to `geometry`; throws an Error on invalid input or missing canvas support. */
export declare function padMonochromePage(
  result: { readonly png_base64: string },
  geometry: NativePieceGeometry,
): Promise<string>;

export declare function mountDesignMatch(options: Record<string, unknown>): {
  isOpen: () => boolean;
  refreshIfOpen: () => void;
  reset: () => void;
  clearSelection: () => void;
  selected: () => unknown;
  validateSelected: () => unknown;
};
