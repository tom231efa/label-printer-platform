// @vitest-environment happy-dom
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import {
  createDefaultUnifiedDocument,
  type UnifiedBarcodeObject,
  type UnifiedDocument,
} from "../../model/index.ts";
import type { PrintCapabilities, PrintModeProfile } from "../../shared-mono/index.ts";
import {
  clearBarcodeBitmapMetrics,
  createUnifiedObject,
  registerBarcodeBitmapMetrics,
} from "../../store/index.ts";
import { EMPTY_ASSET_REGISTRY } from "../asset-registry.ts";
import { UnifiedExportDialog } from "./UnifiedExportDialog.tsx";
import { computeUnifiedExportPreviewSummary } from "./unified-export-summary.ts";
import { exportUnifiedPng } from "./unified-exporter.ts";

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

const PT_24_CAPS: PrintCapabilities = {
  native: true,
  adapter: "brother_raster",
  fields: {
    margin_mm: { supported: true, adjustable: true, min: 2, max: 127 },
  },
};

const PT_24_PROFILE: PrintModeProfile = {
  id: "standard",
  feed_dpi: 360,
  head_dpi: 360,
  printable_height_points: 320,
  min_length_dots: 50,
  max_length_dots: 14000,
  min_margin_dots: 28,
  max_margin_dots: 1800,
  margin_dots: 28,
  tape_width_mm: 24,
};

function makeBarcodeDraft(opts: {
  symbology: string;
  content: string;
  widthMm?: number;
  heightMm?: number;
  scale?: number;
  barHeight?: number;
  sizeMode?: "px" | "mm";
  narrowBarMm?: number;
  barHeightMm?: number;
  colorMode?: "monochrome" | "bicolor_black_red" | "full_color";
  dpi?: number;
}): UnifiedDocument {
  const colorMode = opts.colorMode ?? "monochrome";
  const crossMm = (PT_24_PROFILE.printable_height_points * 25.4) / PT_24_PROFILE.head_dpi;
  const doc = createDefaultUnifiedDocument({
    colorMode,
    widthMm: colorMode === "monochrome" ? 20 : colorMode === "bicolor_black_red" ? 62 : 50,
    heightMm: colorMode === "monochrome" ? Number(crossMm.toFixed(2)) : 30,
    dpi: opts.dpi ?? 300,
    orientation: "landscape",
    marginPreset: "small",
  });
  doc.canvas.length_mode = "auto";
  doc.canvas.margins_mm = { top: 2, right: 2, bottom: 2, left: 2 };
  const barcode = createUnifiedObject("barcode", doc, {
    id: "bc-r3d",
    x_mm: 2,
    y_mm: 2,
    width_mm: opts.widthMm ?? 5,
    height_mm: opts.heightMm ?? 4,
    symbology: opts.symbology,
    content: opts.content,
    size_mode: opts.sizeMode ?? "px",
    scale: opts.scale ?? 2,
    bar_height: opts.barHeight ?? 40,
    ...(opts.narrowBarMm !== undefined ? { narrow_bar_mm: opts.narrowBarMm } : {}),
    ...(opts.barHeightMm !== undefined ? { bar_height_mm: opts.barHeightMm } : {}),
  }) as UnifiedBarcodeObject;
  doc.objects.push(barcode);
  return doc;
}

function makeMockBarcodeServices(
  resolveDims: (body: Record<string, unknown>) => { width: number; height: number },
) {
  const generateBarcode = vi.fn(async (body: Record<string, unknown>) => {
    const dims = resolveDims(body);
    return {
      png_base64: makeStubPngBase64(dims.width, dims.height),
      effective_scale: Number(body.scale ?? 2),
    };
  });
  const convertMonochromeImage = vi.fn(async (pngBase64: string) => {
    const dims = readStubPngDimensions(pngBase64);
    return {
      png_base64: pngBase64,
      width: dims.width,
      height: dims.height,
      black_ratio: 0.15,
      warnings: [],
    };
  });
  const inlineImageLoader = vi.fn(async (src: string) => {
    const b64 = src.split(",")[1] ?? "";
    const dims = readStubPngDimensions(b64);
    return { width: dims.width, height: dims.height } as unknown as HTMLCanvasElement;
  });
  return {
    assets: EMPTY_ASSET_REGISTRY,
    generateBarcode,
    convertMonochromeImage,
    inlineImageLoader,
  };
}

afterEach(() => {
  cleanup();
  clearBarcodeBitmapMetrics();
  vi.restoreAllMocks();
});

describe("R4 B7: Barcode selection & export resolution share a single target-resolution pass", () => {
  it("300 dpi doc + 360 dpi PT device with R3D-123 (scale 2, 5x4 mm): summary matches PNG for whole-page and selection with useDeviceResolution OFF and ON", async () => {
    installDeterministicCanvas();
    const doc = makeBarcodeDraft({
      symbology: "CODE_128",
      content: "R3D-123",
      widthMm: 5,
      heightMm: 4,
      scale: 2,
      barHeight: 40,
    });
    // Live canvas connected to 360 dpi PT registered the 264x48 px bitmap at headDpi=360.
    registerBarcodeBitmapMetrics("bc-r3d", {
      widthPx: 264,
      heightPx: 48,
      effectiveScale: 2,
      effectiveHeightPx: 40,
      headDpi: 360,
      feedDpi: 360,
    });
    const services = makeMockBarcodeServices(() => ({ width: 264, height: 48 }));

    for (const useDeviceResolution of [false, true]) {
      for (const selectedOnly of [false, true]) {
        const summary = computeUnifiedExportPreviewSummary({
          doc,
          selectedOnly,
          selectedIds: ["bc-r3d"],
          useDeviceResolution,
          includeBleed: false,
          deviceProfile: PT_24_PROFILE,
          capabilities: PT_24_CAPS,
          services,
        });
        const exported = await exportUnifiedPng(doc, {
          selectedOnly,
          selectedIds: ["bc-r3d"],
          useDeviceResolution,
          targetSpec: {
            profile: PT_24_PROFILE,
            capabilities: PT_24_CAPS,
          },
          services,
        });
        const label = `devRes=${String(useDeviceResolution)} selectedOnly=${String(selectedOnly)}`;
        expect(summary.widthPx, `${label} widthPx`).toBe(exported.widthPx);
        expect(summary.heightPx, `${label} heightPx`).toBe(exported.heightPx);
        if (selectedOnly) {
          // Exact 1x native barcode pixels regardless of whether device resolution is ON or OFF
          expect(exported.widthPx, `${label} barcode px width`).toBe(264);
          expect(exported.heightPx, `${label} barcode px height`).toBe(48);
        }
      }
    }

    // Verify real UnifiedExportDialog UI shows matching pixel summary when toggling device resolution OFF & selection ON
    render(
      <UnifiedExportDialog
        open
        document={doc}
        selectedIds={["bc-r3d"]}
        deviceProfile={PT_24_PROFILE}
        capabilities={PT_24_CAPS}
        services={services}
        onClose={vi.fn()}
      />,
    );
    fireEvent.click(screen.getByTestId("export-toggle-device-res"));
    const wholeOff = await exportUnifiedPng(doc, {
      selectedOnly: false,
      selectedIds: ["bc-r3d"],
      useDeviceResolution: false,
      targetSpec: { profile: PT_24_PROFILE, capabilities: PT_24_CAPS },
      services,
    });
    expect(screen.getByTestId("export-pixel-summary").textContent).toBe(
      `${String(wholeOff.widthPx)} × ${String(wholeOff.heightPx)} px`,
    );

    fireEvent.click(screen.getByTestId("export-toggle-selected-only"));
    expect(screen.getByTestId("export-pixel-summary").textContent).toBe("264 × 48 px");
  });

  it("QR_CODE on 300 dpi doc + 360 dpi PT device exports cleanly and matches summary for whole-page and selection (devRes OFF and ON)", async () => {
    installDeterministicCanvas();
    const doc = makeBarcodeDraft({
      symbology: "QR_CODE",
      content: "R3D-QR-123",
      widthMm: 5,
      heightMm: 5,
      scale: 3,
    });
    registerBarcodeBitmapMetrics("bc-r3d", {
      widthPx: 87,
      heightPx: 87,
      effectiveScale: 3,
      effectiveHeightPx: 87,
      headDpi: 360,
      feedDpi: 360,
    });
    const services = makeMockBarcodeServices(() => ({ width: 87, height: 87 }));

    for (const useDeviceResolution of [false, true]) {
      for (const selectedOnly of [false, true]) {
        const summary = computeUnifiedExportPreviewSummary({
          doc,
          selectedOnly,
          selectedIds: ["bc-r3d"],
          useDeviceResolution,
          includeBleed: false,
          deviceProfile: PT_24_PROFILE,
          capabilities: PT_24_CAPS,
          services,
        });
        const exported = await exportUnifiedPng(doc, {
          selectedOnly,
          selectedIds: ["bc-r3d"],
          useDeviceResolution,
          targetSpec: {
            profile: PT_24_PROFILE,
            capabilities: PT_24_CAPS,
          },
          services,
        });
        const label = `QR devRes=${String(useDeviceResolution)} selectedOnly=${String(selectedOnly)}`;
        expect(summary.widthPx, `${label} widthPx`).toBe(exported.widthPx);
        expect(summary.heightPx, `${label} heightPx`).toBe(exported.heightPx);
        if (selectedOnly) {
          expect(exported.widthPx, `${label} QR px width`).toBe(87);
          expect(exported.heightPx, `${label} QR px height`).toBe(87);
        }
      }
    }
  });

  it("mm-mode barcode resolves target-DPI metrics in dialog summary and selection export matches downloaded PNG", async () => {
    installDeterministicCanvas();
    const doc = makeBarcodeDraft({
      symbology: "CODE_128",
      content: "R3D-MM-123",
      widthMm: 5,
      heightMm: 4,
      sizeMode: "mm",
      narrowBarMm: 0.25,
      barHeightMm: 4,
    });
    // Live canvas registered 360 dpi bitmap: narrow = round(0.25*360/25.4)=4 px -> 4*50 = 200 px wide, height = round(4*360/25.4)=57 px
    registerBarcodeBitmapMetrics("bc-r3d", {
      widthPx: 200,
      heightPx: 57,
      effectiveScale: 4,
      effectiveHeightPx: 57,
      headDpi: 360,
      feedDpi: 360,
    });
    const services = makeMockBarcodeServices((body) => {
      const dpi = Number(body.dpi || 300);
      const modulePx = Math.max(1, Math.round((Number(body.narrow_bar_mm || 0.25) * dpi) / 25.4));
      const hPx = Math.max(1, Math.round((Number(body.bar_height_mm || 4) * dpi) / 25.4));
      return { width: modulePx * 50, height: hPx };
    });

    const exportedOffSel = await exportUnifiedPng(doc, {
      selectedOnly: true,
      selectedIds: ["bc-r3d"],
      useDeviceResolution: false,
      targetSpec: { profile: PT_24_PROFILE, capabilities: PT_24_CAPS },
      services,
    });
    // At 300 dpi: round(0.25*300/25.4)=3 px -> 150 px wide, height = round(4*300/25.4)=47 px
    expect(exportedOffSel.widthPx).toBe(150);
    expect(exportedOffSel.heightPx).toBe(47);
    // Selection crop & render consume the SAME target-resolution fetch (no 2nd fetch at wrong DPI)
    expect(services.generateBarcode).toHaveBeenCalledTimes(1);
    expect(services.generateBarcode.mock.calls[0]?.[0]?.dpi).toBe(300);

    render(
      <UnifiedExportDialog
        open
        document={doc}
        selectedIds={["bc-r3d"]}
        deviceProfile={PT_24_PROFILE}
        capabilities={PT_24_CAPS}
        services={services}
        onClose={vi.fn()}
      />,
    );
    fireEvent.click(screen.getByTestId("export-toggle-device-res"));
    fireEvent.click(screen.getByTestId("export-toggle-selected-only"));
    await waitFor(() => {
      expect(screen.getByTestId("export-pixel-summary").textContent).toBe("150 × 47 px");
    });
  });

  it("bicolor and full_color barcode selection matches whole-page DPI and summary with a single target-resolution pass", async () => {
    installDeterministicCanvas();
    for (const colorMode of ["bicolor_black_red", "full_color"] as const) {
      const doc = makeBarcodeDraft({
        colorMode,
        symbology: "CODE_128",
        content: `R3D-${colorMode}`,
        widthMm: 5,
        heightMm: 4,
        scale: 2,
        barHeight: 40,
        dpi: 300,
      });
      const expectedDpi = colorMode === "bicolor_black_red" ? 300 : 320;
      registerBarcodeBitmapMetrics("bc-r3d", {
        widthPx: 264,
        heightPx: 48,
        effectiveScale: 2,
        effectiveHeightPx: 40,
        headDpi: expectedDpi,
        feedDpi: expectedDpi,
      });
      const services = makeMockBarcodeServices(() => ({ width: 264, height: 48 }));
      for (const selectedOnly of [false, true]) {
        const summary = computeUnifiedExportPreviewSummary({
          doc,
          selectedOnly,
          selectedIds: ["bc-r3d"],
          useDeviceResolution: false,
          includeBleed: !selectedOnly && colorMode === "full_color",
          services,
        });
        const exported = await exportUnifiedPng(doc, {
          selectedOnly,
          selectedIds: ["bc-r3d"],
          useDeviceResolution: false,
          targetSpec: { includeBleed: !selectedOnly && colorMode === "full_color" },
          services,
        });
        expect(summary.widthPx, `${colorMode} sel=${String(selectedOnly)} w`).toBe(
          exported.widthPx,
        );
        expect(summary.heightPx, `${colorMode} sel=${String(selectedOnly)} h`).toBe(
          exported.heightPx,
        );
        if (selectedOnly) {
          expect(exported.widthPx).toBe(264);
          expect(exported.heightPx).toBe(48);
        }
      }
    }
  });
});

describe("R4 Should-Fix #2: Selection export goes through final blank check within its own bounds", () => {
  it("rejects selecting only a white 8 mm square on a white canvas across all 3 color modes, while allowing a visible black square", async () => {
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

    for (const colorMode of ["monochrome", "bicolor_black_red", "full_color"] as const) {
      const doc = createDefaultUnifiedDocument({
        colorMode,
        widthMm: colorMode === "bicolor_black_red" ? 62 : 50,
        heightMm: 24,
        dpi: 300,
      });
      doc.objects.push(
        createUnifiedObject("shape", doc, {
          id: "white-sq",
          x_mm: 4,
          y_mm: 4,
          width_mm: 8,
          height_mm: 8,
          fill_pattern: "solid",
          fill_color: "#FFFFFF",
          stroke_color: "#FFFFFF",
          stroke_width_mm: 0,
        }),
        createUnifiedObject("shape", doc, {
          id: "black-sq",
          x_mm: 16,
          y_mm: 4,
          width_mm: 8,
          height_mm: 8,
          fill_pattern: "solid",
          fill_color: "#000000",
          stroke_color: "#000000",
          stroke_width_mm: 0,
        }),
      );

      const services =
        colorMode === "monochrome"
          ? { assets: EMPTY_ASSET_REGISTRY, convertMonochromeImage: convertStub }
          : { assets: EMPTY_ASSET_REGISTRY };

      // Selecting ONLY the white 8 mm square must be rejected across all 3 color modes
      await expect(
        exportUnifiedPng(doc, {
          selectedOnly: true,
          selectedIds: ["white-sq"],
          useDeviceResolution: false,
          services,
        }),
        `${colorMode} white-only selection must reject`,
      ).rejects.toThrow(/没有内容|没有可打印内容|空白/);

      // Selecting ONLY the black 8 mm square must succeed
      const blackOut = await exportUnifiedPng(doc, {
        selectedOnly: true,
        selectedIds: ["black-sq"],
        useDeviceResolution: false,
        services,
      });
      expect(blackOut.widthPx, `${colorMode} black selection width`).toBeGreaterThan(0);
      expect(blackOut.heightPx, `${colorMode} black selection height`).toBeGreaterThan(0);
    }
  });

  it("judges selection strictly within its own cropped output rectangle (not outer round label_shape)", async () => {
    installDeterministicCanvas();
    const doc = createDefaultUnifiedDocument({
      colorMode: "monochrome",
      widthMm: 58,
      heightMm: 58,
      dpi: 300,
    });
    doc.canvas.label_shape = {
      kind: "round",
      center_hole: { diameter_mm: 22 },
    };
    // Small black object inside a square selection box whose own center would fall in a 22mm hole
    // if the outer round+center_hole shape leaked into the cropped selection document!
    doc.objects.push(
      createUnifiedObject("shape", doc, {
        id: "outer-dot",
        x_mm: 6,
        y_mm: 26,
        width_mm: 4,
        height_mm: 4,
        fill_pattern: "solid",
        fill_color: "#000000",
        stroke_width_mm: 0,
      }),
    );

    const out = await exportUnifiedPng(doc, {
      selectedOnly: true,
      selectedIds: ["outer-dot"],
      useDeviceResolution: false,
      services: { assets: EMPTY_ASSET_REGISTRY },
    });
    expect(out.widthPx).toBeGreaterThan(0);
    expect(out.heightPx).toBeGreaterThan(0);
  });
});
