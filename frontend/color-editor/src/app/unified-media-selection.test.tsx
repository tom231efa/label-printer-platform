// @vitest-environment happy-dom
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { createCustomFontRegistry, createMemoryFontStorage } from "../features/fonts/index.ts";
import {
  createUnifiedHostEventBus,
  type PrinterSummary,
  type StorageLike,
  type UnifiedEditorHostBridge,
} from "../host/unified-host-types.ts";
import {
  createUnifiedEditorStore,
  deserializeUnifiedDocument,
  serializeUnifiedDocument,
} from "../store/index.ts";
import { UnifiedEditorApp } from "./UnifiedEditorApp.tsx";
import { createUnifiedHostController } from "./unified-host-controller.ts";

vi.mock("../canvas/UnifiedStageCanvas.tsx", () => ({
  UnifiedStageCanvas: (props: {
    readonly document: {
      readonly canvas: {
        readonly width_mm: number;
        readonly height_mm: number;
        readonly label_shape?: { readonly kind?: string };
      };
    };
  }) => (
    <div
      data-testid="mock-stage"
      data-width-mm={props.document.canvas.width_mm}
      data-height-mm={props.document.canvas.height_mm}
      data-shape={props.document.canvas.label_shape?.kind ?? ""}
    />
  ),
}));

function createMemoryStorage(): StorageLike {
  const map = new Map<string, string>();
  return {
    getItem: (key) => map.get(key) ?? null,
    setItem: (key, value) => {
      map.set(key, value);
    },
    removeItem: (key) => {
      map.delete(key);
    },
  };
}

const SUPPLY_CATALOG = {
  manufacturers: [
    {
      manufacturer: "Brother",
      adapter: "brother_raster",
      kinds: [
        { code: 1, kind: "tape", name: "覆膜标签带" },
        { code: 17, kind: "tube", name: "热缩管" },
        { code: 19, kind: "flag", name: "旗帜标签" },
      ],
      media: [
        {
          id: 1,
          name: "12 mm 标签带",
          kind: "tape",
          width_mm: 12,
          length_mm: null,
          media_type: null,
          models: ["PT-P950NW"],
          native_models: ["PT-P950NW"],
          native_specs: {
            "PT-P950NW": {
              width_code: 12,
              head_dpi: 360,
              feed_dpi: 360,
              printable_height_points: 150,
              min_length_dots: 60,
              max_length_dots: 14173,
              margin_dots: 14,
            },
          },
        },
        {
          id: 2,
          name: "24 mm 标签带",
          kind: "tape",
          width_mm: 24,
          length_mm: null,
          media_type: null,
          models: ["PT-P950NW"],
          native_models: ["PT-P950NW"],
          native_specs: {
            "PT-P950NW": {
              width_code: 24,
              head_dpi: 360,
              feed_dpi: 360,
              printable_height_points: 320,
              min_length_dots: 60,
              max_length_dots: 14173,
              margin_dots: 14,
            },
          },
        },
        {
          id: 3,
          name: "36 mm 标签带",
          kind: "tape",
          width_mm: 36,
          length_mm: null,
          media_type: null,
          models: ["PT-P950NW"],
          native_models: ["PT-P950NW"],
          native_specs: {
            "PT-P950NW": {
              width_code: 36,
              head_dpi: 360,
              feed_dpi: 360,
              printable_height_points: 454,
              min_length_dots: 60,
              max_length_dots: 14173,
              margin_dots: 14,
            },
          },
        },
        {
          id: 4,
          name: "5.8 mm 热缩管",
          kind: "tube",
          width_mm: 5.8,
          length_mm: null,
          media_type: 17,
          models: ["PT-P950NW"],
          native_models: ["PT-P950NW"],
          native_specs: {
            "PT-P950NW": {
              media_type: 17,
              width_code: 6,
              head_dpi: 360,
              feed_dpi: 360,
              printable_height_points: 56,
              min_length_dots: 227,
              max_length_dots: 14173,
              margin_dots: 14,
            },
          },
        },
      ],
    },
  ],
};

function setupMediaApp(initialPrinters?: PrinterSummary[]) {
  const eventBus = createUnifiedHostEventBus();
  let loadedWidth = 24;
  let loadedPoints = 320;
  const printers: PrinterSummary[] = initialPrinters ?? [
    {
      id: "pt-1",
      name: "PT-P950NW",
      adapter: "brother_raster",
      model: "PT-P950NW",
      enabled: true,
      status: "ready",
      color_capability: "monochrome_1bit",
      media_width_mm: 24,
    },
  ];

  const bridge: UnifiedEditorHostBridge = {
    api: async <T = unknown>(path: string): Promise<T> => {
      if (path === "/api/supplies") return SUPPLY_CATALOG as T;
      if (path.startsWith("/api/barcodes")) return { items: [], unsupported_official: [] } as T;
      if (
        path.startsWith("/api/label-types") ||
        path.startsWith("/api/templates") ||
        path.startsWith("/api/drafts") ||
        path.startsWith("/api/datasets")
      ) {
        return { items: [] } as T;
      }
      if (path === "/api/printers/pt-1/print-capabilities") {
        return {
          adapter: "brother_raster",
          model: "PT-P950NW",
          native: true,
          color_capability: "monochrome_1bit",
          default_settings: { mode: "standard", cut_mode: "each_label", margin_mm: 1 },
          loaded_media: { width_mm: loadedWidth, media_type: 1 },
          modes: [
            {
              adapter: "brother_raster",
              model: "PT-P950NW",
              id: "standard",
              label: "标准",
              head_dpi: 360,
              feed_dpi: 360,
              printable_height_points: loadedPoints,
              min_length_dots: 60,
              max_length_dots: 14173,
              margin_dots: 14,
              min_margin_dots: 14,
              max_margin_dots: 1800,
              tape_width_mm: loadedWidth,
              cross_min_margin_mm: 0,
            },
          ],
          fields: {
            mode: { supported: true, values: ["standard"] },
            margin_mm: { supported: true, adjustable: true, min: 0.99, max: 127, step: 0.5 },
            expected_media_type: { values: [{ value: 1 }, { value: 17 }] },
          },
        } as T;
      }
      if (path.includes("/media")) {
        return { source: "probe", recognized: true, width_mm: loadedWidth, media_type: 1 } as T;
      }
      return {} as T;
    },
    apiBinary: async () => new Blob([new Uint8Array([137, 80, 78, 71])], { type: "image/png" }),
    getPrinters: () => printers,
    getDefaultStrategy: () => "model_and_media",
    toast: vi.fn(),
    onSubmitted: vi.fn(),
    syncPrinters: async () => {},
    navigateTo: vi.fn(),
    eventBus,
    staticAssetBasePath: "",
    fetchStaticText: async () => JSON.stringify({ items: [] }),
  };

  const store = createUnifiedEditorStore();
  const controller = createUnifiedHostController(bridge, store, {
    storage: createMemoryStorage(),
  });
  const fontRegistry = createCustomFontRegistry({ storage: createMemoryFontStorage() });

  const view = render(
    <UnifiedEditorApp store={store} controller={controller} fontRegistry={fontRegistry} />,
  );

  return {
    view,
    store,
    controller,
    setDeviceLoaded(widthMm: number, points: number) {
      loadedWidth = widthMm;
      loadedPoints = points;
      if (printers[0]) {
        printers[0] = { ...printers[0], media_width_mm: widthMm };
      }
    },
  };
}

afterEach(() => {
  cleanup();
});

describe("UnifiedEditorApp unified media selector & decoupling (M1)", () => {
  it("switches edited consumable independently of loaded media, survives device refresh, and persists across save/reload", async () => {
    const { store, controller, setDeviceLoaded } = setupMediaApp();
    await act(async () => {
      await controller.activate({ printerId: "pt-1" });
    });

    // Wait for supply catalog + capabilities to hydrate 24 mm loaded tape
    await waitFor(() => {
      const sel = screen.getByTestId("unified-page-media-select") as HTMLSelectElement;
      expect(sel.options.length).toBeGreaterThanOrEqual(4);
    });

    // "常用尺寸" is completely gone; loaded 24 mm is first & selected
    expect(document.body.textContent).not.toContain("常用尺寸");
    expect(document.body.textContent).not.toContain("尺寸预设");
    const inspectorSelect = screen.getByTestId("unified-page-media-select") as HTMLSelectElement;
    expect(inspectorSelect.options[0]?.textContent).toContain("已装载");
    expect(inspectorSelect.value).toBe(inspectorSelect.options[0]?.value);

    // Switch to 12 mm tape manually -> canvas updates to 12 mm printable height (~10.58 mm)
    const opt12 = Array.from(inspectorSelect.options).find((o) => o.textContent?.includes("12 mm"));
    if (!opt12) throw new Error("expected 12 mm option");
    fireEvent.change(inspectorSelect, { target: { value: opt12.value } });

    await waitFor(() => {
      expect(store.getState().document.canvas.height_mm).toBeCloseTo((150 * 25.4) / 360, 2);
    });
    expect(store.getState().document.canvas.media_selection?.mode).toBe("manual");
    expect(store.getState().document.canvas.media_selection?.width_mm).toBe(12);
    expect(screen.getByTestId("unified-page-media-mismatch")).toBeTruthy();

    // Ribbon PageTab shares the exact same catalog and reflects the 12 mm manual selection
    fireEvent.click(screen.getByTestId("ribbon-tab-page"));
    fireEvent.click(screen.getByTestId("ribbon-page-media-select"));
    const ribbonOpt12 = screen.getByTestId(`ribbon-page-media-${opt12.value}`);
    expect(ribbonOpt12.getAttribute("aria-checked")).toBe("true");
    // Close ribbon popover before continuing
    fireEvent.click(screen.getByTestId("ribbon-page-media-select"));

    // Device status refresh with a newly loaded 36 mm tape MUST NOT overwrite manual 12 mm selection!
    setDeviceLoaded(36, 454);
    await act(async () => {
      await controller.printersSynced();
    });
    await new Promise((r) => setTimeout(r, 40));
    expect(store.getState().document.canvas.media_selection?.mode).toBe("manual");
    expect(store.getState().document.canvas.media_selection?.width_mm).toBe(12);
    expect(store.getState().document.canvas.height_mm).toBeCloseTo((150 * 25.4) / 360, 2);

    // Switching to heat-shrink tube updates label_shape to "tube" and printable height (~3.95 mm)
    const optTube = Array.from(inspectorSelect.options).find((o) =>
      o.textContent?.includes("热缩管"),
    );
    if (!optTube) throw new Error("expected heat-shrink tube option");
    fireEvent.change(inspectorSelect, { target: { value: optTube.value } });
    await waitFor(() => {
      expect(store.getState().document.canvas.label_shape?.kind).toBe("tube");
    });
    expect(store.getState().document.canvas.height_mm).toBeCloseTo((56 * 25.4) / 360, 2);

    // Save & reload preserves manual media_selection state exactly
    const serialized = serializeUnifiedDocument(store.getState().document);
    const restored = deserializeUnifiedDocument(serialized);
    expect(restored.ok).toBe(true);
    if (restored.ok) {
      expect(restored.document.canvas.media_selection?.mode).toBe("manual");
      expect(restored.document.canvas.media_selection?.kind).toBe("tube");
      act(() => {
        store.getState().loadDocument(restored.document);
      });
      expect(store.getState().document.canvas.media_selection?.mode).toBe("manual");
      expect(store.getState().document.canvas.label_shape?.kind).toBe("tube");
    }

    // Matching current loaded media resets back to follow_loaded and adopts 36 mm
    fireEvent.click(screen.getByTestId("ribbon-page-media-select"));
    fireEvent.click(screen.getByTestId("ribbon-page-sync-device"));
    await waitFor(() => {
      expect(store.getState().document.canvas.media_selection?.mode).toBe("follow_loaded");
      expect(store.getState().document.canvas.height_mm).toBeCloseTo((454 * 25.4) / 360, 2);
    });

    controller.dispose();
  });

  it("offers generic consumables plus free-size custom mode when unbound", async () => {
    const { store, controller } = setupMediaApp([]);
    await act(async () => {
      await controller.activate({});
    });

    await waitFor(() => {
      const sel = screen.getByTestId("unified-page-media-select") as HTMLSelectElement;
      expect(Array.from(sel.options).some((o) => o.value === "custom")).toBe(true);
    });

    const mediaSelect = screen.getByTestId("unified-page-media-select") as HTMLSelectElement;
    fireEvent.change(mediaSelect, { target: { value: "custom" } });

    await waitFor(() => {
      expect(store.getState().document.canvas.media_selection?.custom).toBe(true);
    });

    const widthInput = screen.getByTestId("unified-page-width") as HTMLInputElement;
    const heightInput = screen.getByTestId("unified-page-height") as HTMLInputElement;
    expect(widthInput.disabled).toBe(false);
    expect(heightInput.disabled).toBe(false);

    fireEvent.change(widthInput, { target: { value: "88" } });
    fireEvent.blur(widthInput);
    fireEvent.change(heightInput, { target: { value: "33" } });
    fireEvent.blur(heightInput);

    await waitFor(() => {
      expect(store.getState().document.canvas.width_mm).toBe(88);
      expect(store.getState().document.canvas.height_mm).toBe(33);
    });

    controller.dispose();
  });
});
