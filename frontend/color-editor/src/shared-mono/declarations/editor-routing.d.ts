import type { PoolPrinterSummary } from "../types/print.ts";
import type {
  ColorCapability,
  ColorMode,
  EditorHashParams,
  EditorKind,
  EditorRouteTarget,
  MonoPrinterSupport,
} from "../types/supply.ts";

export declare const COLOR_CAPABILITY: Readonly<{
  FULL_COLOR: "full_color_rgb24";
  BICOLOR: "bicolor_black_red";
  MONOCHROME: "monochrome_1bit";
}>;

export declare const COLOR_MODES: readonly ColorMode[];

export declare function printerColorCapability(
  printer: PoolPrinterSummary | null | undefined,
): ColorCapability;

export declare function colorModeForCapability(
  capability: ColorCapability | string | null | undefined,
): ColorMode | null;

export declare function canOpenPrinterInEditor(
  printer: PoolPrinterSummary | null | undefined,
): boolean;

export declare function buildEditorHash(editor: EditorKind, options?: EditorHashParams): string;

export declare function parseEditorHashParams(query?: string): EditorHashParams;

export declare function editorRouteForPrinter(
  printer: PoolPrinterSummary | null | undefined,
  options?: { startNew?: boolean },
): EditorRouteTarget;

export declare function editorRouteForNewLabel(
  printers?: PoolPrinterSummary[],
  options?: { preferredPrinterId?: string | null },
): EditorRouteTarget;

export declare function editorForDocument(docOrRecord: unknown): EditorKind;

export declare function editorRouteForRecovery(
  request: Record<string, unknown> | null | undefined,
  printer?: PoolPrinterSummary | null,
): EditorRouteTarget;

export declare function preferredMonoPrinter(
  printers?: PoolPrinterSummary[],
): PoolPrinterSummary | null;

export declare function monoEditorPrinterSupport(
  printer: PoolPrinterSummary | null | undefined,
): MonoPrinterSupport;

export declare function monoPrinterOptionLabel(
  printer: PoolPrinterSummary | null | undefined,
  baseLabel: string,
): string;
