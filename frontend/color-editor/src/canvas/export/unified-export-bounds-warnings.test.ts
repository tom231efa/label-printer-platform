// @vitest-environment happy-dom
import { beforeEach, describe, expect, it, vi } from "vitest";
import { t } from "../../i18n/index.ts";
import { createDefaultUnifiedDocument } from "../../model/index.ts";
import { createUnifiedObject, evaluateDocumentBoundsIssues } from "../../store/index.ts";
import { EMPTY_ASSET_REGISTRY } from "../asset-registry.ts";
import { exportUnifiedPages, exportUnifiedPng } from "./index.ts";

const TINY_PNG_BASE64 =
  "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";

function mockCanvas2d(): void {
  const noop = () => {};
  const ctxStub = {
    save: noop,
    restore: noop,
    scale: noop,
    translate: noop,
    rotate: noop,
    beginPath: noop,
    closePath: noop,
    rect: noop,
    clip: noop,
    moveTo: noop,
    lineTo: noop,
    quadraticCurveTo: noop,
    bezierCurveTo: noop,
    ellipse: noop,
    arc: noop,
    fill: noop,
    stroke: noop,
    fillRect: noop,
    strokeRect: noop,
    clearRect: noop,
    fillText: noop,
    strokeText: noop,
    drawImage: noop,
    setLineDash: noop,
    setTransform: noop,
    getTransform: () => ({ a: 1, b: 0, c: 0, d: 1, e: 0, f: 0 }),
    measureText: (text: string) => ({ width: text.length * 6 }),
    getImageData: (_x: number, _y: number, w: number, h: number) => ({
      width: w,
      height: h,
      data: new Uint8ClampedArray(Math.max(1, w) * Math.max(1, h) * 4).fill(255),
    }),
    putImageData: noop,
    createPattern: () => ({}),
    imageSmoothingEnabled: true,
    fillStyle: "#000",
    strokeStyle: "#000",
    lineWidth: 1,
    lineJoin: "miter",
    lineCap: "butt",
    miterLimit: 10,
    globalAlpha: 1,
    font: "12px sans-serif",
    textAlign: "left",
    textBaseline: "alphabetic",
    shadowColor: "transparent",
    shadowBlur: 0,
    shadowOffsetX: 0,
    shadowOffsetY: 0,
  };
  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockImplementation(
    () => ctxStub as unknown as CanvasRenderingContext2D,
  );
  vi.spyOn(HTMLCanvasElement.prototype, "toDataURL").mockImplementation(
    () => `data:image/png;base64,${TINY_PNG_BASE64}`,
  );
  vi.spyOn(HTMLCanvasElement.prototype, "toBlob").mockImplementation((cb) => {
    cb(new Blob([Uint8Array.from([137, 80, 78, 71])], { type: "image/png" }));
  });
}

describe("single PNG export bounds warnings match status bar & batch across all 3 modes", () => {
  beforeEach(() => {
    vi.restoreAllMocks();
    mockCanvas2d();
  });

  it("emits paper_overflow warning in both exportUnifiedPng and exportUnifiedPages for all 3 color modes", async () => {
    for (const colorMode of ["monochrome", "bicolor_black_red", "full_color"] as const) {
      const doc = createDefaultUnifiedDocument({
        colorMode,
        widthMm: 60,
        heightMm: 20,
        dpi: 300,
        marginPreset: "none",
        bleedMm: 0,
      });
      doc.canvas.margins_mm = { top: 1, right: 1, bottom: 1, left: 1 };
      doc.objects.push(
        createUnifiedObject("shape", doc, {
          shape_kind: "rect",
          x_mm: -1,
          y_mm: 4,
          width_mm: 10,
          height_mm: 8,
          fill_pattern: "solid",
          fill_color: "#000000",
        }),
      );

      const boundsEval = evaluateDocumentBoundsIssues(doc);
      expect(boundsEval.paperOverflowObjId).toBeTruthy();

      const pngRes = await exportUnifiedPng(doc, {
        services: { assets: EMPTY_ASSET_REGISTRY },
        targetSpec: { draft: false, includeBleed: false, rasterizeMonochrome: false },
      });
      expect(pngRes.warnings, `${colorMode} exportUnifiedPng`).toContain(
        t("issues.doc.paperOverflow"),
      );

      const batchRes = await exportUnifiedPages(
        doc,
        {},
        { draft: false, includeBleed: false, rasterizeMonochrome: false },
        { assets: EMPTY_ASSET_REGISTRY },
      );
      expect(batchRes.warnings, `${colorMode} exportUnifiedPages`).toContain(
        t("issues.doc.paperOverflow"),
      );
    }
  });

  it("emits margin_overflow warning consistently and returns empty warnings when object stays in safe area", async () => {
    for (const colorMode of ["monochrome", "bicolor_black_red", "full_color"] as const) {
      const doc = createDefaultUnifiedDocument({
        colorMode,
        widthMm: 60,
        heightMm: 20,
        dpi: 300,
        marginPreset: "none",
        bleedMm: 0,
      });
      doc.canvas.margins_mm = { top: 2, right: 2, bottom: 2, left: 2 };
      const rect = createUnifiedObject("shape", doc, {
        shape_kind: "rect",
        x_mm: 0.5,
        y_mm: 4,
        width_mm: 10,
        height_mm: 8,
        fill_pattern: "solid",
        fill_color: "#000000",
      });
      doc.objects.push(rect);

      const pngWarn = await exportUnifiedPng(doc, {
        services: { assets: EMPTY_ASSET_REGISTRY },
        targetSpec: { draft: false, includeBleed: false, rasterizeMonochrome: false },
      });
      expect(pngWarn.warnings, `${colorMode} margin overflow`).toContain(
        t("issues.doc.marginOverflow"),
      );

      // Moving inside safe area clears warnings in all 3 modes
      rect.x_mm = 4;
      const pngClean = await exportUnifiedPng(doc, {
        services: { assets: EMPTY_ASSET_REGISTRY },
        targetSpec: { draft: false, includeBleed: false, rasterizeMonochrome: false },
      });
      expect(pngClean.warnings, `${colorMode} clean`).toEqual([]);
    }
  });
});
