export declare const DEFAULT_BG_TOLERANCE: number;

/** Removes border-connected background pixels into a new RGBA buffer; throws an Error on invalid buffer/dimensions. */
export declare function removeBorderBackground(
  rgba: Uint8ClampedArray,
  width: number,
  height: number,
  options?: { tolerance?: number },
): {
  data: Uint8ClampedArray;
  removed: number;
  background: [number, number, number] | null;
};

export declare function getKeyedImageCanvas(
  image: HTMLImageElement | ImageBitmap | HTMLCanvasElement,
  sourceKey?: string,
  options?: { sx?: number; sy?: number; sw?: number; sh?: number },
): HTMLCanvasElement;
