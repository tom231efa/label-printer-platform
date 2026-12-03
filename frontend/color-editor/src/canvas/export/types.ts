import type {
  BicolorImageMode,
  BleedEdgesMm,
  LabelShape,
  MonoImageSettings,
  SequenceSpec,
  UnifiedColorMode,
  Vc500wDeviceResolution,
} from "../../model/index.ts";
import type {
  MonoBarcodeSpec,
  MonoDataView,
  OutputPlanLimits,
  OutputRangeOptions,
  PrintCapabilities,
  PrintModeProfile,
  PrintPlan,
  SymbolLibrary,
} from "../../shared-mono/index.ts";
import type { CanvasAssetRegistry } from "../asset-registry.ts";
import type { AssetImageLoader, DecodedImageSource, ImageCache } from "../image-cache.ts";
import type { MonoBridgeApiFn } from "../mono-bridge/index.ts";

export type UnifiedExportFormat = "png" | "pdf" | "json";

export type UnifiedExportShapeMode = "none" | "clip" | "outline";

export type UnifiedPdfColorMode = "monochrome" | "color" | "bicolor_black_red" | "full_color";

export type UnifiedPdfOrientation = "landscape" | "portrait";

/**
 * Monochrome rasterization response returned by `POST /api/images/monochrome`.
 */
export interface UnifiedMonochromeImageResult {
  readonly png_base64: string;
  readonly width: number;
  readonly height: number;
  readonly threshold_used?: number;
  readonly black_ratio: number;
  readonly elapsed_ms?: number;
  readonly warnings?: readonly string[];
}

export interface UnifiedExportPdfPage {
  readonly png_base64: string;
  readonly width_mm: number;
  readonly height_mm: number;
  readonly label_shape?: LabelShape;
  readonly orientation?: UnifiedPdfOrientation;
  readonly upright_bitmap?: boolean;
  readonly clip_to_shape?: boolean;
  readonly draw_outline?: boolean;
}

export interface UnifiedExportPdfRequest {
  readonly pages: readonly UnifiedExportPdfPage[];
  readonly title: string;
  readonly color_mode: UnifiedPdfColorMode;
  readonly label_shape?: LabelShape;
  readonly orientation?: UnifiedPdfOrientation;
  readonly upright_bitmap?: boolean;
  readonly clip_to_shape?: boolean;
  readonly draw_outline?: boolean;
}

export interface UnifiedExportPdfResponse {
  readonly pdf_base64: string;
  readonly pages: number;
}

/**
 * Structural host-service dependency contract injected into the offline exporter.
 * Intentionally avoids importing from `host/` to satisfy the `canvas-no-host` layering rule
 * while remaining structurally assignable from `UnifiedHostApiClient`.
 */
export interface UnifiedExportServices {
  /** Low-level API bridge used by `mono-bridge` (`/api/barcodes`, `/api/images/monochrome`). */
  readonly api?: MonoBridgeApiFn;
  /** Calls `POST /api/images/monochrome` to convert an RGBA PNG into 1-bit monochrome PNG. */
  readonly convertMonochromeImage?: (
    payloadBase64: string,
    settings?: Partial<MonoImageSettings>,
  ) => Promise<UnifiedMonochromeImageResult>;
  /** Calls `POST /api/export/pdf` with `color_mode` (`monochrome` / `bicolor_black_red` / `full_color`). */
  readonly exportPdf?: (input: UnifiedExportPdfRequest) => Promise<UnifiedExportPdfResponse>;
  /** Calls `POST /api/barcodes` to generate a barcode PNG bitmap. */
  readonly generateBarcode?: (body: Record<string, unknown>) => Promise<Record<string, unknown>>;
  /** Optional shared image cache for `asset_id` lookup. */
  readonly imageCache?: ImageCache;
  /** Optional asset loader (`GET /api/editor/assets/:id`) for uncached `asset_id` images. */
  readonly imageLoader?: AssetImageLoader;
  /** Optional decoder for inline data-URL images (`inline_source` / barcode bitmaps). */
  readonly inlineImageLoader?: (source: string) => Promise<DecodedImageSource>;
  /** Built-in vector asset registry (stickers, patterns, page frames). */
  readonly assets?: CanvasAssetRegistry;
  /** Preloaded monochrome symbol library (`web/symbols-*.json`). */
  readonly symbolLibrary?: SymbolLibrary | null;
  /** Lazy symbol library loader invoked only when a document contains visible `symbol` objects. */
  readonly loadSymbolLibrary?: () => Promise<SymbolLibrary>;
  /** Barcode symbology metadata catalog from `GET /api/barcodes`. */
  readonly barcodeTypes?: MonoBarcodeSpec[];
}

/**
 * Tiling configuration defining tile grid dimensions, overlap, and optional 1-based tile subset
 * (grid geometry matches `web/editor-layouts.js::tileGeometry`).
 */
export interface UnifiedTilingConfig {
  readonly enabled: boolean;
  readonly width_mm: number;
  readonly height_mm: number;
  readonly overlap_mm?: number;
  /** 1-based tile indices to export; `null` or `undefined` exports every tile in row-major order. */
  readonly selected_tiles?: readonly number[] | null;
}

/** Pre-resolved barcode bitmap & target-DPI dimensions shared across crop and render passes. */
export interface PreloadedExportBarcode {
  readonly image: DecodedImageSource;
  readonly effectiveScale: number;
  readonly widthPx: number;
  readonly heightPx: number;
  readonly headDpi: number;
  readonly feedDpi: number;
  readonly exceedsCanvas?: boolean;
}

/**
 * Device / resolution target specification shared across monochrome, bicolor, and full-color exports.
 */
export interface UnifiedExportTargetSpec {
  /** Native printer capability metadata (monochrome native print & margin split). */
  readonly capabilities?: PrintCapabilities | null;
  /** Active native print mode profile (DPI, printable height, margin dots). */
  readonly profile?: PrintModeProfile | null;
  /** Explicit device feed margin setting in mm (for legacy docs without `margins_mm`). */
  readonly settingsMarginMm?: number | null;
  /**
   * Physical printable-boundary context decoupled from device-resolution rendering toggles.
   * When provided, bounds warning checks still evaluate physical hardware margins / printable
   * pins even if `useDeviceResolution` is disabled for pixel export.
   */
  readonly boundsCapabilities?: PrintCapabilities | null;
  readonly boundsProfile?: PrintModeProfile | null;
  readonly boundsSettingsMarginMm?: number | null;
  /** Explicit feed-axis DPI override (monochrome). */
  readonly feed_dpi?: number;
  /** Explicit printhead-axis DPI override (monochrome). */
  readonly head_dpi?: number;
  /** Explicit dots-per-mm override (upright bitmap devices). */
  readonly dots_per_mm?: number | null;
  /** Full-color VC-500W print resolution override (`crosswebDpi`, `lpi`). */
  readonly resolution?: Vc500wDeviceResolution;
  /** Bicolor QL printable pin count override (default 696). */
  readonly printablePins?: number;
  /** Bicolor QL feed margin dots override. */
  readonly feedMarginDots?: number;
  /** Explicit DPI override for custom-sized color/bicolor exports. */
  readonly dpiOverride?: number;
  /** Whether to include bleed edges on `full_color` exports (defaults to `true`). */
  readonly includeBleed?: boolean;
  /** When true, exports exact canvas bounds without device roll centering/bleed (e.g. selected-only PNG). */
  readonly exactCanvasBounds?: boolean;
  /** Whether to apply black/red bicolor separation (defaults to `true` for `bicolor_black_red`). */
  readonly simulateBicolor?: boolean;
  /** Global bicolor separation algorithm override (`threshold` vs `dither`). */
  readonly bicolorMode?: BicolorImageMode;
  /** Explicit horizontal mirror override; defaults to `false` for native profile and `doc.mirror_output` otherwise. */
  readonly mirrorOutput?: boolean;
  /**
   * When true on a portrait document rotated to landscape tape orientation for a backend that
   * applies horizontal `FlipX`, rotates the pre-mirror landscape bitmap 180° (mono `-90° -> +90°`)
   * so backend `FlipX` matches the horizontally mirrored portrait canvas 1:1.
   */
  readonly compensatePortraitRotationForBackendMirror?: boolean;
  /** Tiling specification for multi-tile poster/split output. */
  readonly tiling?: UnifiedTilingConfig | null;
  /** Allow automatic feed-length adjustment per row (`length_mode === "auto"` or `autoRowLength`). */
  readonly allowAutoLength?: boolean;
  /** Force automatic feed-length recalculation for each data row. */
  readonly autoRowLength?: boolean;
  /** When true (default for monochrome when service is present), rasterizes via `/api/images/monochrome`. */
  readonly rasterizeMonochrome?: boolean;
  /** When true (default when native `profile` is present), pads monochrome PNG height to `printable_height_points`. */
  readonly enforceNativePadding?: boolean;
  /** Draft rendering suppresses strict text-overflow/missing-symbol throws and collects warnings instead. */
  readonly draft?: boolean;
  /** Optional screen oversampling scale (>= 1) for monochrome preview rendering. */
  readonly viewScale?: number;
  /** Whether to encode the output canvas to base64 PNG (defaults to `true`). */
  readonly encodePng?: boolean;
  /** Optional PNG shape export mode (`"none"` default preserves pixel-parity rectangular output). */
  readonly shapeMode?: UnifiedExportShapeMode;
  /** Optional clip-to-shape switch for PNG/PDF export. */
  readonly clipToShape?: boolean;
  /** Optional draw-shape-outline switch for PNG/PDF export. */
  readonly drawOutline?: boolean;
  /** Optional explicit `LabelShape` override for PNG/PDF shape export; defaults to `profile` -> `doc.canvas.label_shape`. */
  readonly labelShape?: LabelShape | null;
  /** Skip re-running auto-fit (when batch pipeline has already resolved auto-fit for the page). */
  readonly skipAutoFit?: boolean;
  /** Optional pre-fetched target-resolution barcodes reused across selection crop & render. */
  readonly preloadedBarcodes?: ReadonlyMap<string, PreloadedExportBarcode> | null;
  /** Abort signal for async asset loading. */
  readonly signal?: AbortSignal;
}

export interface UnifiedExportGeometry {
  readonly colorMode: UnifiedColorMode;
  readonly exportWidthPx: number;
  readonly exportHeightPx: number;
  readonly baseDpi: number;
  readonly feedDpi: number;
  readonly headDpi: number;
  readonly dotsPerMm: number | null;
  readonly pxPerMm: number;
  readonly canvasWidthMm: number;
  readonly canvasHeightMm: number;
  readonly bleedMm: BleedEdgesMm;
  readonly offsetXpx: number;
  readonly offsetYpx: number;
  readonly rotateForPrint: boolean;
  readonly wireWidthPx?: number;
  readonly wireHeightPx?: number;
}

export interface UnifiedPageDataContext {
  readonly row?: Record<string, string>;
  readonly sequence?: SequenceSpec | null;
  readonly index?: number;
  readonly now?: Date;
}

export interface UnifiedPageExportResult {
  readonly canvas: HTMLCanvasElement;
  readonly pngBase64: string | null;
  readonly monochromePngBase64: string | null;
  readonly widthPx: number;
  readonly heightPx: number;
  readonly widthMm: number;
  readonly heightMm: number;
  readonly colorMode: UnifiedColorMode;
  readonly geometry: UnifiedExportGeometry;
  readonly warnings: readonly string[];
  readonly monochrome: UnifiedMonochromeImageResult | null;
}

export interface UnifiedPreparedPage {
  readonly pngBase64: string;
  readonly widthPx: number;
  readonly heightPx: number;
  readonly widthMm: number;
  readonly heightMm: number;
  readonly finalLengthMm: number;
  readonly deviceMarginMm: number;
  readonly hasDeviceMargin: boolean;
  readonly tileNumber: number;
  readonly totalTiles: number;
  readonly displayRowIndex: number;
  readonly sourceIndex: number;
  readonly copyNumber: number;
  readonly totalRecordCopies: number;
  readonly blackRatio: number | null;
}

export interface UnifiedBatchExportResult {
  readonly colorMode: UnifiedColorMode;
  readonly jobNow: Date;
  readonly pages: readonly UnifiedPreparedPage[];
  readonly warnings: readonly string[];
  readonly deviceMarginDots: number | null;
  readonly deviceMarginMm: number | null;
  readonly plan: PrintPlan;
  readonly nextSequence: SequenceSpec | null;
}

export interface UnifiedBatchPlanInput {
  /** Prebuilt print plan (takes precedence over `dataView`/`rangeOptions` when provided). */
  readonly plan?: PrintPlan | null;
  /** Filtered/sorted dataset view from `editorDataModel.buildDataView`. */
  readonly dataView?: MonoDataView | null;
  /** Range, copies, copies_column, and serial_count controls. */
  readonly rangeOptions?: OutputRangeOptions;
  /** Page and copy safety limits (`max_source_pages`, `max_copies`, `max_output_pages`). */
  readonly limits?: OutputPlanLimits;
  /** Sequence config override (defaults to `doc.sequence`). */
  readonly sequence?: SequenceSpec | null;
  /** Fallback single-row context used when no dataset view is attached. */
  readonly currentRow?: Record<string, string>;
  /** Fallback 0-based preview row / serial index when no dataset view is attached. */
  readonly currentIndex?: number;
  /** Optional explicit timestamp frozen across all pages in the batch. */
  readonly now?: Date;
  /** Optional progress callback `(completedUnique, totalUnique)`. */
  readonly onProgress?: (completed: number, total: number) => void;
}

export interface UnifiedExportDialogOptions {
  readonly format: UnifiedExportFormat;
  readonly selectedOnly: boolean;
  readonly useDeviceResolution: boolean;
  readonly includeBleed: boolean;
  readonly bicolorDither: boolean;
  readonly clipToShape?: boolean;
  readonly drawOutline?: boolean;
  readonly shapeMode?: UnifiedExportShapeMode;
}

export interface UnifiedPngExportResult {
  readonly blob: Blob;
  readonly filename: string;
  readonly widthPx: number;
  readonly heightPx: number;
  readonly widthMm: number;
  readonly heightMm: number;
  readonly colorMode: UnifiedColorMode;
  readonly warnings: readonly string[];
}

export interface UnifiedPdfExportResult {
  readonly blob: Blob;
  readonly filename: string;
  readonly pageCount: number;
  readonly colorMode: UnifiedColorMode;
  readonly pdfColorMode: UnifiedPdfColorMode;
  readonly warnings: readonly string[];
}

export interface UnifiedJsonExportResult {
  readonly blob: Blob;
  readonly json: string;
  readonly filename: string;
}
