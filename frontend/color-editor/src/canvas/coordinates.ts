import {
  type BleedEdgesMm,
  type ColorDocument,
  type ColorMode,
  computeQlBicolorGeometry,
  computeVc500wGeometry,
  defaultVc500wResolution,
  getCanvasDisplaySizeMm,
  isValidVc500wRollWidth,
  mmToPx,
  ptToMm,
  type Vc500wDeviceResolution,
} from "../model/index.ts";
import { UNIFIED_MAX_VIEWPORT_ZOOM, UNIFIED_MIN_VIEWPORT_ZOOM } from "../store/index.ts";

export const DEFAULT_SCREEN_PX_PER_MM = 4;

export interface DocumentExportGeometry {
  readonly colorMode: ColorMode;
  readonly exportWidthPx: number;
  readonly exportHeightPx: number;
  readonly baseDpi: number;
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

export interface FitViewportResult {
  readonly zoom: number;
  readonly panX: number;
  readonly panY: number;
}

export interface RulerTick {
  readonly mm: number;
  readonly major: boolean;
}

export interface RulerTickResult {
  readonly majorStepMm: number;
  readonly minorStepMm: number;
  readonly ticks: readonly RulerTick[];
}

export function mmToStagePx(mm: number, pxPerMm: number = DEFAULT_SCREEN_PX_PER_MM): number {
  return mm * pxPerMm;
}

export function stagePxToMm(px: number, pxPerMm: number = DEFAULT_SCREEN_PX_PER_MM): number {
  return px / pxPerMm;
}

export function ptToStagePx(pt: number, pxPerMm: number = DEFAULT_SCREEN_PX_PER_MM): number {
  return ptToMm(pt) * pxPerMm;
}

export function getEffectiveBleedMm(doc: ColorDocument): BleedEdgesMm {
  if (doc.color_mode === "bicolor_black_red") {
    return { top: 0, right: 0, bottom: 0, left: 0 };
  }
  if (isValidVc500wRollWidth(doc.canvas.width_mm)) {
    const geom = computeVc500wGeometry({
      rollWidthMm: doc.canvas.width_mm,
      lengthMm: doc.canvas.length_mm,
      orientation: doc.canvas.orientation,
    });
    return geom.bleedMm;
  }
  const bleed = Math.max(0, doc.canvas.bleed_mm);
  return doc.canvas.orientation === "horizontal"
    ? { top: bleed, right: 0, bottom: bleed, left: 0 }
    : { top: 0, right: bleed, bottom: 0, left: bleed };
}

export function computeDocumentExportGeometry(
  doc: ColorDocument,
  options?: {
    resolution?: Vc500wDeviceResolution;
    feedMarginDots?: number;
    printablePins?: number;
  },
): DocumentExportGeometry {
  if (doc.color_mode === "bicolor_black_red") {
    const ql = computeQlBicolorGeometry({
      lengthMm: doc.canvas.length_mm,
      orientation: doc.canvas.orientation,
      feedMarginDots: options?.feedMarginDots,
      printablePins: options?.printablePins,
    });
    const pxPerMm = mmToPx(1, ql.dpi);
    const isHorizontal = doc.canvas.orientation === "horizontal";
    const offsetXpx = isHorizontal ? 0 : (ql.exportWidthPx - mmToPx(ql.canvasWidthMm, ql.dpi)) / 2;
    const offsetYpx = isHorizontal
      ? (ql.exportHeightPx - mmToPx(ql.canvasHeightMm, ql.dpi)) / 2
      : 0;
    return {
      colorMode: "bicolor_black_red",
      exportWidthPx: ql.exportWidthPx,
      exportHeightPx: ql.exportHeightPx,
      baseDpi: ql.dpi,
      pxPerMm,
      canvasWidthMm: ql.canvasWidthMm,
      canvasHeightMm: ql.canvasHeightMm,
      bleedMm: { top: 0, right: 0, bottom: 0, left: 0 },
      offsetXpx,
      offsetYpx,
      rotateForPrint: ql.rotateForPrint,
    };
  }

  const rollWidthMm = isValidVc500wRollWidth(doc.canvas.width_mm) ? doc.canvas.width_mm : 50;
  const resolution = options?.resolution ?? defaultVc500wResolution(doc.print_prefs.mode);
  const vc = computeVc500wGeometry({
    rollWidthMm,
    lengthMm: doc.canvas.length_mm,
    orientation: doc.canvas.orientation,
    resolution,
  });
  const pxPerMm = mmToPx(1, vc.baseDpi);
  const isHorizontal = doc.canvas.orientation === "horizontal";
  const offsetXpx = isHorizontal
    ? 0
    : (vc.exportWidthPx - mmToPx(vc.canvasWidthMm, vc.baseDpi)) / 2;
  const offsetYpx = isHorizontal
    ? (vc.exportHeightPx - mmToPx(vc.canvasHeightMm, vc.baseDpi)) / 2
    : 0;

  return {
    colorMode: "full_color",
    exportWidthPx: vc.exportWidthPx,
    exportHeightPx: vc.exportHeightPx,
    baseDpi: vc.baseDpi,
    pxPerMm,
    canvasWidthMm: vc.canvasWidthMm,
    canvasHeightMm: vc.canvasHeightMm,
    bleedMm: vc.bleedMm,
    offsetXpx,
    offsetYpx,
    rotateForPrint: vc.rotateCw90ForPrint,
    wireWidthPx: vc.wireWidthPx,
    wireHeightPx: vc.wireHeightPx,
  };
}

export function computeFitViewport(params: {
  doc: ColorDocument;
  containerWidth: number;
  containerHeight: number;
  pxPerMm?: number;
  paddingPx?: number;
  rulerThicknessPx?: number;
}): FitViewportResult {
  const pxPerMm = params.pxPerMm ?? DEFAULT_SCREEN_PX_PER_MM;
  const paddingPx = params.paddingPx ?? 32;
  const ruler = params.rulerThicknessPx ?? 0;

  const display = getCanvasDisplaySizeMm(params.doc.canvas);
  const bleed = getEffectiveBleedMm(params.doc);
  const totalWidthPx = (display.widthMm + bleed.left + bleed.right) * pxPerMm;
  const totalHeightPx = (display.heightMm + bleed.top + bleed.bottom) * pxPerMm;

  const availW = Math.max(1, params.containerWidth - ruler - paddingPx * 2);
  const availH = Math.max(1, params.containerHeight - ruler - paddingPx * 2);

  const rawZoom = Math.min(availW / Math.max(1, totalWidthPx), availH / Math.max(1, totalHeightPx));
  const zoom = Math.min(UNIFIED_MAX_VIEWPORT_ZOOM, Math.max(UNIFIED_MIN_VIEWPORT_ZOOM, rawZoom));

  const labelW = display.widthMm * pxPerMm * zoom;
  const labelH = display.heightMm * pxPerMm * zoom;
  const panX = ruler + (params.containerWidth - ruler - labelW) / 2;
  const panY = ruler + (params.containerHeight - ruler - labelH) / 2;

  return { zoom, panX, panY };
}

const MAJOR_STEP_CANDIDATES = [1, 2, 5, 10, 20, 50, 100, 200] as const;

export function computeRulerTicks(
  startMm: number,
  endMm: number,
  pxPerMm: number,
  zoom: number,
  minMajorSpacingPx = 44,
): RulerTickResult {
  const screenPxPerMm = Math.max(0.01, pxPerMm * zoom);
  let majorStepMm: number = MAJOR_STEP_CANDIDATES[MAJOR_STEP_CANDIDATES.length - 1] ?? 100;
  for (const step of MAJOR_STEP_CANDIDATES) {
    if (step * screenPxPerMm >= minMajorSpacingPx) {
      majorStepMm = step;
      break;
    }
  }
  const minorStepMm = majorStepMm >= 10 ? majorStepMm / 5 : majorStepMm / 2;

  const firstIndex = Math.floor(startMm / minorStepMm);
  const lastIndex = Math.ceil(endMm / minorStepMm);
  const ticks: RulerTick[] = [];

  for (let i = firstIndex; i <= lastIndex; i++) {
    const mm = Number((i * minorStepMm).toFixed(6));
    if (mm < startMm - 1e-6 || mm > endMm + 1e-6) continue;
    const majorRatio = mm / majorStepMm;
    const isMajor = Math.abs(majorRatio - Math.round(majorRatio)) < 1e-4;
    ticks.push({ mm, major: isMajor });
  }

  return { majorStepMm, minorStepMm, ticks };
}
