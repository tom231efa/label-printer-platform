// @vitest-environment happy-dom
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { EMPTY_ASSET_REGISTRY } from "../canvas/asset-registry.ts";
import { exportUnifiedPng, UnifiedExportDialog } from "../canvas/export/index.ts";
import { buildPhysicalSizeInfo } from "../features/print-dialog/index.ts";
import { UnifiedStatusBar } from "../features/status-bar/index.ts";
import { t } from "../i18n/index.ts";
import { createDefaultUnifiedDocument } from "../model/index.ts";
import type { PrintCapabilities, PrintModeProfile } from "../shared-mono/index.ts";
import {
  createUnifiedEditorStore,
  createUnifiedObject,
  resolveEffectiveDocumentLayout,
} from "../store/index.ts";

function installDeterministicCanvas() {
  const originalCreateElement = document.createElement.bind(document);
  const parseFontPx = (fontStr: string): number => {
    const m = fontStr.match(/(\d+(?:\.\d+)?)px/);
    return m ? Number(m[1]) : 16;
  };
  const spy = vi.spyOn(document, "createElement").mockImplementation(((tagName: string) => {
    const el = originalCreateElement(tagName);
    if (tagName.toLowerCase() === "canvas") {
      const canvas = el as HTMLCanvasElement;
      let currentFont = "400 16px sans-serif";
      const fakeCtx = {
        get font() {
          return currentFont;
        },
        set font(v: string) {
          currentFont = v;
        },
        fillStyle: "#000000",
        strokeStyle: "#000000",
        lineWidth: 1,
        lineCap: "butt",
        lineJoin: "miter",
        globalAlpha: 1,
        textAlign: "left",
        textBaseline: "alphabetic",
        imageSmoothingEnabled: true,
        shadowColor: "rgba(0,0,0,0)",
        shadowBlur: 0,
        shadowOffsetX: 0,
        shadowOffsetY: 0,
        save: () => {},
        restore: () => {},
        translate: () => {},
        rotate: () => {},
        scale: () => {},
        setTransform: () => {},
        beginPath: () => {},
        closePath: () => {},
        moveTo: () => {},
        lineTo: () => {},
        quadraticCurveTo: () => {},
        arc: () => {},
        ellipse: () => {},
        rect: () => {},
        roundRect: () => {},
        clip: () => {},
        fill: () => {},
        stroke: () => {},
        fillRect: () => {},
        strokeRect: () => {},
        clearRect: () => {},
        setLineDash: () => {},
        fillText: () => {},
        strokeText: () => {},
        drawImage: () => {},
        measureText: (text: string) => {
          const px = parseFontPx(currentFont);
          let width = 0;
          for (const ch of text) {
            if (ch === "W" || ch === "M") width += px * 0.95;
            else if (ch === "I" || ch === "l" || ch === "i") width += px * 0.3;
            else width += ch.charCodeAt(0) > 255 ? px : px * 0.6;
          }
          return {
            width,
            actualBoundingBoxAscent: px * 0.8,
            actualBoundingBoxDescent: px * 0.2,
            actualBoundingBoxLeft: 0,
            actualBoundingBoxRight: width,
          } as TextMetrics;
        },
        getImageData: (_x: number, _y: number, w: number, h: number) => ({
          width: w,
          height: h,
          data: new Uint8ClampedArray(Math.max(1, w * h * 4)).fill(255),
        }),
        putImageData: () => {},
        createPattern: () => null,
      };
      Object.defineProperty(canvas, "getContext", {
        configurable: true,
        value: () => fakeCtx,
      });
      Object.defineProperty(canvas, "toDataURL", {
        configurable: true,
        value: () =>
          `data:image/png;base64,${Buffer.from(`stub:${canvas.width}x${canvas.height}`).toString("base64")}`,
      });
      Object.defineProperty(canvas, "toBlob", {
        configurable: true,
        value: (cb: (b: Blob | null) => void) => {
          cb(new Blob([`stub:${canvas.width}x${canvas.height}`], { type: "image/png" }));
        },
      });
    }
    return el;
  }) as typeof document.createElement);
  return () => spy.mockRestore();
}

const PT_24_PROFILE: PrintModeProfile = {
  id: "pt-24",
  tape_width_mm: 24,
  head_dpi: 180,
  feed_dpi: 180,
  printable_height_points: 128,
  min_length_dots: 142,
  max_length_dots: 7087,
  margin_dots: 15, // ~2.12mm hardware leading/trailing feed margin
  min_margin_dots: 15,
  max_margin_dots: 708,
  media_code: "24",
  media_shape: "continuous",
};

const PT_24_CAPS: PrintCapabilities = {
  native: true,
  adapter: "brother_pt",
  model: "PT-P750W",
  modes: [PT_24_PROFILE],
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

const QL_62_PROFILE: PrintModeProfile = {
  id: "standard",
  head_dpi: 300,
  feed_dpi: 300,
  printable_height_points: 696,
  min_length_dots: 150,
  max_length_dots: 11811,
  margin_dots: 35,
  min_margin_dots: 35,
  max_margin_dots: 1500,
  tape_width_mm: 62,
  cross_min_margin_mm: (18 * 25.4) / 300,
  media_code: "62",
  media_shape: "continuous",
};

const QL_62_CAPS: PrintCapabilities = {
  native: true,
  adapter: "brother_ql",
  model: "QL-820NWB",
  modes: [QL_62_PROFILE],
};

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

describe("R3b Should-fix #2 & #5: dynamic size readouts and PNG export physical bounds & warnings", () => {
  it("Should-fix #2: status bar, export dialog size summary, and print preview title reflect current-record dynamic length", () => {
    const restore = installDeterministicCanvas();
    try {
      const doc = createDefaultUnifiedDocument({
        colorMode: "monochrome",
        widthMm: 65, // stored cache
        heightMm: 20.32,
        dpi: 300,
        marginPreset: "small",
        bleedMm: 0,
      });
      doc.canvas.length_mode = "auto";
      doc.objects.push(
        createUnifiedObject("text", doc, {
          content: "{{item}}",
          text_box_mode: "free_size",
          fix_frame_size: false,
          align: "left",
          font_size_mm: 6,
          x_mm: 3,
          y_mm: 6,
        }),
      );

      const shortRow = { item: "HI" };
      const longRow = { item: "W".repeat(28) };
      const shortLen = resolveEffectiveDocumentLayout(doc, { row: shortRow, index: 0 })
        .effectiveDocument.canvas.width_mm;
      const longLen = resolveEffectiveDocumentLayout(doc, { row: longRow, index: 1 })
        .effectiveDocument.canvas.width_mm;
      expect(shortLen).toBeLessThan(35);
      expect(longLen).toBeGreaterThan(120);

      // 1. UnifiedStatusBar updates readout per active record without sticking to stored 65mm
      const store = createUnifiedEditorStore(doc);
      const { rerender } = render(
        <UnifiedStatusBar store={store} dataContext={{ row: shortRow, index: 0 }} />,
      );
      const sizeBtn = screen.getByTestId("status-bar-size");
      expect(sizeBtn.textContent).toContain(`${String(Number(shortLen.toFixed(1)))}`);
      expect(sizeBtn.textContent).not.toContain("65");

      rerender(<UnifiedStatusBar store={store} dataContext={{ row: longRow, index: 1 }} />);
      expect(screen.getByTestId("status-bar-size").textContent).toContain(
        `${String(Number(longLen.toFixed(1)))}`,
      );

      // 2. UnifiedExportDialog size summary reflects active record dynamic length
      const { rerender: rerenderExport } = render(
        <UnifiedExportDialog
          open
          document={doc}
          dataContext={{ row: shortRow, index: 0 }}
          onClose={() => {}}
        />,
      );
      expect(screen.getByTestId("export-size-summary").textContent).toContain(
        `${String(Number(shortLen.toFixed(1)))}`,
      );
      rerenderExport(
        <UnifiedExportDialog
          open
          document={doc}
          dataContext={{ row: longRow, index: 1 }}
          onClose={() => {}}
        />,
      );
      expect(screen.getByTestId("export-size-summary").textContent).toContain(
        `${String(Number(longLen.toFixed(1)))}`,
      );

      // 3. Print preview buildPhysicalSizeInfo uses current page's effective length, never stale stored 65mm
      const plainAutoInfo = buildPhysicalSizeInfo({
        currentPage: {
          sourceIndex: 0,
          pngBase64: "",
          widthPx: 264,
          heightPx: 240,
          widthMm: 22.4,
          heightMm: 20.32,
          finalLengthMm: 22.4,
          deviceMarginMm: 0,
          hasDeviceMargin: false,
          cutAfter: true,
          halfCutAfter: false,
        },
        leadingPadMm: 0,
        canvas: doc.canvas, // stored 65 x 20.32 mm
        tilingEnabled: false,
        unit: "mm",
      });
      expect(plainAutoInfo.label).toContain("22.4");
      expect(plainAutoInfo.title).toBeUndefined();

      // QL 62mm cross-axis clip (58.93mm printable height): title must cite dynamic 215.9mm, NOT stale 65mm
      const qlAutoCanvas = { ...doc.canvas, width_mm: 65, height_mm: 62 };
      const qlAutoInfo = buildPhysicalSizeInfo({
        currentPage: {
          sourceIndex: 1,
          pngBase64: "",
          widthPx: 2550,
          heightPx: 696,
          widthMm: 215.9,
          heightMm: 58.93,
          finalLengthMm: 215.9,
          deviceMarginMm: 0,
          hasDeviceMargin: false,
          cutAfter: true,
          halfCutAfter: false,
        },
        leadingPadMm: 0,
        canvas: qlAutoCanvas,
        tilingEnabled: false,
        unit: "mm",
      });
      expect(qlAutoInfo.label).toContain("215.9");
      expect(qlAutoInfo.title).toContain("215.9");
      expect(qlAutoInfo.title).not.toContain("65");
    } finally {
      restore();
    }
  });

  it("Should-fix #5a: disabling useDeviceResolution in exportUnifiedPng still checks physical hardware bounds (PT leading margin & QL 696-pin)", async () => {
    const restore = installDeterministicCanvas();
    try {
      // 1. PT 24mm with fine line inside 2.12mm hardware leading margin (x=0.5..10.5)
      const ptDoc = createDefaultUnifiedDocument({
        colorMode: "monochrome",
        widthMm: 50,
        heightMm: 18,
        dpi: 300, // different from PT 180 DPI to confirm resolution switch works independently
        marginPreset: "none",
      });
      ptDoc.objects.push(
        createUnifiedObject("line", ptDoc, {
          x_mm: 0.5,
          y_mm: 9,
          width_mm: 10,
          height_mm: 0,
          stroke_width_mm: 0.5,
        }),
      );

      const withDevRes = await exportUnifiedPng(ptDoc, {
        useDeviceResolution: true,
        targetSpec: {
          capabilities: PT_24_CAPS,
          profile: PT_24_PROFILE,
          rasterizeMonochrome: false,
        },
        services: { assets: EMPTY_ASSET_REGISTRY },
      });
      const withoutDevRes = await exportUnifiedPng(ptDoc, {
        useDeviceResolution: false,
        targetSpec: {
          capabilities: PT_24_CAPS,
          profile: PT_24_PROFILE,
          rasterizeMonochrome: false,
        },
        services: { assets: EMPTY_ASSET_REGISTRY },
      });

      expect(withDevRes.warnings).toContain(t("issues.doc.marginOverflow"));
      expect(withoutDevRes.warnings).toContain(t("issues.doc.marginOverflow"));
      // Document DPI (300) vs PT DPI (180) proves useDeviceResolution=false actually disabled device DPI
      expect(withoutDevRes.widthPx).toBeGreaterThan(withDevRes.widthPx);

      // 2. QL 62mm bicolor with rect at y=1.04mm (inside 696-pin 1.54mm top physical unprintable margin)
      const qlDoc = createDefaultUnifiedDocument({
        colorMode: "bicolor_black_red",
        widthMm: 60,
        heightMm: 62,
        dpi: 300,
        marginPreset: "none",
        bleedMm: 0,
      });
      qlDoc.objects.push(
        createUnifiedObject("shape", qlDoc, {
          x_mm: 10,
          y_mm: 1.04,
          width_mm: 20,
          height_mm: 8,
          fill_pattern: "solid",
          fill_color: "#000000",
        }),
      );

      const qlNoDevRes = await exportUnifiedPng(qlDoc, {
        useDeviceResolution: false,
        targetSpec: {
          capabilities: QL_62_CAPS,
          profile: QL_62_PROFILE,
        },
        services: { assets: EMPTY_ASSET_REGISTRY },
      });
      expect(qlNoDevRes.warnings).toContain(t("issues.doc.marginOverflow"));
    } finally {
      restore();
    }
  });

  it("Should-fix #5b: UnifiedExportDialog keeps modal open and shows concise warning banner when PNG export returns warnings, and auto-closes when clean", async () => {
    const restore = installDeterministicCanvas();
    const origCreateObjectUrl = URL.createObjectURL;
    const origRevokeObjectUrl = URL.revokeObjectURL;
    URL.createObjectURL = vi.fn(() => "blob:mock-png");
    URL.revokeObjectURL = vi.fn();
    try {
      // 1. QL 62mm bicolor with object inside physical margin (y=1.04mm) -> download succeeds, dialog stays open with warning!
      const warnDoc = createDefaultUnifiedDocument({
        colorMode: "bicolor_black_red",
        widthMm: 60,
        heightMm: 62,
        dpi: 300,
        marginPreset: "none",
        bleedMm: 0,
      });
      warnDoc.objects.push(
        createUnifiedObject("shape", warnDoc, {
          x_mm: 10,
          y_mm: 1.04,
          width_mm: 20,
          height_mm: 8,
          fill_pattern: "solid",
          fill_color: "#000000",
        }),
      );

      const onCloseWarn = vi.fn();
      render(
        <UnifiedExportDialog
          open
          document={warnDoc}
          title="ql-warn-test"
          deviceProfile={QL_62_PROFILE}
          capabilities={QL_62_CAPS}
          services={{ assets: EMPTY_ASSET_REGISTRY }}
          onClose={onCloseWarn}
        />,
      );

      fireEvent.click(screen.getByTestId("export-confirm-btn"));
      await waitFor(() => {
        expect(screen.getByTestId("export-warning-banner")).toBeTruthy();
      });
      expect(screen.getByTestId("export-warning-banner").textContent).toContain(
        t("issues.doc.marginOverflow"),
      );
      expect(onCloseWarn).not.toHaveBeenCalled();

      cleanup();

      // 2. Clean document with object inside safe area -> downloads and auto-closes cleanly
      const cleanDoc = createDefaultUnifiedDocument({
        colorMode: "bicolor_black_red",
        widthMm: 60,
        heightMm: 62,
        dpi: 300,
        marginPreset: "none",
        bleedMm: 0,
      });
      cleanDoc.objects.push(
        createUnifiedObject("shape", cleanDoc, {
          x_mm: 10,
          y_mm: 10,
          width_mm: 20,
          height_mm: 8,
          fill_pattern: "solid",
          fill_color: "#000000",
        }),
      );

      const onCloseClean = vi.fn();
      render(
        <UnifiedExportDialog
          open
          document={cleanDoc}
          title="ql-clean-test"
          deviceProfile={QL_62_PROFILE}
          capabilities={QL_62_CAPS}
          services={{ assets: EMPTY_ASSET_REGISTRY }}
          onClose={onCloseClean}
        />,
      );

      fireEvent.click(screen.getByTestId("export-confirm-btn"));
      await waitFor(() => {
        expect(onCloseClean).toHaveBeenCalledTimes(1);
      });
    } finally {
      URL.createObjectURL = origCreateObjectUrl;
      URL.revokeObjectURL = origRevokeObjectUrl;
      restore();
    }
  });
});
