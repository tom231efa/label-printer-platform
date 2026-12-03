/**
 * Pure page-frame placement geometry derived from the document's printable area.
 *
 * Uses the exact same `margins_mm` printable box convention as `getUnifiedMarginBoxMm`
 * and `status-issues.ts`, additionally trimming edge-aligned in-printable transparent
 * `laminate_zone` strips (e.g. self-laminating cable wraps) so decorative page frames
 * never extend outside the printable region.
 */

import { type LabelShape, parseLabelShape } from "./label-shape.ts";
import { type CanvasRectMm, resolveLabelShapeCanvasGeometry } from "./label-shape-geometry.ts";
import type { CanvasMarginsMm } from "./schema.ts";
import type { UnifiedOrientation } from "./unified-schema.ts";

export type PageFrameContourKind = "rect" | "round" | "oval";

export const CONTOUR_CAPABLE_PAGE_FRAME_IDS: ReadonlySet<string> = new Set([
  // Monochrome geometric frames that wrap cleanly along a circular/elliptical contour
  "single",
  "double",
  "bold_thin",
  "dashed",
  "dotted",
  "scallop",
  // Two-tone colour/bicolour frames that wrap cleanly along a circular/elliptical contour
  "frame-line",
  "frame-double",
  "frame-bold-thin",
  "frame-dashed",
  "frame-dotted",
  "frame-stitch",
]);

/** Returns true when a page frame style can be rendered cleanly along a round/oval contour. */
export function supportsContourPageFrame(frameId: string): boolean {
  return CONTOUR_CAPABLE_PAGE_FRAME_IDS.has(frameId);
}

/** Returns true when `labelShape` is a circular or elliptical die-cut contour. */
export function isCurvedLabelShape(labelShape?: LabelShape | null): boolean {
  const shape = labelShape != null ? parseLabelShape(labelShape) : null;
  return shape?.kind === "round" || shape?.kind === "oval";
}

/**
 * Returns true when `frameId` is supported as a page frame on `labelShape`.
 * Corner-decorated styles are hidden from selection on round and oval die-cut labels.
 */
export function isPageFrameStyleSupportedForLabelShape(
  frameId: string,
  labelShape?: LabelShape | null,
): boolean {
  if (!isCurvedLabelShape(labelShape)) return true;
  return supportsContourPageFrame(frameId);
}

export interface PageFrameMarginsMm {
  readonly top: number;
  readonly right: number;
  readonly bottom: number;
  readonly left: number;
}

export interface PageFrameBoxMm {
  readonly xMm: number;
  readonly yMm: number;
  readonly widthMm: number;
  readonly heightMm: number;
  /** Resolved contour geometry (`"rect"` for rectangular or unsupported styles on curved media). */
  readonly contour?: PageFrameContourKind;
}

export interface PageFramePrintableInput {
  readonly widthMm: number;
  readonly heightMm: number;
  readonly marginsMm?: PageFrameMarginsMm | CanvasMarginsMm | null;
  readonly labelShape?: LabelShape | null;
  readonly orientation?: UnifiedOrientation;
  readonly uprightBitmap?: boolean;
}

export interface PageFrameBoxInput extends PageFramePrintableInput {
  readonly insetMm?: number;
  /** Optional frame style ID so non-contour styles stay rectangular on curved media instead of being silently dropped. */
  readonly frameId?: string | null;
}

export const MIN_PAGE_FRAME_SPAN_MM = 1;
const EDGE_SNAP_EPS_MM = 0.02;

function safeNonNeg(value: number | undefined): number {
  return typeof value === "number" && Number.isFinite(value) && value > 0 ? value : 0;
}

/**
 * Trims an edge-aligned full-span unprintable strip (e.g. transparent laminate strip or
 * full-span edge `no_print` zone) off `[x0, y0, x1, y1]`. Shared by page-frame placement
 * and safe-area resolution so white-zone trimming has a single source of truth.
 */
export function trimEdgeAlignedRect(
  x0: number,
  y0: number,
  x1: number,
  y1: number,
  rect: CanvasRectMm,
): [number, number, number, number] {
  if (rect.widthMm <= 0 || rect.heightMm <= 0) return [x0, y0, x1, y1];
  const rx0 = rect.xMm;
  const ry0 = rect.yMm;
  const rx1 = rect.xMm + rect.widthMm;
  const ry1 = rect.yMm + rect.heightMm;

  const coversFullX = rx0 <= x0 + EDGE_SNAP_EPS_MM && rx1 >= x1 - EDGE_SNAP_EPS_MM;
  const coversFullY = ry0 <= y0 + EDGE_SNAP_EPS_MM && ry1 >= y1 - EDGE_SNAP_EPS_MM;

  let nx0 = x0;
  let ny0 = y0;
  let nx1 = x1;
  let ny1 = y1;

  if (coversFullX) {
    if (ry0 > ny0 + EDGE_SNAP_EPS_MM && ry1 >= ny1 - EDGE_SNAP_EPS_MM) {
      ny1 = Math.min(ny1, ry0);
    } else if (ry0 <= ny0 + EDGE_SNAP_EPS_MM && ry1 < ny1 - EDGE_SNAP_EPS_MM) {
      ny0 = Math.max(ny0, ry1);
    }
  } else if (coversFullY) {
    if (rx0 > nx0 + EDGE_SNAP_EPS_MM && rx1 >= nx1 - EDGE_SNAP_EPS_MM) {
      nx1 = Math.min(nx1, rx0);
    } else if (rx0 <= nx0 + EDGE_SNAP_EPS_MM && rx1 < nx1 - EDGE_SNAP_EPS_MM) {
      nx0 = Math.max(nx0, rx1);
    }
  }

  return [nx0, ny0, Math.max(nx0, nx1), Math.max(ny0, ny1)];
}

/**
 * Resolves the printable rectangular region available for a page frame in logical canvas mm.
 * Matches `getUnifiedMarginBoxMm` (`margins_mm`) and trims in-printable edge-aligned
 * `laminate_zone` strips on self-laminating media.
 */
export function resolvePageFramePrintableBoxMm(input: PageFramePrintableInput): PageFrameBoxMm {
  const widthMm = safeNonNeg(input.widthMm);
  const heightMm = safeNonNeg(input.heightMm);
  const left = safeNonNeg(input.marginsMm?.left);
  const top = safeNonNeg(input.marginsMm?.top);
  const right = safeNonNeg(input.marginsMm?.right);
  const bottom = safeNonNeg(input.marginsMm?.bottom);

  let x0 = left;
  let y0 = top;
  let x1 = Math.max(x0, widthMm - right);
  let y1 = Math.max(y0, heightMm - bottom);

  const shape = input.labelShape != null ? parseLabelShape(input.labelShape) : null;
  if (shape && x1 > x0 && y1 > y0) {
    const geom = resolveLabelShapeCanvasGeometry(shape, {
      widthMm,
      heightMm,
      orientation: input.orientation ?? "landscape",
      uprightBitmap: Boolean(input.uprightBitmap),
      mirrorOutput: false,
    });
    if (geom.laminateZone && !geom.laminateZone.outsidePrintable) {
      [x0, y0, x1, y1] = trimEdgeAlignedRect(x0, y0, x1, y1, geom.laminateZone.rect);
    }
    for (const zone of geom.keepoutZones) {
      if (zone.enforcement === "mask" && zone.geometry.kind === "rect") {
        [x0, y0, x1, y1] = trimEdgeAlignedRect(x0, y0, x1, y1, zone.geometry);
      }
    }
  }

  return {
    xMm: x0,
    yMm: y0,
    widthMm: Math.max(0, x1 - x0),
    heightMm: Math.max(0, y1 - y0),
  };
}

/** Maximum inward inset (mm) that keeps at least `MIN_PAGE_FRAME_SPAN_MM` on both axes. */
export function resolveMaxPageFrameInsetMm(printableBox: PageFrameBoxMm): number {
  const minSide = Math.min(printableBox.widthMm, printableBox.heightMm);
  if (!Number.isFinite(minSide) || minSide <= MIN_PAGE_FRAME_SPAN_MM) return 0;
  return Math.max(0, (minSide - MIN_PAGE_FRAME_SPAN_MM) / 2);
}

function clampNum(v: number, lo: number, hi: number): number {
  return Math.max(lo, Math.min(hi, v));
}

/**
 * Solves the largest feasible round or oval contour frame box lying strictly inside BOTH the
 * remaining inset printable box `[x0, x1] x [y0, y1]` AND the outer label ellipse `(cx, cy, rxOut, ryOut)`.
 *
 * Keeps concentric placement whenever the label center stays comfortably inside `[x0, x1] x [y0, y1]`;
 * when asymmetric margins push past or close to the center, solves in normalized unit-disk coordinates
 * and returns `null` if no feasible contour of span `>= MIN_PAGE_FRAME_SPAN_MM` exists.
 */
function solveFeasibleContourBoxMm(
  x0: number,
  y0: number,
  x1: number,
  y1: number,
  cx: number,
  cy: number,
  rxOut: number,
  ryOut: number,
  contour: "round" | "oval",
): PageFrameBoxMm | null {
  if (rxOut <= 0 || ryOut <= 0 || x1 <= x0 || y1 <= y0) return null;

  const hx = Math.min(cx - x0, x1 - cx);
  const hy = Math.min(cy - y0, y1 - cy);
  if (contour === "round") {
    const r = Math.min(rxOut, hx, hy);
    if (r >= MIN_PAGE_FRAME_SPAN_MM / 2) {
      return {
        xMm: cx - r,
        yMm: cy - r,
        widthMm: r * 2,
        heightMm: r * 2,
        contour: "round",
      };
    }
  } else {
    const rx = Math.min(rxOut, hx);
    const ry = Math.min(ryOut, hy);
    if (rx >= MIN_PAGE_FRAME_SPAN_MM / 2 && ry >= MIN_PAGE_FRAME_SPAN_MM / 2) {
      return {
        xMm: cx - rx,
        yMm: cy - ry,
        widthMm: rx * 2,
        heightMm: ry * 2,
        contour: "oval",
      };
    }
  }

  // Asymmetric margins pushed past or too close to the center: solve inside normalized unit disk
  const u0 = (x0 - cx) / rxOut;
  const u1 = (x1 - cx) / rxOut;
  const v0 = (y0 - cy) / ryOut;
  const v1 = (y1 - cy) / ryOut;

  const uNear = clampNum(0, u0, u1);
  const vNear = clampNum(0, v0, v1);
  if (Math.hypot(uNear, vNear) >= 1 - 1e-6) return null;

  const rhoHi = Math.min(1, (u1 - u0) / 2, (v1 - v0) / 2);
  if (rhoHi <= 0) return null;

  let lo = 0;
  let hi = rhoHi;
  for (let i = 0; i < 48; i++) {
    const mid = (lo + hi) * 0.5;
    const uc = clampNum(0, u0 + mid, u1 - mid);
    const vc = clampNum(0, v0 + mid, v1 - mid);
    if (Math.hypot(uc, vc) + mid <= 1 - 1e-6) lo = mid;
    else hi = mid;
  }

  const rho = lo;
  const uc = clampNum(0, u0 + rho, u1 - rho);
  const vc = clampNum(0, v0 + rho, v1 - rho);

  if (contour === "round") {
    const r = rho * rxOut;
    if (r * 2 < MIN_PAGE_FRAME_SPAN_MM) return null;
    return {
      xMm: cx + uc * rxOut - r,
      yMm: cy + vc * ryOut - r,
      widthMm: r * 2,
      heightMm: r * 2,
      contour: "round",
    };
  }

  let a = rho;
  let b = rho;
  if (Math.abs(uc) < 1e-6) {
    const bSq = b * b;
    const vcSq = vc * vc;
    const B = 1 + bSq - vcSq;
    const disc = B * B - 4 * bSq;
    if (disc >= 0) {
      const aDisk = Math.sqrt(Math.max(bSq, (B + Math.sqrt(disc)) / 2)) * (1 - 1e-6);
      a = Math.max(rho, Math.min(aDisk, Math.min(u1 - uc, uc - u0)));
    }
  } else if (Math.abs(vc) < 1e-6) {
    const aSq = a * a;
    const ucSq = uc * uc;
    const A = 1 + aSq - ucSq;
    const disc = A * A - 4 * aSq;
    if (disc >= 0) {
      const bDisk = Math.sqrt(Math.max(aSq, (A + Math.sqrt(disc)) / 2)) * (1 - 1e-6);
      b = Math.max(rho, Math.min(bDisk, Math.min(v1 - vc, vc - v0)));
    }
  }

  const rx = a * rxOut;
  const ry = b * ryOut;
  if (rx * 2 < MIN_PAGE_FRAME_SPAN_MM || ry * 2 < MIN_PAGE_FRAME_SPAN_MM) return null;
  return {
    xMm: cx + uc * rxOut - rx,
    yMm: cy + vc * ryOut - ry,
    widthMm: rx * 2,
    heightMm: ry * 2,
    contour: "oval",
  };
}

/**
 * Resolves the exact outer bounding box (mm) and contour kind within which a page frame's
 * full artwork (strokes, dots, scallops, corner ornaments) is drawn. Single production geometry
 * entry shared by stage rendering, offline export, thumbnail preview, and issue detection.
 */
export function resolvePageFrameBoxMm(input: PageFrameBoxInput): PageFrameBoxMm | null {
  const printable = resolvePageFramePrintableBoxMm(input);
  if (printable.widthMm <= 0 || printable.heightMm <= 0) return null;
  const rawInset = safeNonNeg(input.insetMm);
  const effectiveInset = Math.min(rawInset, resolveMaxPageFrameInsetMm(printable));
  const x0 = printable.xMm + effectiveInset;
  const y0 = printable.yMm + effectiveInset;
  const widthMm = printable.widthMm - effectiveInset * 2;
  const heightMm = printable.heightMm - effectiveInset * 2;
  if (widthMm <= 0 || heightMm <= 0) return null;

  const shape = input.labelShape != null ? parseLabelShape(input.labelShape) : null;
  const canFollowContour =
    input.frameId == null || input.frameId === "" || supportsContourPageFrame(input.frameId);
  if (shape && (shape.kind === "round" || shape.kind === "oval") && canFollowContour) {
    const geom = resolveLabelShapeCanvasGeometry(shape, {
      widthMm: safeNonNeg(input.widthMm),
      heightMm: safeNonNeg(input.heightMm),
      orientation: input.orientation ?? "landscape",
      uprightBitmap: Boolean(input.uprightBitmap),
      mirrorOutput: false,
    });
    const x1 = x0 + widthMm;
    const y1 = y0 + heightMm;
    if (geom.outline.kind === "round") {
      return solveFeasibleContourBoxMm(
        x0,
        y0,
        x1,
        y1,
        geom.outline.cxMm,
        geom.outline.cyMm,
        geom.outline.radiusMm,
        geom.outline.radiusMm,
        "round",
      );
    }
    if (geom.outline.kind === "oval") {
      return solveFeasibleContourBoxMm(
        x0,
        y0,
        x1,
        y1,
        geom.outline.cxMm,
        geom.outline.cyMm,
        geom.outline.rxMm,
        geom.outline.ryMm,
        "oval",
      );
    }
  }

  return {
    xMm: x0,
    yMm: y0,
    widthMm,
    heightMm,
  };
}
