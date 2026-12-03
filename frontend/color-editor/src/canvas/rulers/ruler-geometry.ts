import {
  type LengthUnit,
  MM_PER_INCH,
  mmToUnit,
  unitSuffix,
} from "../../shared-mono/editor-page.ts";

export const UNIFIED_RULER_THICKNESS_PX = 24;

export interface UnifiedRulerTick {
  readonly mm: number;
  readonly major: boolean;
  readonly label: string;
}

export interface UnifiedRulerTickResult {
  readonly unit: LengthUnit;
  readonly majorStepMm: number;
  readonly minorStepMm: number;
  readonly ticks: readonly UnifiedRulerTick[];
}

const MM_MAJOR_STEPS = [1, 2, 5, 10, 20, 50, 100, 200] as const;
const INCH_MAJOR_STEPS = [0.125, 0.25, 0.5, 1, 2, 5, 10] as const;
const MAX_TICKS = 2000;

function formatZeroClean(value: number, maxDecimals: number): string {
  const rounded = Number(value.toFixed(maxDecimals));
  return String(Object.is(rounded, -0) ? 0 : rounded);
}

/**
 * Computes ruler tick positions (in document millimetres) across an arbitrary visible
 * viewport range `[startMm, endMm]` in either millimetres or inches.
 */
export function computeUnifiedRulerTicks(params: {
  readonly startMm: number;
  readonly endMm: number;
  readonly pxPerMm: number;
  readonly zoom: number;
  readonly unit?: LengthUnit;
  readonly minMajorSpacingPx?: number;
}): UnifiedRulerTickResult {
  const unit: LengthUnit = params.unit === "in" ? "in" : "mm";
  const minMajorSpacingPx = params.minMajorSpacingPx ?? 44;
  const screenPxPerMm = Math.max(0.01, params.pxPerMm * params.zoom);
  const startMm = Math.min(params.startMm, params.endMm);
  const endMm = Math.max(params.startMm, params.endMm);

  if (unit === "in") {
    let majorStepIn: number = INCH_MAJOR_STEPS[INCH_MAJOR_STEPS.length - 1] ?? 10;
    for (const candidate of INCH_MAJOR_STEPS) {
      if (candidate * MM_PER_INCH * screenPxPerMm >= minMajorSpacingPx) {
        majorStepIn = candidate;
        break;
      }
    }
    const subdivisions = majorStepIn >= 5 ? 5 : majorStepIn === 0.125 ? 2 : 4;
    const minorStepIn = majorStepIn / subdivisions;
    const majorStepMm = majorStepIn * MM_PER_INCH;
    const minorStepMm = minorStepIn * MM_PER_INCH;

    const startIn = startMm / MM_PER_INCH;
    const endIn = endMm / MM_PER_INCH;
    const firstIdx = Math.floor(startIn / minorStepIn);
    const lastIdx = Math.min(firstIdx + MAX_TICKS, Math.ceil(endIn / minorStepIn));
    const ticks: UnifiedRulerTick[] = [];

    for (let i = firstIdx; i <= lastIdx; i++) {
      const inches = Number((i * minorStepIn).toFixed(6));
      const mm = Number((inches * MM_PER_INCH).toFixed(6));
      if (mm < startMm - 1e-6 || mm > endMm + 1e-6) continue;
      const majorRatio = inches / majorStepIn;
      const major = Math.abs(majorRatio - Math.round(majorRatio)) < 1e-4;
      ticks.push({
        mm,
        major,
        label: major ? `${formatZeroClean(inches, 3)}"` : "",
      });
    }

    return { unit, majorStepMm, minorStepMm, ticks };
  }

  let majorStepMm: number = MM_MAJOR_STEPS[MM_MAJOR_STEPS.length - 1] ?? 200;
  for (const candidate of MM_MAJOR_STEPS) {
    if (candidate * screenPxPerMm >= minMajorSpacingPx) {
      majorStepMm = candidate;
      break;
    }
  }
  const minorStepMm = majorStepMm >= 5 ? majorStepMm / 5 : majorStepMm / 2;
  const firstIdx = Math.floor(startMm / minorStepMm);
  const lastIdx = Math.min(firstIdx + MAX_TICKS, Math.ceil(endMm / minorStepMm));
  const ticks: UnifiedRulerTick[] = [];

  for (let i = firstIdx; i <= lastIdx; i++) {
    const mm = Number((i * minorStepMm).toFixed(6));
    if (mm < startMm - 1e-6 || mm > endMm + 1e-6) continue;
    const majorRatio = mm / majorStepMm;
    const major = Math.abs(majorRatio - Math.round(majorRatio)) < 1e-4;
    ticks.push({
      mm,
      major,
      label: major ? formatZeroClean(mm, 2) : "",
    });
  }

  return { unit, majorStepMm, minorStepMm, ticks };
}

/** Maps a document coordinate (mm) to stage-container screen pixels along an axis. */
export function docMmToStageScreenPx(params: {
  readonly posMm: number;
  readonly axis: "x" | "y";
  readonly pan: number;
  readonly zoom: number;
  readonly pxPerMm: number;
  readonly canvasWidthMm?: number;
  readonly mirrorOutput?: boolean;
}): number {
  const visualMm =
    params.axis === "x" && params.mirrorOutput && params.canvasWidthMm !== undefined
      ? params.canvasWidthMm - params.posMm
      : params.posMm;
  return params.pan + visualMm * params.pxPerMm * params.zoom;
}

/** Maps a stage-container screen pixel coordinate back to document millimetres along an axis. */
export function stageScreenPxToDocMm(params: {
  readonly screenPx: number;
  readonly axis: "x" | "y";
  readonly pan: number;
  readonly zoom: number;
  readonly pxPerMm: number;
  readonly canvasWidthMm?: number;
  readonly mirrorOutput?: boolean;
}): number {
  const scale = Math.max(1e-6, params.pxPerMm * params.zoom);
  const visualMm = (params.screenPx - params.pan) / scale;
  if (params.axis === "x" && params.mirrorOutput && params.canvasWidthMm !== undefined) {
    return params.canvasWidthMm - visualMm;
  }
  return visualMm;
}

/** Converts a browser viewport client point to document millimetres inside the stage root rect. */
export function clientPointToDocMm(params: {
  readonly clientX: number;
  readonly clientY: number;
  readonly stageRect: Pick<DOMRect, "left" | "top">;
  readonly panX: number;
  readonly panY: number;
  readonly zoom: number;
  readonly pxPerMm: number;
  readonly canvasWidthMm: number;
  readonly mirrorOutput?: boolean;
}): { readonly x: number; readonly y: number } {
  const screenX = params.clientX - params.stageRect.left;
  const screenY = params.clientY - params.stageRect.top;
  return {
    x: stageScreenPxToDocMm({
      screenPx: screenX,
      axis: "x",
      pan: params.panX,
      zoom: params.zoom,
      pxPerMm: params.pxPerMm,
      canvasWidthMm: params.canvasWidthMm,
      mirrorOutput: params.mirrorOutput,
    }),
    y: stageScreenPxToDocMm({
      screenPx: screenY,
      axis: "y",
      pan: params.panY,
      zoom: params.zoom,
      pxPerMm: params.pxPerMm,
    }),
  };
}

/** Formats a ruler coordinate readout for the live guide drag pill. */
export function formatRulerCoord(posMm: number, unit: LengthUnit): string {
  const value = mmToUnit(posMm, unit);
  const decimals = unit === "in" ? 2 : 1;
  return `${formatZeroClean(value, decimals)} ${unitSuffix(unit)}`;
}
