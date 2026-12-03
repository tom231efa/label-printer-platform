import type { MonoBarcodeSpec, MonoDocument, MonoObject, MonoSequence } from "../types/document.ts";
import type { CanvasRasterGeometry, EditorViewScaleResult } from "../types/layout.ts";
import type { NativeApiFn } from "../types/print.ts";

export declare const CSS_PX_PER_MM: number;
export declare const EDITOR_MAX_VIEW_SIDE: number;
export declare const EDITOR_MAX_VIEW_PIXELS: number;
export declare const EDITOR_INTERACTIVE_MAX_SIDE: number;
export declare const EDITOR_INTERACTIVE_MAX_PIXELS: number;

export declare function loadImage(source: string): Promise<HTMLImageElement>;

export declare function rasterGeometry(
  doc: Pick<MonoDocument, "width_mm" | "height_mm" | "dpi">,
  options?: {
    feed_dpi?: number;
    head_dpi?: number;
    dots_per_mm?: number | null;
  },
): CanvasRasterGeometry;

export declare function editorViewScale(
  doc: Pick<MonoDocument, "width_mm" | "height_mm" | "dpi">,
  options?: {
    zoom?: number;
    devicePixelRatio?: number;
    feed_dpi?: number;
    head_dpi?: number;
    maxSide?: number;
    maxPixels?: number;
  },
): EditorViewScaleResult;

export declare function watchDevicePixelRatio(
  onDprChange: (dpr: number) => void,
  win?: Window | null,
): () => void;

export declare function renderDocument(
  doc: MonoDocument,
  options?: {
    api?: NativeApiFn;
    row?: Record<string, unknown>;
    sequence?: MonoSequence | null;
    index?: number;
    now?: Date;
    draft?: boolean;
    mirror_output?: boolean;
    feed_dpi?: number;
    head_dpi?: number;
    dots_per_mm?: number | null;
    viewScale?: number;
    encodePng?: boolean;
    barcodeTypes?: readonly MonoBarcodeSpec[];
    [key: string]: unknown;
  },
): Promise<{
  canvas: HTMLCanvasElement;
  png_base64: string | null;
  width: number;
  height: number;
  feed_dpi: number;
  head_dpi: number;
  warnings: string[];
}>;

export declare function hitObject(
  doc: MonoDocument,
  point: { x: number; y: number },
): MonoObject | undefined;

export declare function clientToDocumentPoint(
  clientX: number,
  clientY: number,
  rect: { left: number; top: number; width: number; height: number },
  doc: Pick<MonoDocument, "width_mm" | "height_mm" | "mirror_output">,
): { x: number; y: number } | null;

export declare function createCanvasEditor(options: Record<string, unknown>): unknown;
