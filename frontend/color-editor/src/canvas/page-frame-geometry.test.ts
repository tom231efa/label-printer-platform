import { describe, expect, it } from "vitest";
import {
  createPageFrameSpec,
  createUnifiedAssetRegistry,
  UNIFIED_FRAMES,
  type UnifiedFrameEntry,
} from "../assets/unified-catalog.ts";
import {
  createDefaultUnifiedDocument,
  type LabelShape,
  resolvePageFrameBoxMm,
  type UnifiedDocument,
} from "../model/index.ts";
import type { PrintCapabilities, PrintModeProfile } from "../shared-mono/index.ts";
import { prepareUnifiedMonoDocumentForNative } from "./export/unified-mono-prep.ts";
import { getUnifiedMarginBoxMm } from "./guides/unified-snapping.ts";
import { drawUnifiedPageFrameOnContext } from "./mono-bridge/mono-draw-media.ts";

const EPS_MM = 0.015;

interface BBoxMm {
  minX: number;
  minY: number;
  maxX: number;
  maxY: number;
}

interface AffineMatrix {
  a: number;
  b: number;
  c: number;
  d: number;
  e: number;
  f: number;
}

const IDENTITY_MATRIX: AffineMatrix = { a: 1, b: 0, c: 0, d: 1, e: 0, f: 0 };

function mulMatrix(m1: AffineMatrix, m2: AffineMatrix): AffineMatrix {
  return {
    a: m1.a * m2.a + m1.c * m2.b,
    b: m1.b * m2.a + m1.d * m2.b,
    c: m1.a * m2.c + m1.c * m2.d,
    d: m1.b * m2.c + m1.d * m2.d,
    e: m1.a * m2.e + m1.c * m2.f + m1.e,
    f: m1.b * m2.e + m1.d * m2.f + m1.f,
  };
}

function applyMatrix(m: AffineMatrix, x: number, y: number): [number, number] {
  return [m.a * x + m.c * y + m.e, m.b * x + m.d * y + m.f];
}

/**
 * Samples points along an SVG path including exact elliptical arc sweeps (SVG F.6.5/F.6.6)
 * so dot radii, scallops, stamp bites, and rounded corners have accurate outer extrema.
 */
function sampleSvgPathPoints(d: string): Array<[number, number]> {
  const tokenRe = /[MmLlHhVvCcQqAaZz]|[-+]?(?:\d+\.?\d*|\.\d+)(?:[eE][-+]?\d+)?/g;
  const tokens = d.match(tokenRe) ?? [];
  const points: Array<[number, number]> = [];
  let i = 0;
  let cx = 0;
  let cy = 0;
  let sx = 0;
  let sy = 0;
  let cmd = "";
  const isCmd = (tok: string | undefined) => tok !== undefined && /^[A-Za-z]$/.test(tok);
  const nextNum = () => Number(tokens[i++]);

  const sampleArc = (
    x1: number,
    y1: number,
    rxIn: number,
    ryIn: number,
    phiDeg: number,
    largeArc: number,
    sweep: number,
    x2: number,
    y2: number,
  ) => {
    let rx = Math.abs(rxIn);
    let ry = Math.abs(ryIn);
    if (rx === 0 || ry === 0 || (x1 === x2 && y1 === y2)) {
      points.push([x2, y2]);
      return;
    }
    const phi = (phiDeg * Math.PI) / 180;
    const cosPhi = Math.cos(phi);
    const sinPhi = Math.sin(phi);
    const dx2 = (x1 - x2) / 2;
    const dy2 = (y1 - y2) / 2;
    const x1p = cosPhi * dx2 + sinPhi * dy2;
    const y1p = -sinPhi * dx2 + cosPhi * dy2;
    const lambda = (x1p * x1p) / (rx * rx) + (y1p * y1p) / (ry * ry);
    if (lambda > 1) {
      const s = Math.sqrt(lambda);
      rx *= s;
      ry *= s;
    }
    const rx2 = rx * rx;
    const ry2 = ry * ry;
    const num = Math.max(0, rx2 * ry2 - rx2 * y1p * y1p - ry2 * x1p * x1p);
    const den = rx2 * y1p * y1p + ry2 * x1p * x1p;
    const coef = (largeArc === sweep ? -1 : 1) * (den > 0 ? Math.sqrt(num / den) : 0);
    const cxp = (coef * rx * y1p) / ry;
    const cyp = (-coef * ry * x1p) / rx;
    const acx = cosPhi * cxp - sinPhi * cyp + (x1 + x2) / 2;
    const acy = sinPhi * cxp + cosPhi * cyp + (y1 + y2) / 2;
    const angleBetween = (ux: number, uy: number, vx: number, vy: number) => {
      const dot = ux * vx + uy * vy;
      const len = Math.hypot(ux, uy) * Math.hypot(vx, vy);
      const val = Math.max(-1, Math.min(1, len > 0 ? dot / len : 1));
      return (ux * vy - uy * vx < 0 ? -1 : 1) * Math.acos(val);
    };
    const theta1 = angleBetween(1, 0, (x1p - cxp) / rx, (y1p - cyp) / ry);
    let dTheta = angleBetween(
      (x1p - cxp) / rx,
      (y1p - cyp) / ry,
      (-x1p - cxp) / rx,
      (-y1p - cyp) / ry,
    );
    if (!sweep && dTheta > 0) dTheta -= 2 * Math.PI;
    if (sweep && dTheta < 0) dTheta += 2 * Math.PI;
    const steps = 16;
    for (let k = 1; k <= steps; k++) {
      const th = theta1 + (dTheta * k) / steps;
      const px = acx + cosPhi * rx * Math.cos(th) - sinPhi * ry * Math.sin(th);
      const py = acy + sinPhi * rx * Math.cos(th) + cosPhi * ry * Math.sin(th);
      points.push([px, py]);
    }
  };

  while (i < tokens.length) {
    if (isCmd(tokens[i])) {
      cmd = tokens[i++] as string;
      if (cmd === "Z" || cmd === "z") {
        cx = sx;
        cy = sy;
        continue;
      }
    }
    const upper = cmd.toUpperCase();
    const rel = cmd !== upper;
    if (upper === "M" || upper === "L") {
      const x = nextNum() + (rel ? cx : 0);
      const y = nextNum() + (rel ? cy : 0);
      cx = x;
      cy = y;
      points.push([cx, cy]);
      if (upper === "M") {
        sx = cx;
        sy = cy;
        cmd = rel ? "l" : "L";
      }
    } else if (upper === "H") {
      cx = nextNum() + (rel ? cx : 0);
      points.push([cx, cy]);
    } else if (upper === "V") {
      cy = nextNum() + (rel ? cy : 0);
      points.push([cx, cy]);
    } else if (upper === "Q") {
      const x1 = nextNum() + (rel ? cx : 0);
      const y1 = nextNum() + (rel ? cy : 0);
      const x2 = nextNum() + (rel ? cx : 0);
      const y2 = nextNum() + (rel ? cy : 0);
      for (let k = 1; k <= 8; k++) {
        const t = k / 8;
        const u = 1 - t;
        points.push([
          u * u * cx + 2 * u * t * x1 + t * t * x2,
          u * u * cy + 2 * u * t * y1 + t * t * y2,
        ]);
      }
      cx = x2;
      cy = y2;
    } else if (upper === "C") {
      const x1 = nextNum() + (rel ? cx : 0);
      const y1 = nextNum() + (rel ? cy : 0);
      const x2 = nextNum() + (rel ? cx : 0);
      const y2 = nextNum() + (rel ? cy : 0);
      const x3 = nextNum() + (rel ? cx : 0);
      const y3 = nextNum() + (rel ? cy : 0);
      for (let k = 1; k <= 8; k++) {
        const t = k / 8;
        const u = 1 - t;
        points.push([
          u * u * u * cx + 3 * u * u * t * x1 + 3 * u * t * t * x2 + t * t * t * x3,
          u * u * u * cy + 3 * u * u * t * y1 + 3 * u * t * t * y2 + t * t * t * y3,
        ]);
      }
      cx = x3;
      cy = y3;
    } else if (upper === "A") {
      const rx = nextNum();
      const ry = nextNum();
      const rot = nextNum();
      const large = nextNum();
      const sweep = nextNum();
      const x2 = nextNum() + (rel ? cx : 0);
      const y2 = nextNum() + (rel ? cy : 0);
      sampleArc(cx, cy, rx, ry, rot, large, sweep, x2, y2);
      cx = x2;
      cy = y2;
    } else {
      break;
    }
  }
  return points;
}

interface CapturedDraw {
  readonly d: string;
  readonly matrix: AffineMatrix;
}

function capturePageFrameDrawsMm(
  doc: UnifiedDocument,
  options?: {
    readonly labelShape?: LabelShape | null;
    readonly uprightBitmap?: boolean;
    readonly rotationDeg?: number;
  },
): {
  readonly draws: CapturedDraw[];
  readonly bboxMm: BBoxMm | null;
  readonly pointsMm: Array<[number, number]>;
} {
  const pxPerMm = 10;
  const draws: CapturedDraw[] = [];
  const stack: AffineMatrix[] = [];
  let cur: AffineMatrix = { ...IDENTITY_MATRIX };

  class StubPath2D {
    readonly d: string;
    constructor(d = "") {
      this.d = d;
    }
  }
  const origPath2D = globalThis.Path2D;
  (globalThis as unknown as { Path2D: unknown }).Path2D = StubPath2D;

  const mockCtx = {
    fillStyle: "#000000",
    strokeStyle: "#000000",
    lineWidth: 1,
    lineCap: "butt",
    lineJoin: "miter",
    globalAlpha: 1,
    save() {
      stack.push({ ...cur });
    },
    restore() {
      cur = stack.pop() ?? { ...IDENTITY_MATRIX };
    },
    translate(tx: number, ty: number) {
      cur = mulMatrix(cur, { a: 1, b: 0, c: 0, d: 1, e: tx, f: ty });
    },
    scale(sx: number, sy: number) {
      cur = mulMatrix(cur, { a: sx, b: 0, c: 0, d: sy, e: 0, f: 0 });
    },
    rotate(rad: number) {
      const c = Math.cos(rad);
      const s = Math.sin(rad);
      cur = mulMatrix(cur, { a: c, b: s, c: -s, d: c, e: 0, f: 0 });
    },
    fill(path: unknown) {
      if (path instanceof StubPath2D && path.d) {
        draws.push({ d: path.d, matrix: { ...cur } });
      }
    },
    stroke(path: unknown) {
      if (path instanceof StubPath2D && path.d) {
        draws.push({ d: path.d, matrix: { ...cur } });
      }
    },
  } as unknown as CanvasRenderingContext2D;

  try {
    if (doc.page_frame) {
      const assets = createUnifiedAssetRegistry();
      drawUnifiedPageFrameOnContext(
        mockCtx,
        doc.page_frame,
        doc.color_mode,
        doc.canvas.width_mm,
        doc.canvas.height_mm,
        pxPerMm,
        assets,
        {
          marginsMm: doc.canvas.margins_mm,
          labelShape: options?.labelShape ?? doc.canvas.label_shape ?? null,
          orientation: doc.canvas.orientation,
          uprightBitmap: options?.uprightBitmap ?? false,
          rotationDeg: options?.rotationDeg ?? 0,
        },
      );
    }
  } finally {
    (globalThis as unknown as { Path2D: unknown }).Path2D = origPath2D;
  }

  const pointsMm: Array<[number, number]> = [];
  let minX = Number.POSITIVE_INFINITY;
  let minY = Number.POSITIVE_INFINITY;
  let maxX = Number.NEGATIVE_INFINITY;
  let maxY = Number.NEGATIVE_INFINITY;

  for (const draw of draws) {
    for (const [lx, ly] of sampleSvgPathPoints(draw.d)) {
      const [px, py] = applyMatrix(draw.matrix, lx, ly);
      const mx = px / pxPerMm;
      const my = py / pxPerMm;
      pointsMm.push([mx, my]);
      minX = Math.min(minX, mx);
      minY = Math.min(minY, my);
      maxX = Math.max(maxX, mx);
      maxY = Math.max(maxY, my);
    }
  }

  return {
    draws,
    pointsMm,
    bboxMm: pointsMm.length > 0 ? { minX, minY, maxX, maxY } : null,
  };
}

function hausdorffSymmetryError(
  points: ReadonlyArray<[number, number]>,
  transform: (x: number, y: number) => [number, number],
): number {
  let maxMinDist = 0;
  for (const [x, y] of points) {
    const [tx, ty] = transform(x, y);
    let best = Number.POSITIVE_INFINITY;
    for (const [qx, qy] of points) {
      const d = Math.hypot(qx - tx, qy - ty);
      if (d < best) {
        best = d;
        if (best <= 0.005) break;
      }
    }
    if (best > maxMinDist) maxMinDist = best;
  }
  return maxMinDist;
}

const FOUR_WAY_SYMMETRIC_IDS = new Set([
  "single",
  "double",
  "bold_thin",
  "rounded",
  "rounded_double",
  "chamfer",
  "notched",
  "brackets",
  "ornate",
  "capsule",
  "ribbon",
  "dashed",
  "dotted",
  "stamp",
  "scallop",
  "frame-line",
  "frame-double",
  "frame-rounded",
  "frame-dashed",
  "frame-dotted",
  "frame-bold-thin",
  "frame-corners",
  "frame-stamp",
  "frame-stitch",
]);

const ROT180_SYMMETRIC_IDS = new Set(["hazard", "frame-ribbon", "frame-hazard"]);
const MIRROR_X_IDS = new Set(["title_bar"]);
const MIRROR_Y_IDS = new Set(["side_tab", "tag", "frame-ticket"]);

const REPEATED_MOTIF_IDS = new Set([
  "dashed",
  "dotted",
  "stamp",
  "scallop",
  "hazard",
  "frame-dashed",
  "frame-dotted",
  "frame-stamp",
  "frame-hazard",
  "frame-stitch",
]);

function countPattern(draws: readonly CapturedDraw[], re: RegExp): number {
  let count = 0;
  for (const draw of draws) {
    const matches = draw.d.match(re);
    if (matches) count += matches.length;
  }
  return count;
}

describe("all 32 unified page frames geometry inside printable area", () => {
  it.each(UNIFIED_FRAMES.map((frame) => [frame.id, frame] as [string, UnifiedFrameEntry]))(
    "keeps %s strictly inside printable area with intact symmetry and integer motif counts",
    (_id, frame) => {
      const mode = frame.kind === "mono" ? "monochrome" : "full_color";
      const doc = createDefaultUnifiedDocument({
        colorMode: mode,
        widthMm: 44,
        heightMm: 10.72,
        dpi: 360,
      });
      doc.canvas.margins_mm = { top: 1, right: 1, bottom: 1, left: 1 };
      const spec = createPageFrameSpec(frame.id, mode);
      expect(spec).not.toBeNull();
      expect(spec?.inset_mm).toBe(0);
      doc.page_frame = spec;

      const printable = getUnifiedMarginBoxMm(doc.canvas);
      const { draws, bboxMm, pointsMm } = capturePageFrameDrawsMm(doc);
      expect(bboxMm).not.toBeNull();
      if (!bboxMm) return;

      // Strictly inside all 4 sides of printable area (no half-dot / half-stroke overflow)
      expect(bboxMm.minX).toBeGreaterThanOrEqual(printable.xMm - EPS_MM);
      expect(bboxMm.minY).toBeGreaterThanOrEqual(printable.yMm - EPS_MM);
      expect(bboxMm.maxX).toBeLessThanOrEqual(printable.xMm + printable.widthMm + EPS_MM);
      expect(bboxMm.maxY).toBeLessThanOrEqual(printable.yMm + printable.heightMm + EPS_MM);

      // Flush to printable boundary at default inset_mm = 0
      expect(Math.abs(bboxMm.minX - printable.xMm)).toBeLessThanOrEqual(0.05);
      expect(Math.abs(bboxMm.minY - printable.yMm)).toBeLessThanOrEqual(0.05);
      expect(Math.abs(bboxMm.maxX - (printable.xMm + printable.widthMm))).toBeLessThanOrEqual(0.05);
      expect(Math.abs(bboxMm.maxY - (printable.yMm + printable.heightMm))).toBeLessThanOrEqual(
        0.05,
      );

      // Symmetry checks around printable center
      const cx2 = printable.xMm * 2 + printable.widthMm;
      const cy2 = printable.yMm * 2 + printable.heightMm;
      if (FOUR_WAY_SYMMETRIC_IDS.has(frame.id)) {
        expect(hausdorffSymmetryError(pointsMm, (x, y) => [cx2 - x, y])).toBeLessThan(0.05);
        expect(hausdorffSymmetryError(pointsMm, (x, y) => [x, cy2 - y])).toBeLessThan(0.05);
      } else if (ROT180_SYMMETRIC_IDS.has(frame.id)) {
        expect(hausdorffSymmetryError(pointsMm, (x, y) => [cx2 - x, cy2 - y])).toBeLessThan(0.05);
      } else if (MIRROR_X_IDS.has(frame.id)) {
        expect(hausdorffSymmetryError(pointsMm, (x, y) => [cx2 - x, y])).toBeLessThan(0.05);
      } else if (MIRROR_Y_IDS.has(frame.id)) {
        expect(hausdorffSymmetryError(pointsMm, (x, y) => [x, cy2 - y])).toBeLessThan(0.05);
      }

      // Repeated-motif frames must distribute whole integer unit counts cleanly
      if (REPEATED_MOTIF_IDS.has(frame.id)) {
        const subpaths = countPattern(draws, /M/gi);
        const arcs = countPattern(draws, /A/gi);
        const cubics = countPattern(draws, /C/gi);
        if (frame.id === "stamp" || frame.id === "scallop") {
          expect(arcs).toBeGreaterThanOrEqual(4);
          expect(arcs % 2).toBe(0);
        } else if (frame.id === "frame-stamp") {
          expect(cubics).toBeGreaterThanOrEqual(8);
          expect(cubics % 4).toBe(0);
        } else {
          expect(subpaths).toBeGreaterThanOrEqual(4);
          expect(Number.isInteger(subpaths)).toBe(true);
        }
      }
    },
  );

  it("does not emit inverted or negative-span rings for frame-bold-thin on narrow 4mm height at max weight", () => {
    const entry = UNIFIED_FRAMES.find((f) => f.id === "frame-bold-thin");
    expect(entry).toBeTruthy();
    if (!entry) return;
    const paths = entry.render({ widthMm: 40, heightMm: 4, strokeScale: 3 });
    expect(paths.length).toBe(1);
    for (const p of paths) {
      expect(p.d.length).toBeGreaterThan(0);
      for (const [x, y] of sampleSvgPathPoints(p.d)) {
        expect(x).toBeGreaterThanOrEqual(-EPS_MM);
        expect(y).toBeGreaterThanOrEqual(-EPS_MM);
        expect(x).toBeLessThanOrEqual(40 + EPS_MM);
        expect(y).toBeLessThanOrEqual(4 + EPS_MM);
      }
    }
  });
});

describe("page frame re-layout on size, margin, orientation, and special-shape changes", () => {
  it("reflows automatically when canvas size, asymmetric margins, and orientation change", () => {
    const doc = createDefaultUnifiedDocument({
      colorMode: "monochrome",
      widthMm: 50,
      heightMm: 18,
    });
    doc.canvas.margins_mm = { top: 2, right: 4, bottom: 1.5, left: 3 };
    doc.page_frame = createPageFrameSpec("dotted", "monochrome");

    const checkBounds = (label: string) => {
      const box = getUnifiedMarginBoxMm(doc.canvas);
      const { bboxMm } = capturePageFrameDrawsMm(doc);
      expect(bboxMm, label).not.toBeNull();
      if (!bboxMm) return;
      expect(bboxMm.minX, label).toBeGreaterThanOrEqual(box.xMm - EPS_MM);
      expect(bboxMm.minY, label).toBeGreaterThanOrEqual(box.yMm - EPS_MM);
      expect(bboxMm.maxX, label).toBeLessThanOrEqual(box.xMm + box.widthMm + EPS_MM);
      expect(bboxMm.maxY, label).toBeLessThanOrEqual(box.yMm + box.heightMm + EPS_MM);
    };

    checkBounds("asymmetric landscape");

    doc.canvas.width_mm = 36;
    doc.canvas.height_mm = 10.72;
    doc.canvas.margins_mm = { top: 1.5, right: 2.5, bottom: 1.5, left: 2.5 };
    checkBounds("narrow resized tape");

    doc.canvas.orientation = "portrait";
    doc.canvas.width_mm = 10.72;
    doc.canvas.height_mm = 36;
    doc.canvas.margins_mm = { top: 2.5, right: 1.5, bottom: 2.5, left: 1.5 };
    checkBounds("portrait orientation");
  });

  it("trims in-printable transparent laminate_zone on self_laminating labels", () => {
    const selfLamShape: LabelShape = {
      kind: "self_laminating",
      laminate_zone: {
        region: { cross_start_mm: 8.4, cross_end_mm: 24 },
        outside_printable: false,
      },
    };
    const doc = createDefaultUnifiedDocument({
      colorMode: "monochrome",
      widthMm: 38,
      heightMm: 24,
      labelShape: selfLamShape,
    });
    doc.canvas.margins_mm = { top: 1, right: 1, bottom: 1, left: 1 };
    doc.page_frame = createPageFrameSpec("dotted", "monochrome");

    const { bboxMm } = capturePageFrameDrawsMm(doc, { labelShape: selfLamShape });
    expect(bboxMm).not.toBeNull();
    if (!bboxMm) return;
    expect(bboxMm.minX).toBeGreaterThanOrEqual(1 - EPS_MM);
    expect(bboxMm.minY).toBeGreaterThanOrEqual(1 - EPS_MM);
    expect(bboxMm.maxX).toBeLessThanOrEqual(37 + EPS_MM);
    expect(bboxMm.maxY).toBeLessThanOrEqual(8.4 + EPS_MM);
  });

  it("rotates margins -90 CCW, subtracts croppedFeedMm, and exposes exact drawn bounds", () => {
    const doc = createDefaultUnifiedDocument({
      colorMode: "monochrome",
      widthMm: 12,
      heightMm: 50,
      orientation: "portrait",
      dpi: 360,
    });
    doc.canvas.margins_mm = { top: 4, right: 1.5, bottom: 5, left: 1 };
    doc.page_frame = createPageFrameSpec("title_bar", "monochrome");

    const capabilities: PrintCapabilities = {
      adapter: "brother_raster",
      native: true,
      fields: { margin_mm: { supported: true, adjustable: true, min: 2, max: 20 } },
    };
    const profile: PrintModeProfile = {
      mode: "standard",
      feed_dpi: 360,
      head_dpi: 360,
      upright_bitmap: false,
      printable_height_points: 128,
      min_length_dots: 140,
      max_length_dots: 14173,
      margin_dots: 28,
      min_margin_dots: 28,
      max_margin_dots: 280,
    };

    const prepared = prepareUnifiedMonoDocumentForNative(doc, capabilities, profile);
    expect(prepared.rotated).toBe(true);
    expect(prepared.split.croppedFeedMm).toBeGreaterThan(0);

    expect(prepared.doc.canvas.margins_mm.top).toBeCloseTo(1.5, 3);
    expect(prepared.doc.canvas.margins_mm.bottom).toBeCloseTo(1, 3);
    expect(prepared.doc.canvas.margins_mm.left).toBeCloseTo(
      Math.max(0, 4 - prepared.split.croppedFeedMm),
      3,
    );
    expect(prepared.doc.canvas.margins_mm.right).toBeCloseTo(
      Math.max(0, 5 - prepared.split.croppedFeedMm),
      3,
    );

    const rotBox = getUnifiedMarginBoxMm(prepared.doc.canvas);
    const { bboxMm } = capturePageFrameDrawsMm(prepared.doc, { rotationDeg: -90 });
    expect(bboxMm).not.toBeNull();
    if (!bboxMm) return;
    expect(bboxMm.minX).toBeGreaterThanOrEqual(rotBox.xMm - EPS_MM);
    expect(bboxMm.minY).toBeGreaterThanOrEqual(rotBox.yMm - EPS_MM);
    expect(bboxMm.maxX).toBeLessThanOrEqual(rotBox.xMm + rotBox.widthMm + EPS_MM);
    expect(bboxMm.maxY).toBeLessThanOrEqual(rotBox.yMm + rotBox.heightMm + EPS_MM);

    const resolved = resolvePageFrameBoxMm({
      widthMm: doc.canvas.width_mm,
      heightMm: doc.canvas.height_mm,
      marginsMm: doc.canvas.margins_mm,
      labelShape: doc.canvas.label_shape,
      orientation: doc.canvas.orientation,
      insetMm: doc.page_frame?.inset_mm,
    });
    expect(resolved).toEqual({
      xMm: 1,
      yMm: 4,
      widthMm: 9.5,
      heightMm: 41,
    });
  });
});
