// @vitest-environment happy-dom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { prepareUnifiedColorPages, prepareUnifiedMonoPages } from "../../canvas/export/index.ts";
import { BICOLOR_BLACK, BICOLOR_RED, createDefaultUnifiedDocument } from "../../model/index.ts";
import type { PrintModeProfile } from "../../shared-mono/index.ts";
import { createUnifiedEditorStore } from "../../store/index.ts";
import {
  buildInitialDraftSettings,
  resolveActiveProfile,
  resolveEffectivePrintSettings,
  serializeSettingsForBackend,
} from "./unified-print-settings.ts";
import type { UnifiedPrintCapabilities, UnifiedPrintPrinter } from "./unified-print-types.ts";

const TINY_PNG =
  "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAQAAAAECAYAAACp8Z5+AAAAEklEQVR42mNkYGBgYBgFo2AUAAQAAQAA/wH/3QAAAABJRU5ErkJggg==";

function installCanvasStub() {
  const noop = () => {};
  const ctxStub = {
    save: noop,
    restore: noop,
    scale: noop,
    translate: noop,
    rotate: noop,
    transform: noop,
    setTransform: noop,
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
    drawImage: noop,
    setLineDash: noop,
    fillText: noop,
    strokeText: noop,
    measureText: (t: string) => ({ width: t.length * 8 }),
    getImageData: (_x: number, _y: number, w: number, h: number) => ({
      data: new Uint8ClampedArray(Math.max(1, w * h * 4)),
      width: w,
      height: h,
    }),
    putImageData: noop,
    createLinearGradient: () => ({ addColorStop: noop }),
    createPattern: () => ({}),
    imageSmoothingEnabled: false,
    fillStyle: "#ffffff",
    strokeStyle: "#000000",
    lineWidth: 1,
    globalAlpha: 1,
    font: "12px sans-serif",
    textAlign: "left",
    textBaseline: "alphabetic",
    shadowColor: "transparent",
    shadowBlur: 0,
    shadowOffsetX: 0,
    shadowOffsetY: 0,
    lineCap: "butt",
    lineJoin: "miter",
  };
  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockImplementation(
    () => ctxStub as unknown as CanvasRenderingContext2D,
  );
  vi.spyOn(HTMLCanvasElement.prototype, "toDataURL").mockImplementation(() => TINY_PNG);
}

function makeCaps(
  adapter: string,
  extra: Partial<UnifiedPrintCapabilities> = {},
): UnifiedPrintCapabilities {
  const supportsMirror = adapter !== "brother_vc500w" && adapter !== "ipp";
  return {
    native: adapter !== "ipp",
    adapter,
    fields: {
      mirror: { supported: supportsMirror },
      cut_mode: { supported: true, values: ["each_label", "none"] },
      mode: { supported: true, values: ["standard"] },
      two_color: { supported: adapter === "brother_ql" || adapter === "brother_ql2" },
    },
    default_settings: {
      mode: "standard",
      cut_mode: "each_label",
      mirror: false,
      reverse_order: false,
      collate: false,
    },
    profiles: {
      standard: {
        mode: "standard",
        head_dpi: 300,
        feed_dpi: 300,
        printable_height_points: 696,
        total_height_points: 720,
        min_length_mm: 12.7,
        max_length_mm: 1000,
        media_shape: "continuous",
        upright_bitmap: false,
      },
    },
    ...extra,
  } as unknown as UnifiedPrintCapabilities;
}

function makePrinter(id: string, adapter: string): UnifiedPrintPrinter {
  return {
    id,
    name: id,
    adapter,
    capabilities: { native: adapter !== "ipp" },
  } as unknown as UnifiedPrintPrinter;
}

describe("B2: mirror executes on full page before tiling across all device families", () => {
  beforeEach(() => {
    installCanvasStub();
  });

  afterEach(() => {
    vi.restoreAllMocks();
  });

  it.each([
    ["brother_ql", "bicolor_black_red", "landscape"],
    ["brother_ql", "bicolor_black_red", "portrait"],
    ["brother_ql", "monochrome", "landscape"],
    ["brother_ql2", "monochrome", "landscape"],
    ["brother_raster", "monochrome", "landscape"],
    ["brother_raster", "monochrome", "portrait"],
    ["epson_labelworks", "monochrome", "landscape"],
    ["epson_labelworks", "monochrome", "portrait"],
    ["brother_tdrj", "monochrome", "landscape"],
    ["brother_fbpl", "monochrome", "landscape"],
    ["brother_vc500w", "full_color", "landscape"],
  ] as const)(
    "forces full-page bitmap mirror and disables backend mirror when tiling is enabled (%s / %s / %s)",
    (adapter, colorMode, orientation) => {
      const doc = createDefaultUnifiedDocument({ colorMode });
      doc.canvas.orientation = orientation;
      doc.mirror_output = true;
      const printer = makePrinter(`p-${adapter}`, adapter);
      const caps = makeCaps(adapter);
      const draft = buildInitialDraftSettings(printer, caps, doc);
      const profile = resolveActiveProfile(caps, draft);

      const singleEff = resolveEffectivePrintSettings({
        doc,
        draft,
        printer,
        capabilities: caps,
        profile,
        tiled: false,
      });
      const tiledEff = resolveEffectivePrintSettings({
        doc,
        draft,
        printer,
        capabilities: caps,
        profile,
        tiled: true,
      });

      expect(tiledEff.mirror).toBe(true);
      expect(tiledEff.backendMirror).toBe(false);
      expect(tiledEff.bitmapMirror).toBe(true);
      expect(tiledEff.compensatePortraitRotationForBackendMirror).toBe(false);

      if (adapter !== "brother_vc500w") {
        expect(singleEff.backendMirror).toBe(true);
        expect(singleEff.bitmapMirror).toBe(false);
        const singleSerialized = serializeSettingsForBackend(draft, printer, caps, doc, {
          tiled: false,
        });
        const tiledSerialized = serializeSettingsForBackend(draft, printer, caps, doc, {
          tiled: true,
        });
        expect(singleSerialized.mirror).toBe(true);
        expect(tiledSerialized.mirror).toBe(false);
      }
    },
  );

  it("review case (QL 62mm bicolor 120mm, red left, black removed, mirror ON): tile 1 is blank and tile 2 passes", async () => {
    const baseDoc = createDefaultUnifiedDocument({ colorMode: "bicolor_black_red" });
    baseDoc.canvas.width_mm = 120;
    baseDoc.canvas.height_mm = 58.9;
    baseDoc.canvas.orientation = "landscape";
    baseDoc.canvas.dpi = 300;
    baseDoc.mirror_output = true;
    const store = createUnifiedEditorStore(baseDoc);
    // Only red block on the LEFT (x=5..35). After full-page horizontal mirror, red moves to RIGHT (x=85..115 = tile 2).
    store.getState().createAndAddObject("shape", {
      shape_kind: "rect",
      x_mm: 5,
      y_mm: 10,
      width_mm: 30,
      height_mm: 30,
      fill_pattern: "solid",
      fill_color: BICOLOR_RED,
      stroke_width_mm: 0,
    });
    const doc = store.getState().document;
    const baseSpec = {
      mirrorOutput: true,
      includeBleed: false,
      bicolorMode: "threshold" as const,
      allowAutoLength: false,
    };

    // Tile 1 (left half of mirrored full page) MUST be rejected as blank.
    await expect(
      prepareUnifiedColorPages(
        doc,
        {},
        {
          ...baseSpec,
          tiling: {
            enabled: true,
            width_mm: 60,
            height_mm: 58.9,
            overlap_mm: 0,
            selected_tiles: [1],
          },
        },
      ),
    ).rejects.toThrow(/第 1 块分片没有可打印内容/);

    // Tile 2 (right half of mirrored full page) contains the mirrored red block -> MUST succeed.
    const tile2Res = await prepareUnifiedColorPages(
      doc,
      {},
      {
        ...baseSpec,
        tiling: {
          enabled: true,
          width_mm: 60,
          height_mm: 58.9,
          overlap_mm: 0,
          selected_tiles: [2],
        },
      },
    );
    expect(tile2Res.pages).toHaveLength(1);
    expect(tile2Res.pages[0]?.tileNumber).toBe(2);
    expect(tile2Res.pages[0]?.totalTiles).toBe(2);
  });

  it("landscape mono tiling + mirror slices mirrored full page (left block moves to tile 2)", async () => {
    const baseDoc = createDefaultUnifiedDocument({ colorMode: "monochrome" });
    baseDoc.canvas.width_mm = 120;
    baseDoc.canvas.height_mm = 24;
    baseDoc.canvas.orientation = "landscape";
    baseDoc.canvas.dpi = 300;
    baseDoc.mirror_output = true;
    const store = createUnifiedEditorStore(baseDoc);
    store.getState().createAndAddObject("shape", {
      shape_kind: "rect",
      x_mm: 5,
      y_mm: 4,
      width_mm: 20,
      height_mm: 16,
      fill_pattern: "solid",
      fill_color: BICOLOR_BLACK,
      stroke_width_mm: 0,
    });
    const doc = store.getState().document;
    const baseSpec = {
      mirrorOutput: true,
      rasterizeMonochrome: false,
      allowAutoLength: false,
    };

    await expect(
      prepareUnifiedMonoPages(
        doc,
        {},
        {
          ...baseSpec,
          tiling: {
            enabled: true,
            width_mm: 60,
            height_mm: 24,
            overlap_mm: 0,
            selected_tiles: [1],
          },
        },
      ),
    ).rejects.toThrow(/第 1 块分片没有可打印内容/);

    const tile2 = await prepareUnifiedMonoPages(
      doc,
      {},
      {
        ...baseSpec,
        tiling: {
          enabled: true,
          width_mm: 60,
          height_mm: 24,
          overlap_mm: 0,
          selected_tiles: [2],
        },
      },
    );
    expect(tile2.pages).toHaveLength(1);
    expect(tile2.pages[0]?.tileNumber).toBe(2);
  });

  it("portrait rotated mono tiling + mirror flips vertical axis before slicing (left portrait block moves to top tile 1)", async () => {
    const baseDoc = createDefaultUnifiedDocument({ colorMode: "monochrome" });
    baseDoc.canvas.width_mm = 48;
    baseDoc.canvas.height_mm = 60;
    baseDoc.canvas.orientation = "portrait";
    baseDoc.canvas.dpi = 300;
    baseDoc.mirror_output = true;
    const store = createUnifiedEditorStore(baseDoc);
    // Left half in portrait (x=2..18). After horizontal mirror -> right half (x=30..46).
    // After -90 deg CCW -> y' = 48 - x_mirrored = 2..18 (TOP strip = tile 1 of 2 rows x 1 col).
    store.getState().createAndAddObject("shape", {
      shape_kind: "rect",
      x_mm: 2,
      y_mm: 10,
      width_mm: 16,
      height_mm: 20,
      fill_pattern: "solid",
      fill_color: BICOLOR_BLACK,
      stroke_width_mm: 0,
    });
    const doc = store.getState().document;
    const caps = makeCaps("epson_labelworks");
    const baseProfile = resolveActiveProfile(caps, buildInitialDraftSettings(null, caps, doc));
    const profile: PrintModeProfile = {
      ...(baseProfile as PrintModeProfile),
      printable_height_points: 284,
      total_height_points: 284,
    };
    const baseSpec = {
      capabilities: caps as unknown as never,
      profile,
      mirrorOutput: true,
      rasterizeMonochrome: false,
      allowAutoLength: false,
    };

    const tile1 = await prepareUnifiedMonoPages(
      doc,
      {},
      {
        ...baseSpec,
        tiling: {
          enabled: true,
          width_mm: 60,
          height_mm: 24,
          overlap_mm: 0,
          selected_tiles: [1],
        },
      },
    );
    expect(tile1.pages).toHaveLength(1);
    expect(tile1.pages[0]?.tileNumber).toBe(1);

    await expect(
      prepareUnifiedMonoPages(
        doc,
        {},
        {
          ...baseSpec,
          tiling: {
            enabled: true,
            width_mm: 60,
            height_mm: 24,
            overlap_mm: 0,
            selected_tiles: [2],
          },
        },
      ),
    ).rejects.toThrow(/第 2 块分片没有可打印内容/);
  });
});
