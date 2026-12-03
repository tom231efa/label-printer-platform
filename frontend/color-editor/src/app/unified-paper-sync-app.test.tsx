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
import { createUnifiedEditorStore, selectUnifiedIsDirty } from "../store/index.ts";
import { UnifiedEditorApp } from "./UnifiedEditorApp.tsx";
import { createUnifiedHostController } from "./unified-host-controller.ts";

vi.mock("../canvas/UnifiedStageCanvas.tsx", () => ({
  UnifiedStageCanvas: (props: {
    readonly document: {
      readonly canvas: { readonly width_mm: number; readonly height_mm: number };
    };
  }) => (
    <div
      data-testid="mock-stage"
      data-width-mm={props.document.canvas.width_mm}
      data-height-mm={props.document.canvas.height_mm}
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

const PAPER_PRINTERS: readonly PrinterSummary[] = [
  {
    id: "epson-24",
    name: "LW-Z5000",
    adapter: "epson_labelworks",
    enabled: true,
    status: "ready",
    color_capability: "monochrome_1bit",
    media_width_mm: 24,
  },
  {
    id: "pt-12",
    name: "PT-P950NW-12",
    adapter: "brother_raster",
    enabled: true,
    status: "ready",
    color_capability: "monochrome_1bit",
    media_width_mm: 12,
  },
  {
    id: "ql-mono",
    name: "QL-820NWB",
    adapter: "brother_ql",
    enabled: true,
    status: "ready",
    color_capability: "monochrome_1bit",
    roll_media_kind: "dk_2205_mono",
    media_width_mm: 62,
  },
];

function setupPaperSyncApp() {
  const eventBus = createUnifiedHostEventBus();
  const printers = [...PAPER_PRINTERS];

  const bridge: UnifiedEditorHostBridge = {
    api: async <T = unknown>(path: string): Promise<T> => {
      if (path.startsWith("/api/barcodes")) {
        return { items: [], unsupported_official: [] } as T;
      }
      if (
        path.startsWith("/api/label-types") ||
        path.startsWith("/api/templates") ||
        path.startsWith("/api/drafts") ||
        path.startsWith("/api/datasets")
      ) {
        return { items: [] } as T;
      }
      if (path === "/api/printers/epson-24/print-capabilities") {
        return {
          adapter: "epson_labelworks",
          model: "LW-Z5000",
          native: true,
          color_capability: "monochrome_1bit",
          default_settings: { mode: "standard", cut_mode: "each_label" },
          loaded_media: { width_mm: 24, media_type: 0 },
          modes: [
            {
              adapter: "epson_labelworks",
              model: "LW-Z5000",
              id: "standard",
              label: "标准",
              head_dpi: 300,
              feed_dpi: 300,
              printable_height_points: 240,
              min_length_dots: 64,
              max_length_dots: 12000,
              tape_width_mm: 24,
              cross_min_margin_mm: 0,
            },
          ],
          fields: {
            mode: { supported: true, values: ["standard"] },
            margin_mm: { supported: false },
          },
        } as T;
      }
      if (path === "/api/printers/pt-12/print-capabilities") {
        return {
          adapter: "brother_raster",
          model: "PT-P950NW",
          native: true,
          color_capability: "monochrome_1bit",
          default_settings: { mode: "standard", cut_mode: "each_label", margin_mm: 1 },
          loaded_media: { width_mm: 12, media_type: 1 },
          modes: [
            {
              adapter: "brother_raster",
              model: "PT-P950NW",
              id: "standard",
              label: "标准",
              head_dpi: 360,
              feed_dpi: 360,
              printable_height_points: 150,
              min_length_dots: 64,
              max_length_dots: 14000,
              margin_dots: 14,
              min_margin_dots: 14,
              max_margin_dots: 1800,
              tape_width_mm: 12,
              cross_min_margin_mm: 0,
            },
          ],
          fields: {
            mode: { supported: true, values: ["standard"] },
            margin_mm: { supported: true, min: 1, max: 127, step: 0.5 },
          },
        } as T;
      }
      if (path === "/api/printers/ql-mono/print-capabilities") {
        return {
          adapter: "brother_ql",
          model: "QL-820NWB",
          native: true,
          color_capability: "monochrome_1bit",
          roll_media_kind: "dk_2205_mono",
          default_settings: { mode: "standard", media_code: "62", cut_mode: "each_label" },
          loaded_media: { width_mm: 62, kind: "continuous", matched_code: "62" },
          modes: [
            {
              adapter: "brother_ql",
              model: "QL-820NWB",
              id: "standard",
              label: "标准",
              head_dpi: 300,
              feed_dpi: 300,
              printable_height_points: 696,
              min_length_dots: 150,
              max_length_dots: 11811,
              margin_dots: 35,
              tape_width_mm: 62,
              cross_min_margin_mm: 1.5,
            },
          ],
          fields: {
            mode: { supported: true, values: ["standard"] },
            media_code: {
              supported: true,
              values: [
                {
                  code: "62",
                  label: "62 mm 连续卷",
                  kind: "continuous",
                  width_mm: 62,
                  printable_pins: 696,
                },
                {
                  code: "29x90",
                  label: "29 × 90 mm 定长",
                  kind: "die_cut",
                  width_mm: 29,
                  length_mm: 90,
                  printable_pins: 306,
                  printable_length_dots_300: 991,
                },
              ],
            },
          },
        } as T;
      }
      if (path.includes("/media")) {
        const id = path.split("/")[3] ?? "";
        const p = printers.find((item) => item.id === id);
        return { source: "probe", recognized: true, width_mm: p?.media_width_mm ?? 24 } as T;
      }
      return {} as T;
    },
    apiBinary: async () => new Blob([new Uint8Array([137, 80, 78, 71])], { type: "image/png" }),
    getPrinters: () => printers,
    getDefaultStrategy: () => "least_loaded",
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

  return { view, store, controller };
}

afterEach(() => {
  cleanup();
});

describe("UnifiedEditorApp device paper sync end-to-end UI flow", () => {
  it("silently syncs pristine blank doc on switch, shows mismatch pill on non-pristine doc, and matches in 1 undoable step", async () => {
    const { store, controller } = setupPaperSyncApp();
    await act(async () => {
      await controller.activate({ printerId: "epson-24" });
    });

    // Epson LW 24 mm -> printable height 20.32 mm @ 300 dpi, no mismatch, no pixel readout or DPI input
    await waitFor(() => {
      expect(store.getState().document.canvas.height_mm).toBeCloseTo((240 * 25.4) / 300, 6);
    });
    expect(store.getState().document.canvas.dpi).toBe(300);
    expect(selectUnifiedIsDirty(store.getState())).toBe(false);
    expect(store.getState().past).toHaveLength(0);
    expect(screen.queryByTestId("status-bar-paper-mismatch")).toBeNull();
    expect(screen.queryByTestId("status-bar-pixels")).toBeNull();
    expect(screen.queryByTestId("unified-page-dpi")).toBeNull();
    expect(screen.getByTestId("status-bar-size").textContent).toContain("20.32 mm");

    // Switch device while still pristine blank -> silently adapts to PT-P950NW 12 mm (10.5833 mm @ 360 dpi)
    fireEvent.click(screen.getByTestId("topbar-device-picker"));
    fireEvent.click(screen.getByTestId("device-popover-item-pt-12"));
    await waitFor(() => {
      expect(store.getState().document.canvas.height_mm).toBeCloseTo((150 * 25.4) / 360, 6);
    });
    expect(store.getState().document.canvas.dpi).toBe(360);
    expect(selectUnifiedIsDirty(store.getState())).toBe(false);
    expect(store.getState().past).toHaveLength(0);
    expect(screen.queryByTestId("status-bar-paper-mismatch")).toBeNull();
    expect(screen.queryByTestId("status-bar-pixels")).toBeNull();
    expect(screen.getByTestId("status-bar-size").textContent).toContain("10.58 mm");

    // Insert text -> doc is now non-pristine -> switch back to Epson 24 mm must NOT overwrite canvas
    act(() => {
      store.getState().createAndAddObject("text", { content: "Asset-01" });
    });
    const ptHeightMm = store.getState().document.canvas.height_mm;
    fireEvent.click(screen.getByTestId("topbar-device-picker"));
    fireEvent.click(screen.getByTestId("device-popover-item-epson-24"));

    // Wait for Epson capabilities to load and mismatch pill to appear
    const matchBtn = await screen.findByTestId("status-bar-match-paper");
    expect(store.getState().document.canvas.height_mm).toBeCloseTo(ptHeightMm, 6);

    // Click one-click "匹配" button -> adapts to Epson 20.32 mm in 1 undoable step
    const pastBeforeMatch = store.getState().past.length;
    fireEvent.click(matchBtn);
    await waitFor(() => {
      expect(store.getState().document.canvas.height_mm).toBeCloseTo((240 * 25.4) / 300, 6);
    });
    expect(store.getState().past.length).toBe(pastBeforeMatch + 1);
    expect(screen.queryByTestId("status-bar-paper-mismatch")).toBeNull();

    // 1-step Undo restores exact PT 12 mm canvas height
    act(() => {
      store.getState().undo();
    });
    expect(store.getState().document.canvas.height_mm).toBeCloseTo(ptHeightMm, 6);

    controller.dispose();
  });
});
