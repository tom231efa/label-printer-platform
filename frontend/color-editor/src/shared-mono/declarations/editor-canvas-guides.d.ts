import type { MonoDocument, MonoGuide, MonoRectBox } from "../types/document.ts";
import type { GuideDropResult, GuideResizeSnapResult, GuideSnapResult } from "../types/layout.ts";
import type { OverlayPalette } from "../types/supply.ts";

export interface PreviewGuide {
  id?: string | null;
  axis: "x" | "y";
  pos_mm: number;
  inside?: boolean;
}

export declare const MAX_GUIDES: number;

/** Validates `doc.guides` and `doc.guides_locked`; throws an Error when invalid. */
export declare function validateDocumentGuides(doc: Partial<MonoDocument>): void;

export declare function hitGuide(
  guides: MonoGuide[] | null | undefined,
  point: { x: number; y: number },
  thresholdMm: number,
): MonoGuide | null;

export declare function hitRulerGuide(
  guides: MonoGuide[] | null | undefined,
  axis: "x" | "y",
  posMm: number,
  thresholdMm: number,
): MonoGuide | null;

export declare function snapRectToGuides(
  rect: MonoRectBox,
  guides: MonoGuide[] | null | undefined,
  thresholdMm: number,
): GuideSnapResult;

export declare function snapResizeDeltaToGuides(
  bounds: MonoRectBox,
  corner: string,
  dx: number,
  dy: number,
  guides: MonoGuide[] | null | undefined,
  thresholdMm: number,
  options?: { proportional?: boolean },
): GuideResizeSnapResult;

/** Resolves dropping a guide from a ruler or canvas; throws an Error when adding exceeds `MAX_GUIDES`. */
export declare function resolveGuideDrop(
  guides: MonoGuide[] | null | undefined,
  options: {
    id?: string | null;
    axis: "x" | "y";
    posMm: number;
    maxMm: number;
    createId?: () => string;
  },
): GuideDropResult;

export declare function drawGuidesOverlay(
  ctx: CanvasRenderingContext2D,
  doc: MonoDocument,
  options: {
    factor: number;
    visible?: boolean;
    previewGuide?: PreviewGuide | null;
    activeGuides?: MonoGuide[];
    palette?: OverlayPalette | null;
  },
): void;

export declare function drawRulerGuideMarkers(
  ctx: CanvasRenderingContext2D,
  doc: MonoDocument,
  options: {
    vertical?: boolean;
    factor: number;
    visible?: boolean;
    previewGuide?: PreviewGuide | null;
    palette?: OverlayPalette | null;
  },
): void;

export declare function attachRulerGuideDrag(options: Record<string, unknown>): () => void;
