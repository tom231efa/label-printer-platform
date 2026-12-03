// @vitest-environment happy-dom
import { describe, expect, it } from "vitest";
import { FRAMES, PATTERNS, STICKERS } from "../assets/catalog.ts";
import { createAssetRegistry } from "../canvas/asset-registry.ts";
import {
  autoLengthUnifiedDocument,
  exportUnifiedPage,
  exportUnifiedPages,
  exportUnifiedPng,
  prepareUnifiedColorPages,
  prepareUnifiedMonoPages,
} from "../canvas/export/index.ts";
import { collectDocumentIssues } from "../features/status-bar/index.ts";
import {
  BICOLOR_RED,
  createDefaultUnifiedDocument,
  type UnifiedColorMode,
} from "../model/index.ts";
import type { PrintCapabilities, PrintModeProfile } from "../shared-mono/index.ts";
import { createUnifiedObject } from "../store/index.ts";
import { makeDataView } from "./unified-geometry-autofit-test-helpers.ts";

function installStub2DCanvas() {
  const origGetContext = HTMLCanvasElement.prototype.getContext;
  const origToDataURL = HTMLCanvasElement.prototype.toDataURL;
  HTMLCanvasElement.prototype.getContext = function getContext(
    this: HTMLCanvasElement,
    type: string,
  ) {
    if (type !== "2d") return null;
    const ctx = {
      canvas: this,
      fillStyle: "#ffffff",
      strokeStyle: "#000000",
      lineWidth: 1,
      lineCap: "butt",
      lineJoin: "miter",
      globalAlpha: 1,
      imageSmoothingEnabled: true,
      font: "12px sans-serif",
      textBaseline: "top",
      textAlign: "left",
      save() {},
      restore() {},
      scale() {},
      translate() {},
      rotate() {},
      beginPath() {},
      closePath() {},
      moveTo() {},
      lineTo() {},
      quadraticCurveTo() {},
      bezierCurveTo() {},
      ellipse() {},
      rect() {},
      arc() {},
      clip() {},
      fill() {},
      stroke() {},
      fillRect() {},
      strokeRect() {},
      clearRect() {},
      drawImage() {},
      fillText() {},
      strokeText() {},
      setLineDash() {},
      measureText: (txt: string) => ({ width: txt.length * 8 }),
      getImageData: (_x: number, _y: number, w: number, h: number) => ({
        width: w,
        height: h,
        data: new Uint8ClampedArray(w * h * 4),
      }),
      putImageData() {},
    };
    return ctx as unknown as CanvasRenderingContext2D;
  } as typeof HTMLCanvasElement.prototype.getContext;
  HTMLCanvasElement.prototype.toDataURL = function toDataURL() {
    const w = this.width || 1;
    const h = this.height || 1;
    const header = Buffer.alloc(24);
    header.writeUInt32BE(w, 16);
    header.writeUInt32BE(h, 20);
    return `data:image/png;base64,${header.toString("base64")}`;
  };
  return () => {
    HTMLCanvasElement.prototype.getContext = origGetContext;
    HTMLCanvasElement.prototype.toDataURL = origToDataURL;
  };
}

function makeMockMonoService() {
  return {
    assets: createAssetRegistry({ stickers: STICKERS, patterns: PATTERNS, frames: FRAMES }),
    convertMonochromeImage: async (pngBase64: string) => {
      const buf = Buffer.from(pngBase64, "base64");
      const width = buf.length >= 24 ? buf.readUInt32BE(16) : 1;
      const height = buf.length >= 24 ? buf.readUInt32BE(20) : 1;
      return {
        png_base64: pngBase64,
        width,
        height,
        black_ratio: 0.08,
        warnings: [],
      };
    },
  };
}

describe("Should-fix: visible page frames and non-white backgrounds count as printable content consistently across all 3 modes", () => {
  const sampleFrameId = FRAMES[0]?.id ?? "frame-simple-rect";

  it("allows printing a page-frame-only label (fixed & auto length) across monochrome, bicolor_black_red, and full_color", async () => {
    const restore = installStub2DCanvas();
    try {
      const modes: UnifiedColorMode[] = ["monochrome", "bicolor_black_red", "full_color"];
      for (const colorMode of modes) {
        for (const lengthMode of ["fixed", "auto"] as const) {
          const doc = createDefaultUnifiedDocument({
            colorMode,
            widthMm: 60,
            heightMm: colorMode === "bicolor_black_red" ? 62 : 24,
            dpi: 300,
          });
          doc.canvas.length_mode = lengthMode;
          doc.page_frame = {
            frame_id: sampleFrameId,
            primary_color: "#000000",
            secondary_color: BICOLOR_RED,
            inset_mm: 0,
            stroke_scale: 1,
          };

          if (lengthMode === "auto") {
            const autoDoc = autoLengthUnifiedDocument(doc, { fitText: true });
            expect(autoDoc.canvas.width_mm).toBeGreaterThanOrEqual(1);
          }

          const batch = await exportUnifiedPages(
            doc,
            {},
            { rasterizeMonochrome: colorMode === "monochrome" },
            makeMockMonoService(),
          );
          expect(batch.pages, `${colorMode}/${lengthMode}`).toHaveLength(1);
          expect(batch.pages[0]?.widthPx).toBeGreaterThan(0);
          expect(batch.pages[0]?.heightPx).toBeGreaterThan(0);

          const png = await exportUnifiedPng(doc, {
            targetSpec: { rasterizeMonochrome: colorMode === "monochrome" },
            services: makeMockMonoService(),
          });
          expect(png.widthPx, `${colorMode}/${lengthMode} png`).toBeGreaterThan(0);
          expect(png.heightPx, `${colorMode}/${lengthMode} png`).toBeGreaterThan(0);
        }
      }
    } finally {
      restore();
    }
  });

  it("rejects truly blank white labels consistently with '标签没有内容' across all 3 color modes in both batch print and single PNG (fixed & auto)", async () => {
    const restore = installStub2DCanvas();
    try {
      const modes: UnifiedColorMode[] = ["monochrome", "bicolor_black_red", "full_color"];
      for (const colorMode of modes) {
        for (const lengthMode of ["fixed", "auto"] as const) {
          const emptyDoc = createDefaultUnifiedDocument({
            colorMode,
            widthMm: 60,
            heightMm: colorMode === "bicolor_black_red" ? 62 : 24,
            dpi: 300,
          });
          emptyDoc.canvas.length_mode = lengthMode;

          await expect(
            exportUnifiedPages(
              emptyDoc,
              {},
              { rasterizeMonochrome: colorMode === "monochrome" },
              makeMockMonoService(),
            ),
            `${colorMode}/${lengthMode} batch`,
          ).rejects.toThrow(/^标签没有内容$/);

          await expect(
            exportUnifiedPng(emptyDoc, {
              targetSpec: { rasterizeMonochrome: colorMode === "monochrome" },
              services: makeMockMonoService(),
            }),
            `${colorMode}/${lengthMode} png`,
          ).rejects.toThrow(/^标签没有内容$/);
        }
      }
    } finally {
      restore();
    }
  });

  it("counts non-white background in bicolor/full_color and printable cut lines in monochrome as printable content", async () => {
    const restore = installStub2DCanvas();
    try {
      const bgDoc = createDefaultUnifiedDocument({
        colorMode: "full_color",
        widthMm: 50,
        heightMm: 25,
        dpi: 300,
      });
      bgDoc.background = { kind: "color", color: "#FFE600" };
      const bgBatch = await prepareUnifiedColorPages(bgDoc, {}, {}, makeMockMonoService());
      expect(bgBatch.pages).toHaveLength(1);

      const cutDoc = createDefaultUnifiedDocument({
        colorMode: "monochrome",
        widthMm: 50,
        heightMm: 24,
        dpi: 300,
      });
      cutDoc.canvas.cut_lines = [
        {
          id: "cut_1",
          shape: "rectangle",
          x_mm: 5,
          y_mm: 2,
          width_mm: 40,
          height_mm: 20,
          rotation_deg: 0,
          printable: true,
        },
      ];
      const cutBatch = await prepareUnifiedMonoPages(
        cutDoc,
        {},
        { rasterizeMonochrome: true },
        makeMockMonoService(),
      );
      expect(cutBatch.pages).toHaveLength(1);
    } finally {
      restore();
    }
  });

  it("Blocker 1: auto-length QL 62mm bicolor rect at x=-5,y=4mm reports paper_overflow and blocks batch, single PNG, and single-page export across all 3 modes", async () => {
    const restore = installStub2DCanvas();
    try {
      for (const colorMode of ["monochrome", "bicolor_black_red", "full_color"] as const) {
        const doc = createDefaultUnifiedDocument({
          colorMode,
          widthMm: 60,
          heightMm: colorMode === "bicolor_black_red" ? 62 : 24,
          dpi: 300,
          orientation: "landscape",
          marginPreset: "none",
          bleedMm: 0,
        });
        doc.canvas.length_mode = "auto";
        doc.objects.push(
          createUnifiedObject("shape", doc, {
            shape_kind: "rect",
            x_mm: -5,
            y_mm: 4,
            width_mm: 3,
            height_mm: 4,
            fill_pattern: "solid",
            fill_color: "#000000",
            stroke_width_mm: 0,
          }),
        );

        // Status bar MUST warn paper_overflow (auto-length only relaxes trailing feed end)
        const issues = collectDocumentIssues(doc);
        expect(
          issues.some((it) => it.code === "paper_overflow"),
          `${colorMode} issues=${JSON.stringify(issues)}`,
        ).toBe(true);

        // All 3 export/print paths MUST reject fully clipped blank output before submission
        await expect(
          exportUnifiedPages(
            doc,
            {},
            { rasterizeMonochrome: colorMode === "monochrome" },
            makeMockMonoService(),
          ),
          `${colorMode} batch`,
        ).rejects.toThrow("内容全部超出可打印区");

        await expect(
          exportUnifiedPng(doc, {
            targetSpec: { rasterizeMonochrome: colorMode === "monochrome" },
            services: makeMockMonoService(),
          }),
          `${colorMode} png`,
        ).rejects.toThrow("内容全部超出可打印区");

        await expect(
          exportUnifiedPage(
            doc,
            { rasterizeMonochrome: colorMode === "monochrome" },
            {},
            makeMockMonoService(),
          ),
          `${colorMode} single`,
        ).rejects.toThrow("内容全部超出可打印区");
      }
    } finally {
      restore();
    }
  });

  it("Blocker 1: blocks hardware leading-margin full clip (PT), over-max-length auto-length, empty data row, and monochrome black_ratio=0", async () => {
    const restore = installStub2DCanvas();
    try {
      // 1. PT continuous tape with 2mm hardware leading/trailing feed margin (14 dots @ 180dpi ≈ 1.98mm);
      //    sole object lies completely inside x=[0.2..1.5]
      const ptProfile: PrintModeProfile = {
        id: "pt-24",
        tape_width_mm: 24,
        head_dpi: 180,
        feed_dpi: 180,
        printable_height_points: 128,
        min_length_dots: 142,
        max_length_dots: 7087,
        margin_dots: 15,
        min_margin_dots: 15,
        max_margin_dots: 708,
        media_code: "24",
        media_shape: "continuous",
      };
      const ptCaps: PrintCapabilities = {
        native: true,
        adapter: "brother_pt",
        model: "PT-P750W",
        modes: [ptProfile],
        fields: {
          margin_mm: {
            supported: true,
            adjustable: true,
            min: (15 * 25.4) / 180,
            max: 100,
            continuous_min: (15 * 25.4) / 180,
            continuous_max: 100,
          },
        },
      };

      const ptDoc = createDefaultUnifiedDocument({
        colorMode: "monochrome",
        widthMm: 50,
        heightMm: 18,
        dpi: 180,
        orientation: "landscape",
        marginPreset: "none",
      });
      ptDoc.canvas.length_mode = "auto";
      ptDoc.objects.push(
        createUnifiedObject("shape", ptDoc, {
          shape_kind: "rect",
          x_mm: 0.2,
          y_mm: 4,
          width_mm: 1.3,
          height_mm: 6,
          fill_pattern: "solid",
          fill_color: "#000000",
        }),
      );
      const ptIssues = collectDocumentIssues(ptDoc, {
        capabilities: ptCaps,
        profile: ptProfile,
      });
      expect(ptIssues.some((it) => it.code === "margin_overflow")).toBe(true);
      await expect(
        exportUnifiedPages(
          ptDoc,
          {},
          { capabilities: ptCaps, profile: ptProfile, rasterizeMonochrome: true },
          makeMockMonoService(),
        ),
      ).rejects.toThrow("内容全部超出可打印区");

      // 2. Auto-length exceeding device max length reports paper_overflow in status bar and rejects batch
      const overMaxDoc = createDefaultUnifiedDocument({
        colorMode: "full_color",
        widthMm: 50,
        heightMm: 25,
        dpi: 320,
        orientation: "landscape",
        marginPreset: "small",
      });
      overMaxDoc.canvas.length_mode = "auto";
      overMaxDoc.objects.push(
        createUnifiedObject("shape", overMaxDoc, {
          shape_kind: "rect",
          x_mm: 5,
          y_mm: 5,
          width_mm: 430, // VC-500W max is 420mm
          height_mm: 10,
          fill_pattern: "solid",
          fill_color: "#000000",
        }),
      );
      expect(collectDocumentIssues(overMaxDoc).some((it) => it.code === "paper_overflow")).toBe(
        true,
      );
      await expect(exportUnifiedPages(overMaxDoc, {}, {}, makeMockMonoService())).rejects.toThrow(
        /长度超出/,
      );

      // 3. Empty data-merge row producing blank text is rejected with row number
      const mergeDoc = createDefaultUnifiedDocument({
        colorMode: "bicolor_black_red",
        widthMm: 60,
        heightMm: 62,
        dpi: 300,
      });
      mergeDoc.objects.push(
        createUnifiedObject("text", mergeDoc, {
          content: "{{name}}",
          x_mm: 10,
          y_mm: 10,
          width_mm: 30,
          height_mm: 10,
        }),
      );
      await expect(
        exportUnifiedPages(
          mergeDoc,
          {
            dataView: makeDataView([{ name: "OK" }, { name: "   " }]),
          },
          {},
          makeMockMonoService(),
        ),
      ).rejects.toThrow("第 2 行：标签没有内容");

      // 4. Monochrome rasterizer returning black_ratio === 0 is blocked before submission
      const monoDoc = createDefaultUnifiedDocument({
        colorMode: "monochrome",
        widthMm: 50,
        heightMm: 24,
        dpi: 300,
      });
      monoDoc.objects.push(
        createUnifiedObject("shape", monoDoc, {
          shape_kind: "rect",
          x_mm: 10,
          y_mm: 5,
          width_mm: 10,
          height_mm: 10,
          fill_pattern: "solid",
          fill_color: "#000000",
        }),
      );
      await expect(
        exportUnifiedPages(
          monoDoc,
          {},
          { rasterizeMonochrome: true },
          {
            ...makeMockMonoService(),
            convertMonochromeImage: async (pngBase64: string) => {
              const buf = Buffer.from(pngBase64, "base64");
              return {
                png_base64: pngBase64,
                width: buf.length >= 24 ? buf.readUInt32BE(16) : 1,
                height: buf.length >= 24 ? buf.readUInt32BE(20) : 1,
                black_ratio: 0,
                warnings: [],
              };
            },
          },
        ),
      ).rejects.toThrow("标签没有内容");
    } finally {
      restore();
    }
  });
});
