// @vitest-environment happy-dom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { createDefaultUnifiedDocument, type UnifiedDocument } from "../../model/index.ts";
import type { PrintCapabilities, PrintModeProfile } from "../../shared-mono/index.ts";
import { createUnifiedObject } from "../../store/index.ts";
import { EMPTY_ASSET_REGISTRY } from "../asset-registry.ts";
import { UnifiedExportDialog } from "./UnifiedExportDialog.tsx";
import { computeUnifiedExportPreviewSummary } from "./unified-export-summary.ts";
import { exportUnifiedPng } from "./unified-exporter.ts";

/** Builds a minimal valid PNG header with the requested width/height for canvas toDataURL mocks. */
function makeStubPngBase64(width: number, height: number): string {
  const bytes = new Uint8Array(24);
  bytes.set([137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82], 0);
  const view = new DataView(bytes.buffer);
  view.setUint32(16, Math.max(1, Math.round(width)), false);
  view.setUint32(20, Math.max(1, Math.round(height)), false);
  return Buffer.from(bytes).toString("base64");
}

function readStubPngDimensions(base64: string): { width: number; height: number } {
  const buf = Buffer.from(base64, "base64");
  const view = new DataView(buf.buffer, buf.byteOffset, buf.byteLength);
  return { width: view.getUint32(16, false), height: view.getUint32(20, false) };
}

function installDeterministicCanvas() {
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
    measureText: (text: string) => ({ width: Math.max(4, text.length * 6) }),
    getImageData: (_x: number, _y: number, w: number, h: number) => {
      const data = new Uint8ClampedArray(Math.max(1, w) * Math.max(1, h) * 4).fill(255);
      data[0] = 0;
      data[1] = 0;
      data[2] = 0;
      return { width: w, height: h, data };
    },
    putImageData: noop,
    createPattern: () => ({}),
    imageSmoothingEnabled: true,
    fillStyle: "#000000",
    strokeStyle: "#000000",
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
  vi.spyOn(HTMLCanvasElement.prototype, "toDataURL").mockImplementation(function (
    this: HTMLCanvasElement,
  ) {
    return `data:image/png;base64,${makeStubPngBase64(this.width, this.height)}`;
  });
  vi.spyOn(HTMLCanvasElement.prototype, "toBlob").mockImplementation(function (
    this: HTMLCanvasElement,
    cb,
  ) {
    cb(
      new Blob([Buffer.from(makeStubPngBase64(this.width, this.height), "base64")], {
        type: "image/png",
      }),
    );
  });
}

const PT_12_CAPS: PrintCapabilities = {
  native: true,
  adapter: "brother_raster",
  fields: {
    margin_mm: { supported: true, adjustable: true, min: 2, max: 127 },
  },
};

const PT_12_PROFILE: PrintModeProfile = {
  id: "standard",
  feed_dpi: 360,
  head_dpi: 360,
  printable_height_points: 125,
  min_length_dots: 50,
  max_length_dots: 14000,
  min_margin_dots: 28,
  max_margin_dots: 1800,
  margin_dots: 28,
  tape_width_mm: 12,
};

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

describe("Should-fix #5: UnifiedExportDialog pixel summary matches actual exported PNG", () => {
  it("matches PT 12 mm auto-length and fixed-length PNG pixel dimensions with useDeviceResolution ON and OFF (landscape & portrait)", async () => {
    installDeterministicCanvas();
    const convertStub = vi.fn(async (pngBase64: string) => {
      const dims = readStubPngDimensions(pngBase64);
      return {
        png_base64: pngBase64,
        width: dims.width,
        height: dims.height,
        black_ratio: 0.1,
        warnings: [],
      };
    });
    const monoServices = {
      assets: EMPTY_ASSET_REGISTRY,
      convertMonochromeImage: convertStub,
    };

    for (const lengthMode of ["auto", "fixed"] as const) {
      for (const orientation of ["landscape", "portrait"] as const) {
        const isPortrait = orientation === "portrait";
        const crossMm = (PT_12_PROFILE.printable_height_points * 25.4) / PT_12_PROFILE.head_dpi;
        const doc: UnifiedDocument = createDefaultUnifiedDocument({
          colorMode: "monochrome",
          widthMm: isPortrait ? crossMm : 20,
          heightMm: isPortrait ? 20 : crossMm,
          dpi: 360,
          orientation,
          marginPreset: "small",
        });
        doc.canvas.length_mode = lengthMode;
        doc.canvas.margins_mm = { top: 2, right: 2, bottom: 2, left: 2 };
        // Short 2 mm square placed near the leading margin so auto-length stays below PT minFinalMm (106 dots)
        doc.objects.push(
          createUnifiedObject("shape", doc, {
            id: "s-1",
            x_mm: isPortrait ? 2 : 2.3,
            y_mm: isPortrait ? 2.3 : 2,
            width_mm: 2,
            height_mm: 2,
            fill_pattern: "solid",
            fill_color: "#000000",
          }),
        );

        for (const useDeviceResolution of [true, false]) {
          for (const useMonoSvc of [false, true]) {
            const services = useMonoSvc ? monoServices : { assets: EMPTY_ASSET_REGISTRY };
            const summary = computeUnifiedExportPreviewSummary({
              doc,
              selectedOnly: false,
              selectedIds: ["s-1"],
              useDeviceResolution,
              includeBleed: false,
              deviceProfile: PT_12_PROFILE,
              capabilities: PT_12_CAPS,
              services,
            });
            const exported = await exportUnifiedPng(doc, {
              useDeviceResolution,
              targetSpec: {
                profile: PT_12_PROFILE,
                capabilities: PT_12_CAPS,
                ...(useMonoSvc ? {} : { rasterizeMonochrome: false }),
              },
              services,
            });

            const tag = `length=${lengthMode} orient=${orientation} devRes=${String(useDeviceResolution)} monoSvc=${String(useMonoSvc)}`;
            expect(summary.widthPx, `${tag} widthPx`).toBe(exported.widthPx);
            expect(summary.heightPx, `${tag} heightPx`).toBe(exported.heightPx);
          }
        }

        // Verify dialog UI matches actual PNG when toggling "设备分辨率" ON -> OFF (reproduces 106 vs 94 px bug)
        if (lengthMode === "auto" && orientation === "landscape") {
          render(
            <UnifiedExportDialog
              open
              document={doc}
              selectedIds={["s-1"]}
              deviceProfile={PT_12_PROFILE}
              capabilities={PT_12_CAPS}
              services={monoServices}
              onClose={vi.fn()}
            />,
          );
          const pngOn = await exportUnifiedPng(doc, {
            useDeviceResolution: true,
            targetSpec: {
              profile: PT_12_PROFILE,
              capabilities: PT_12_CAPS,
            },
            services: monoServices,
          });
          expect(screen.getByTestId("export-pixel-summary").textContent).toBe(
            `${String(pngOn.widthPx)} × ${String(pngOn.heightPx)} px`,
          );

          fireEvent.click(screen.getByTestId("export-toggle-device-res"));
          const pngOff = await exportUnifiedPng(doc, {
            useDeviceResolution: false,
            targetSpec: {
              profile: PT_12_PROFILE,
              capabilities: PT_12_CAPS,
            },
            services: monoServices,
          });
          // Must match downloaded PNG exactly (e.g. 90..94 px, NOT stale 106-dot PT minimum!)
          expect(pngOff.widthPx).toBeLessThan(106);
          expect(pngOff.heightPx).toBe(125);
          expect(screen.getByTestId("export-pixel-summary").textContent).toBe(
            `${String(pngOff.widthPx)} × ${String(pngOff.heightPx)} px`,
          );
          cleanup();
        }
      }
    }
  });

  it("matches selected-only PNG and full-color bleed ON/OFF pixel dimensions exactly", async () => {
    installDeterministicCanvas();
    const vcDoc = createDefaultUnifiedDocument({
      colorMode: "full_color",
      widthMm: 50,
      heightMm: 50,
      dpi: 320,
      bleedMm: 2,
    });
    vcDoc.canvas.length_mode = "auto";
    vcDoc.objects.push(
      createUnifiedObject("shape", vcDoc, {
        id: "box-1",
        x_mm: 5,
        y_mm: 6,
        width_mm: 18,
        height_mm: 12,
        fill_pattern: "solid",
        fill_color: "#2255AA",
      }),
    );

    for (const selectedOnly of [false, true]) {
      for (const includeBleed of [true, false]) {
        const summary = computeUnifiedExportPreviewSummary({
          doc: vcDoc,
          selectedOnly,
          selectedIds: ["box-1"],
          useDeviceResolution: false,
          includeBleed: !selectedOnly && includeBleed,
        });
        const exported = await exportUnifiedPng(vcDoc, {
          selectedOnly,
          selectedIds: ["box-1"],
          useDeviceResolution: false,
          targetSpec: { includeBleed: !selectedOnly && includeBleed },
          services: { assets: EMPTY_ASSET_REGISTRY },
        });
        expect(summary.widthPx).toBe(exported.widthPx);
        expect(summary.heightPx).toBe(exported.heightPx);
      }
    }
  });

  it("keeps user device-resolution toggle unchecked when deviceProfile reference refreshes and never hides summary on out-of-range canvas", () => {
    const oversizedDoc = createDefaultUnifiedDocument({
      colorMode: "monochrome",
      widthMm: 30,
      heightMm: 24,
      dpi: 360,
    });
    oversizedDoc.canvas.length_mode = "auto";
    const summary = computeUnifiedExportPreviewSummary({
      doc: oversizedDoc,
      selectedOnly: false,
      selectedIds: [],
      useDeviceResolution: true,
      includeBleed: false,
      deviceProfile: PT_12_PROFILE,
      capabilities: PT_12_CAPS,
    });
    expect(summary.widthPx).toBeGreaterThan(0);
    expect(summary.heightPx).toBeGreaterThan(0);

    const normalDoc = createDefaultUnifiedDocument({
      colorMode: "monochrome",
      widthMm: 30,
      heightMm: (PT_12_PROFILE.printable_height_points * 25.4) / PT_12_PROFILE.head_dpi,
      dpi: 360,
    });
    normalDoc.canvas.length_mode = "auto";
    const { rerender } = render(
      <UnifiedExportDialog
        open
        document={normalDoc}
        deviceProfile={{ ...PT_12_PROFILE }}
        capabilities={PT_12_CAPS}
        onClose={() => {}}
      />,
    );
    const toggle = screen.getByTestId("export-toggle-device-res");
    expect(toggle.getAttribute("aria-checked")).toBe("true");
    fireEvent.click(toggle);
    expect(toggle.getAttribute("aria-checked")).toBe("false");

    // Re-rendering with a new deviceProfile object identity while open must NOT reset the user's toggle!
    rerender(
      <UnifiedExportDialog
        open
        document={normalDoc}
        deviceProfile={{ ...PT_12_PROFILE }}
        capabilities={PT_12_CAPS}
        onClose={() => {}}
      />,
    );
    expect(screen.getByTestId("export-toggle-device-res").getAttribute("aria-checked")).toBe(
      "false",
    );
  });
});
