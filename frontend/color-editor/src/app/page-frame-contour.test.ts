import { describe, expect, it } from "vitest";
import {
  createPageFrameSpec,
  createUnifiedAssetRegistry,
  getUnifiedFrame,
  listUnifiedFrames,
} from "../assets/unified-catalog.ts";
import { collectExportBoundsWarnings } from "../canvas/export/unified-bounds-warnings.ts";
import { drawUnifiedPageFrameOnContext } from "../canvas/mono-bridge/mono-draw-media.ts";
import { collectDocumentIssues } from "../features/status-bar/index.ts";
import {
  createDefaultUnifiedDocument,
  isPointInsideResolvedOutline,
  type LabelShape,
  resolveLabelShapeCanvasGeometry,
  resolvePageFrameBoxMm,
  type UnifiedColorMode,
  type UnifiedDocument,
} from "../model/index.ts";

const EPS_MM = 0.015;
const CONTOUR_MONO_IDS = ["single", "double", "bold_thin", "dashed", "dotted", "scallop"] as const;
const CONTOUR_COLOR_IDS = [
  "frame-line",
  "frame-double",
  "frame-dashed",
  "frame-dotted",
  "frame-bold-thin",
  "frame-stitch",
] as const;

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
    if (sweep === 0 && dTheta > 0) dTheta -= 2 * Math.PI;
    if (sweep === 1 && dTheta < 0) dTheta += 2 * Math.PI;
    const steps = 24;
    for (let s = 0; s <= steps; s++) {
      const th = theta1 + (dTheta * s) / steps;
      const px = acx + cosPhi * rx * Math.cos(th) - sinPhi * ry * Math.sin(th);
      const py = acy + sinPhi * rx * Math.cos(th) + cosPhi * ry * Math.sin(th);
      points.push([px, py]);
    }
  };

  while (i < tokens.length) {
    if (isCmd(tokens[i])) {
      cmd = tokens[i++] ?? "";
    }
    if (cmd === "Z" || cmd === "z") {
      cx = sx;
      cy = sy;
      continue;
    }
    if (cmd === "M" || cmd === "m") {
      const x = nextNum();
      const y = nextNum();
      cx = cmd === "m" ? cx + x : x;
      cy = cmd === "m" ? cy + y : y;
      sx = cx;
      sy = cy;
      points.push([cx, cy]);
      cmd = cmd === "m" ? "l" : "L";
    } else if (cmd === "L" || cmd === "l") {
      const x = nextNum();
      const y = nextNum();
      cx = cmd === "l" ? cx + x : x;
      cy = cmd === "l" ? cy + y : y;
      points.push([cx, cy]);
    } else if (cmd === "H" || cmd === "h") {
      const x = nextNum();
      cx = cmd === "h" ? cx + x : x;
      points.push([cx, cy]);
    } else if (cmd === "V" || cmd === "v") {
      const y = nextNum();
      cy = cmd === "v" ? cy + y : y;
      points.push([cx, cy]);
    } else if (cmd === "A" || cmd === "a") {
      const rx = nextNum();
      const ry = nextNum();
      const rot = nextNum();
      const large = nextNum();
      const sweep = nextNum();
      const x = nextNum();
      const y = nextNum();
      const nx = cmd === "a" ? cx + x : x;
      const ny = cmd === "a" ? cy + y : y;
      sampleArc(cx, cy, rx, ry, rot, large, sweep, nx, ny);
      cx = nx;
      cy = ny;
    } else if (cmd === "C" || cmd === "c") {
      const x1 = nextNum();
      const y1 = nextNum();
      const x2 = nextNum();
      const y2 = nextNum();
      const x = nextNum();
      const y = nextNum();
      const nx = cmd === "c" ? cx + x : x;
      const ny = cmd === "c" ? cy + y : y;
      points.push(
        [cmd === "c" ? cx + x1 : x1, cmd === "c" ? cy + y1 : y1],
        [cmd === "c" ? cx + x2 : x2, cmd === "c" ? cy + y2 : y2],
        [nx, ny],
      );
      cx = nx;
      cy = ny;
    } else if (cmd === "Q" || cmd === "q") {
      const x1 = nextNum();
      const y1 = nextNum();
      const x = nextNum();
      const y = nextNum();
      const nx = cmd === "q" ? cx + x : x;
      const ny = cmd === "q" ? cy + y : y;
      points.push([cmd === "q" ? cx + x1 : x1, cmd === "q" ? cy + y1 : y1], [nx, ny]);
      cx = nx;
      cy = ny;
    } else {
      i += 1;
    }
  }
  return points;
}

function captureRenderedFramePointsMm(
  doc: UnifiedDocument,
  options: { readonly labelShape?: LabelShape | null; readonly rotationDeg?: number } = {},
): Array<[number, number]> {
  const pxPerMm = 300 / 25.4;
  const origPath2D = globalThis.Path2D;
  class RecordingPath2D {
    readonly d: string;
    constructor(d?: string | Path2D) {
      this.d = typeof d === "string" ? d : "";
    }
  }
  (globalThis as unknown as { Path2D: unknown }).Path2D = RecordingPath2D;

  const stack: AffineMatrix[] = [];
  let current: AffineMatrix = IDENTITY_MATRIX;
  const allPointsMm: Array<[number, number]> = [];
  const ctx = {
    save() {
      stack.push({ ...current });
    },
    restore() {
      current = stack.pop() ?? IDENTITY_MATRIX;
    },
    translate(tx: number, ty: number) {
      current = mulMatrix(current, { a: 1, b: 0, c: 0, d: 1, e: tx, f: ty });
    },
    scale(sx: number, sy: number) {
      current = mulMatrix(current, { a: sx, b: 0, c: 0, d: sy, e: 0, f: 0 });
    },
    rotate(rad: number) {
      const c = Math.cos(rad);
      const s = Math.sin(rad);
      current = mulMatrix(current, { a: c, b: s, c: -s, d: c, e: 0, f: 0 });
    },
    fill(pathOrRule?: unknown) {
      if (pathOrRule instanceof RecordingPath2D) {
        for (const [x, y] of sampleSvgPathPoints(pathOrRule.d)) {
          const [px, py] = applyMatrix(current, x, y);
          allPointsMm.push([px / pxPerMm, py / pxPerMm]);
        }
      }
    },
    stroke() {},
    globalAlpha: 1,
    fillStyle: "#000000",
    strokeStyle: "#000000",
    lineWidth: 1,
    lineCap: "butt",
    lineJoin: "miter",
  } as unknown as CanvasRenderingContext2D;

  try {
    if (!doc.page_frame) return [];
    const assets = createUnifiedAssetRegistry();
    drawUnifiedPageFrameOnContext(
      ctx,
      doc.page_frame,
      doc.color_mode,
      doc.canvas.width_mm,
      doc.canvas.height_mm,
      pxPerMm,
      assets,
      {
        marginsMm: doc.canvas.margins_mm,
        labelShape: options.labelShape ?? doc.canvas.label_shape ?? null,
        orientation: doc.canvas.orientation,
        rotationDeg: options.rotationDeg,
      },
    );
  } finally {
    (globalThis as unknown as { Path2D: unknown }).Path2D = origPath2D;
  }

  return allPointsMm;
}

describe("round & oval die-cut page frame contour geometry and overflow checks", () => {
  it("QL 24 mm round die-cut (236x236@300dpi) with dotted page frame stays 100% inside round outline", () => {
    const spanMm = (236 * 25.4) / 300;
    const roundShape: LabelShape = { kind: "round" };
    const doc = createDefaultUnifiedDocument({
      colorMode: "monochrome",
      widthMm: spanMm,
      heightMm: spanMm,
      dpi: 300,
    });
    doc.canvas.margins_mm = { top: 1, right: 1, bottom: 1, left: 1 };
    doc.canvas.label_shape = roundShape;
    doc.page_frame = createPageFrameSpec("dotted", "monochrome", { insetMm: 0, strokeScale: 1 });

    const points = captureRenderedFramePointsMm(doc, { labelShape: roundShape });
    expect(points.length).toBeGreaterThan(20);

    const geom = resolveLabelShapeCanvasGeometry(roundShape, {
      widthMm: spanMm,
      heightMm: spanMm,
      orientation: "landscape",
    });
    const outsideCount = points.filter(
      ([xMm, yMm]) => !isPointInsideResolvedOutline({ xMm, yMm }, geom.outline, EPS_MM),
    ).length;
    expect(outsideCount).toBe(0);

    const issues = collectDocumentIssues(doc, { labelShape: roundShape });
    expect(issues.filter((i) => i.code?.startsWith("page_frame"))).toHaveLength(0);
  });

  it("all 12 contour-capable page frames stay inside round and oval outlines across all 3 color modes and orientations", () => {
    const cases: Array<{
      readonly label: string;
      readonly widthMm: number;
      readonly heightMm: number;
      readonly orientation: "landscape" | "portrait";
      readonly shape: LabelShape;
    }> = [
      {
        label: "QL 24dia round",
        widthMm: (236 * 25.4) / 300,
        heightMm: (236 * 25.4) / 300,
        orientation: "landscape",
        shape: { kind: "round" },
      },
      {
        label: "Epson TR=96 round",
        widthMm: 25.4,
        heightMm: 25.4,
        orientation: "landscape",
        shape: { kind: "round" },
      },
      {
        label: "Epson TR=97 oval landscape",
        widthMm: 38.1,
        heightMm: 25.4,
        orientation: "landscape",
        shape: { kind: "oval" },
      },
      {
        label: "Epson TR=97 oval portrait",
        widthMm: 25.4,
        heightMm: 38.1,
        orientation: "portrait",
        shape: { kind: "oval" },
      },
    ];

    const modes: readonly UnifiedColorMode[] = ["monochrome", "bicolor_black_red", "full_color"];

    for (const c of cases) {
      const geom = resolveLabelShapeCanvasGeometry(c.shape, {
        widthMm: c.widthMm,
        heightMm: c.heightMm,
        orientation: c.orientation,
      });
      for (const mode of modes) {
        const ids =
          mode === "monochrome" ? CONTOUR_MONO_IDS : [...CONTOUR_MONO_IDS, ...CONTOUR_COLOR_IDS];
        for (const id of ids) {
          const doc = createDefaultUnifiedDocument({
            colorMode: mode,
            widthMm: c.widthMm,
            heightMm: c.heightMm,
            dpi: 300,
            orientation: c.orientation,
          });
          doc.canvas.margins_mm = { top: 1, right: 1, bottom: 1, left: 1 };
          doc.canvas.label_shape = c.shape;
          doc.page_frame = createPageFrameSpec(id, mode, { insetMm: 0.5, strokeScale: 1 });

          const points = captureRenderedFramePointsMm(doc, { labelShape: c.shape });
          expect(points.length, `${c.label} ${mode} ${id}`).toBeGreaterThan(8);
          for (const [xMm, yMm] of points) {
            expect(
              isPointInsideResolvedOutline({ xMm, yMm }, geom.outline, EPS_MM),
              `${c.label} ${mode} ${id} leaked at (${xMm.toFixed(3)}, ${yMm.toFixed(3)})`,
            ).toBe(true);
          }

          const issues = collectDocumentIssues(doc, { labelShape: c.shape });
          expect(
            issues.filter((i) => i.code?.startsWith("page_frame")),
            `${c.label} ${mode} ${id} should not trigger page_frame warnings`,
          ).toHaveLength(0);
        }
      }
    }
  });

  it("hides corner-decorated page frames on round/oval media while keeping object frames intact", () => {
    const roundMono = listUnifiedFrames({
      colorMode: "monochrome",
      scope: "page",
      labelShape: { kind: "round" },
    }).map((f) => f.id);
    expect(roundMono).toEqual([...CONTOUR_MONO_IDS]);

    const ovalFull = listUnifiedFrames({
      colorMode: "full_color",
      scope: "page",
      labelShape: { kind: "oval" },
    }).map((f) => f.id);
    expect(ovalFull).toEqual([...CONTOUR_MONO_IDS, ...CONTOUR_COLOR_IDS]);

    const rectMono = listUnifiedFrames({
      colorMode: "monochrome",
      scope: "page",
      labelShape: { kind: "rectangular" },
    });
    expect(rectMono).toHaveLength(20);

    const objectFramesOnRound = listUnifiedFrames({
      colorMode: "monochrome",
      scope: "object",
      labelShape: { kind: "round" },
    });
    expect(objectFramesOnRound).toHaveLength(20);
  });

  it("warns without silently dropping data when an existing doc carries a corner-decorated frame onto round/oval media", () => {
    const spanMm = (236 * 25.4) / 300;
    const roundShape: LabelShape = { kind: "round" };
    const doc = createDefaultUnifiedDocument({
      colorMode: "monochrome",
      widthMm: spanMm,
      heightMm: spanMm,
      dpi: 300,
    });
    doc.canvas.margins_mm = { top: 1, right: 1, bottom: 1, left: 1 };
    doc.canvas.label_shape = roundShape;
    doc.page_frame = createPageFrameSpec("ornate", "monochrome", { insetMm: 0, strokeScale: 1 });

    const box = resolvePageFrameBoxMm({
      widthMm: spanMm,
      heightMm: spanMm,
      marginsMm: doc.canvas.margins_mm,
      labelShape: roundShape,
      orientation: doc.canvas.orientation,
      insetMm: 0,
      frameId: "ornate",
    });
    expect(box).not.toBeNull();
    expect(box?.contour).toBeUndefined();

    const issues = collectDocumentIssues(doc, { labelShape: roundShape });
    expect(issues.some((i) => i.code === "page_frame_outline_overflow")).toBe(true);

    const exportWarnings = collectExportBoundsWarnings(doc, { labelShape: roundShape });
    expect(exportWarnings.length).toBeGreaterThan(0);

    // Even with a huge inset keeping rectangular corners inside the circle, warn unsupported style
    doc.page_frame = createPageFrameSpec("ornate", "monochrome", { insetMm: 4, strokeScale: 1 });
    const insetIssues = collectDocumentIssues(doc, { labelShape: roundShape });
    expect(insetIssues.some((i) => i.code === "page_frame_shape_unsupported")).toBe(true);
  });

  it("warns when a rectangular page frame clips a rounded_rectangle die-cut outline", () => {
    const roundedShape: LabelShape = { kind: "rounded_rectangle", corner_radius_mm: 3 };
    const doc = createDefaultUnifiedDocument({
      colorMode: "monochrome",
      widthMm: 40,
      heightMm: 20,
      dpi: 300,
    });
    doc.canvas.margins_mm = { top: 0, right: 0, bottom: 0, left: 0 };
    doc.canvas.label_shape = roundedShape;
    doc.page_frame = createPageFrameSpec("single", "monochrome", { insetMm: 0, strokeScale: 1 });

    const issues = collectDocumentIssues(doc, { labelShape: roundedShape });
    expect(issues.some((i) => i.code === "page_frame_outline_overflow")).toBe(true);

    // Increasing inset past corner cut clears the warning
    doc.page_frame = createPageFrameSpec("single", "monochrome", { insetMm: 2, strokeScale: 1 });
    const clearIssues = collectDocumentIssues(doc, { labelShape: roundedShape });
    expect(clearIssues.some((i) => i.code === "page_frame_outline_overflow")).toBe(false);
  });

  it("keeps zero-margin zero-inset QL 24dia contour frames strictly inside RoundMask with sub-pixel anti-alias clearance", () => {
    const spanMm = (236 * 25.4) / 300;
    const radiusMm = spanMm / 2;
    const roundShape: LabelShape = { kind: "round" };

    for (const [colorMode, ids] of [
      ["monochrome", CONTOUR_MONO_IDS],
      ["full_color", CONTOUR_COLOR_IDS],
    ] as const) {
      for (const frameId of ids) {
        const doc = createDefaultUnifiedDocument({
          colorMode,
          widthMm: spanMm,
          heightMm: spanMm,
          dpi: 300,
          marginPreset: "none",
        });
        doc.canvas.label_shape = roundShape;
        doc.page_frame = createPageFrameSpec(frameId, colorMode, { insetMm: 0, strokeScale: 1 });

        const points = captureRenderedFramePointsMm(doc, { labelShape: roundShape });
        expect(points.length, `${colorMode}/${frameId}`).toBeGreaterThan(20);
        let maxDist = 0;
        for (const [xMm, yMm] of points) {
          const dist = Math.hypot(xMm - radiusMm, yMm - radiusMm);
          if (dist > maxDist) maxDist = dist;
        }
        // Strictly inside radius by >= 0.08 mm so 300 DPI anti-aliased pixels stay inside RoundMask::allows.
        expect(maxDist, `${colorMode}/${frameId}`).toBeLessThanOrEqual(radiusMm - 0.08);

        // Verify continuous ellipse paths use 90° quarter arcs (never 180° large-arc-flag=1 loops).
        const entry = getUnifiedFrame(frameId);
        expect(entry, `${colorMode}/${frameId}`).toBeDefined();
        for (const contour of ["round", "oval"] as const) {
          const paths = entry?.render({
            widthMm: contour === "round" ? spanMm : 36,
            heightMm: spanMm,
            strokeScale: 1,
            contour,
          });
          expect(paths?.length ?? 0, `${colorMode}/${frameId}/${contour}`).toBeGreaterThan(0);
          for (const p of paths ?? []) {
            expect(p.d, `${colorMode}/${frameId}/${contour}`).not.toMatch(
              /\bA\S+\s+\S+\s+0\s+1\s+[01]/,
            );
          }
        }
      }
    }
  });
});
