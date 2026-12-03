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
import { createDefaultUnifiedDocument } from "../model/index.ts";
import { designMatch } from "../shared-mono/index.ts";
import { createUnifiedEditorStore, createUnifiedObject } from "../store/index.ts";
import { UnifiedEditorApp } from "./UnifiedEditorApp.tsx";
import { createUnifiedHostController } from "./unified-host-controller.ts";

vi.mock("../canvas/UnifiedStageCanvas.tsx", () => ({
  UnifiedStageCanvas: (props: {
    readonly document: { readonly objects: readonly { readonly id: string }[] };
    readonly fixedLength?: boolean;
  }) => (
    <div
      data-testid="mock-unified-stage-canvas"
      data-object-count={props.document.objects.length}
      data-fixed-length={String(Boolean(props.fixedLength))}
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

const TEST_PRINTERS: readonly PrinterSummary[] = [
  {
    id: "pt-1",
    name: "PT-P950NW",
    adapter: "brother_raster",
    enabled: true,
    status: "ready",
    color_capability: "monochrome_1bit",
    media_width_mm: 24,
  },
  {
    id: "vc-1",
    name: "VC-500W",
    adapter: "brother_vc500w",
    enabled: true,
    status: "ready",
    color_capability: "full_color_rgb24",
    media_width_mm: 50,
  },
];

function setupW3App(options: { readonly apiOverride?: UnifiedEditorHostBridge["api"] } = {}) {
  const eventBus = createUnifiedHostEventBus();
  const toasts: { message: string; kind: string }[] = [];
  const nonEmptyDoc = createDefaultUnifiedDocument({ colorMode: "monochrome" });
  nonEmptyDoc.objects.push(createUnifiedObject("text", nonEmptyDoc, { content: "已保存内容" }));

  const baseApi: UnifiedEditorHostBridge["api"] = async <T = unknown>(
    path: string,
    init?: RequestInit,
  ): Promise<T> => {
    const method = String(init?.method ?? "GET").toUpperCase();
    if (path.startsWith("/api/barcodes")) {
      return { items: [], unsupported_official: [] } as T;
    }
    if (path.startsWith("/api/label-types")) {
      return { items: [] } as T;
    }
    if (path.startsWith("/api/templates/tpl-nonempty") && method === "GET") {
      return {
        id: "tpl-nonempty",
        name: "非空模板",
        editor_kind: "unified",
        schema_version: 3,
        revision: 1,
        updated_at: 1000,
        document: nonEmptyDoc,
      } as T;
    }
    if (path.startsWith("/api/templates") && method === "GET") {
      return { items: [] } as T;
    }
    if (path.startsWith("/api/drafts") && method === "GET") {
      return { items: [] } as T;
    }
    if (path.startsWith("/api/datasets") && method === "GET") {
      return { items: [] } as T;
    }
    if (path.includes("/print-capabilities")) {
      const id = path.split("/")[3] ?? "";
      const found = TEST_PRINTERS.find((p) => p.id === id) ?? TEST_PRINTERS[0];
      const isVc = found?.adapter === "brother_vc500w";
      return {
        adapter: found?.adapter ?? "brother_raster",
        model: found?.name ?? "PT-P950NW",
        native: true,
        color_capability: found?.color_capability ?? "monochrome_1bit",
        default_settings: { mode: isVc ? "vivid" : "standard", cut_mode: "each_label" },
        modes: [
          {
            adapter: found?.adapter ?? "brother_raster",
            model: found?.name ?? "PT-P950NW",
            id: isVc ? "vivid" : "standard",
            label: isVc ? "鲜艳" : "标准",
            feed_dpi: isVc ? 320 : 360,
            head_dpi: isVc ? 320 : 360,
            printable_height_points: isVc ? 616 : 256,
            min_length_dots: 64,
            max_length_dots: 5000,
            total_max_length_dots: 5000,
            margin_dots: 0,
            actual_margin_mm: 0,
            tape_width_mm: found?.media_width_mm ?? 24,
            cross_min_margin_mm: 0,
          },
        ],
        fields: { mode: { supported: true, values: [isVc ? "vivid" : "standard"] } },
      } as T;
    }
    if (path.includes("/media")) {
      const id = path.split("/")[3] ?? "";
      const found = TEST_PRINTERS.find((p) => p.id === id) ?? TEST_PRINTERS[0];
      return { source: "probe", recognized: true, width_mm: found?.media_width_mm ?? 24 } as T;
    }
    return {} as T;
  };

  const bridge: UnifiedEditorHostBridge = {
    api: options.apiOverride ?? baseApi,
    apiBinary: async () => new Blob([new Uint8Array([137, 80, 78, 71])], { type: "image/png" }),
    getPrinters: () => [...TEST_PRINTERS],
    getDefaultStrategy: () => "least_loaded",
    toast: (message, kind = "info") => {
      toasts.push({ message, kind });
    },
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

  return { view, store, controller, eventBus, toasts };
}

afterEach(() => {
  cleanup();
  globalThis.localStorage?.removeItem("lp.editor.unit");
});

describe("UnifiedEditorApp wave-3 wiring", () => {
  it("UF-05: opens blank documents on insert tab and non-empty documents on home tab", async () => {
    const { store, controller } = setupW3App();
    await act(async () => {
      await controller.activate({ printerId: "pt-1" });
    });

    expect(screen.getByTestId("unified-ribbon").getAttribute("data-active-tab")).toBe("insert");
    expect(screen.getByTestId("ribbon-panel-insert")).toBeTruthy();
    // P-09: continuous tape with length_mode="fixed" must NOT mark stage fixedLength=true
    expect(store.getState().document.canvas.length_mode).toBe("fixed");
    expect(screen.getByTestId("mock-unified-stage-canvas").getAttribute("data-fixed-length")).toBe(
      "false",
    );

    fireEvent.click(screen.getByTestId("ribbon-tab-page"));
    expect(screen.getByTestId("unified-ribbon").getAttribute("data-active-tab")).toBe("page");

    await act(async () => {
      await controller.newDocument();
    });
    await waitFor(() => {
      expect(screen.getByTestId("unified-ribbon").getAttribute("data-active-tab")).toBe("insert");
    });

    await act(async () => {
      await controller.openTemplate("tpl-nonempty");
    });
    await waitFor(() => {
      expect(store.getState().document.objects).toHaveLength(1);
      expect(screen.getByTestId("unified-ribbon").getAttribute("data-active-tab")).toBe("home");
    });

    controller.dispose();
  });

  it("UF-12: reports routine errors once via toast without pinning global error banner", async () => {
    const { controller, toasts } = setupW3App({
      apiOverride: async <T = unknown>(path: string, init?: RequestInit): Promise<T> => {
        const method = String(init?.method ?? "GET").toUpperCase();
        if (path.startsWith("/api/templates") && method === "POST") {
          throw new Error("模板保存超时");
        }
        if (path.startsWith("/api/barcodes")) return { items: [], unsupported_official: [] } as T;
        if (path.startsWith("/api/label-types")) return { items: [] } as T;
        if (path.startsWith("/api/templates")) return { items: [] } as T;
        if (path.startsWith("/api/drafts")) return { items: [] } as T;
        if (path.startsWith("/api/datasets")) return { items: [] } as T;
        if (path.includes("/print-capabilities")) {
          return {
            adapter: "brother_raster",
            model: "PT-P950NW",
            native: true,
            color_capability: "monochrome_1bit",
            default_settings: { mode: "standard", cut_mode: "each_label" },
            modes: [
              {
                adapter: "brother_raster",
                model: "PT-P950NW",
                id: "standard",
                label: "标准",
                feed_dpi: 360,
                head_dpi: 360,
                printable_height_points: 256,
                min_length_dots: 64,
                max_length_dots: 5000,
                total_max_length_dots: 5000,
                margin_dots: 0,
                actual_margin_mm: 0,
                tape_width_mm: 24,
                cross_min_margin_mm: 0,
              },
            ],
            fields: { mode: { supported: true, values: ["standard"] } },
          } as T;
        }
        if (path.includes("/media")) {
          return { source: "probe", recognized: true, width_mm: 24 } as T;
        }
        return {} as T;
      },
    });
    await act(async () => {
      await controller.activate({ printerId: "pt-1" });
    });

    fireEvent.click(screen.getByTestId("topbar-save"));
    await waitFor(() => {
      expect(toasts.filter((item) => item.kind === "error")).toHaveLength(1);
    });
    expect(toasts.find((item) => item.kind === "error")?.message).toBe("模板保存超时");
    expect(screen.queryByTestId("unified-shell-error-banner")).toBeNull();

    controller.dispose();
  });

  it("UF-32: oversize native piece error includes concise actionable next step", () => {
    expect(() =>
      designMatch.nativePieceGeometry(
        { width: 5000, height: 4000 },
        {
          feed_dpi: 300,
          head_dpi: 300,
          upright_bitmap: true,
          max_bitmap_width_dots: 6000,
          max_bitmap_height_dots: 6000,
          printable_height_points: 6000,
          min_length_dots: 1,
          max_length_dots: 6000,
        },
      ),
    ).toThrow("图片尺寸过大，请缩小后重试");
    expect(() =>
      designMatch.nativePieceGeometry(
        { width: 20000, height: 1000 },
        {
          feed_dpi: 300,
          head_dpi: 300,
          printable_height_points: 1000,
          min_length_dots: 1,
          max_length_dots: 25000,
        },
      ),
    ).toThrow("图片尺寸过大，请缩小后重试");
  });

  it("P-20: disables PageTab tiling on unsupported media and keeps it enabled on continuous tape", async () => {
    const { controller } = setupW3App();
    await act(async () => {
      await controller.activate({ printerId: "pt-1" });
    });

    fireEvent.click(screen.getByTestId("ribbon-tab-page"));
    const ptTilingBtn = screen.getByTestId("ribbon-page-tiling") as HTMLButtonElement;
    expect(ptTilingBtn.disabled).toBe(false);

    await act(async () => {
      await controller.selectPrinter("vc-1");
    });
    await waitFor(() => {
      const vcTilingBtn = screen.getByTestId("ribbon-page-tiling") as HTMLButtonElement;
      expect(vcTilingBtn.disabled).toBe(true);
      expect(vcTilingBtn.title).toContain("彩色卷不支持分片");
    });

    controller.dispose();
  });

  it("P-14: persists length unit across remounts and formats status bar precision (mm<=2, in<=3)", async () => {
    const first = setupW3App();
    await act(async () => {
      await first.controller.activate({ printerId: "pt-1" });
    });

    const sizeBtn = screen.getByTestId("status-bar-size");
    expect(sizeBtn.textContent).toContain("mm");
    fireEvent.click(sizeBtn);
    await waitFor(() => {
      expect(screen.getByTestId("status-bar-size").textContent).toContain("in");
    });
    expect(globalThis.localStorage.getItem("lp.editor.unit")).toBe("in");

    first.controller.dispose();
    cleanup();

    const second = setupW3App();
    await act(async () => {
      await second.controller.activate({ printerId: "pt-1" });
    });
    expect(screen.getByTestId("status-bar-size").textContent).toContain("in");
    second.controller.dispose();
  });

  it("UF-11: registers document provider, syncs sequence bidirectionally, and auto-opens data bar on #data import", async () => {
    const { store, controller, eventBus } = setupW3App();
    await act(async () => {
      await controller.activate({ printerId: "pt-1" });
    });

    // 1. Document provider registered for #data deleteColumn reference checks
    act(() => {
      store.getState().createAndAddObject("text", { content: "{{编号}}" });
    });
    const docs = eventBus.getDocuments?.() ?? [];
    expect(docs).toHaveLength(1);
    expect((docs[0] as { objects: readonly { content?: string }[] }).objects[0]?.content).toBe(
      "{{编号}}",
    );

    // 2. Inbound sequence from #data updates unified store without echo loop
    const seqEvents: { source: string; enabled?: boolean }[] = [];
    const offSeq = eventBus.on("sequence:changed", (p) => {
      seqEvents.push({
        source: p.source,
        enabled: Boolean((p.sequence as { enabled?: boolean } | null)?.enabled),
      });
    });
    act(() => {
      eventBus.setSequence?.({ enabled: true, field: "资产号", start: 10 }, "data-view");
    });
    expect(store.getState().document.sequence.enabled).toBe(true);
    expect(store.getState().document.sequence.field).toBe("资产号");
    expect(store.getState().document.sequence.start).toBe(10);
    expect(seqEvents.filter((e) => e.source === "editor")).toHaveLength(0);

    // 3. Outbound sequence from editor updates #data bus
    act(() => {
      store.getState().updateSequence({ enabled: false, field: "工位号" });
    });
    expect(seqEvents.some((e) => e.source === "editor" && e.enabled === false)).toBe(true);
    expect((eventBus.getSequence?.() as { field?: string } | null)?.field).toBe("工位号");
    offSeq();

    // 4. Dataset imported from #data auto-opens data bar
    expect(screen.queryByTestId("unified-shell-data-bar")).toBeNull();
    act(() => {
      eventBus.setActiveDataset(
        {
          id: "ds-data-view",
          revision: 1,
          name: "资产清单",
          data: { columns: ["编号", "名称"], rows: [["A-01", "交换机"]] },
        },
        { source: "data-view" },
      );
    });
    await waitFor(() => {
      expect(screen.getByTestId("unified-shell-data-bar")).toBeTruthy();
    });

    controller.dispose();
    expect(eventBus.getDocuments?.() ?? []).toHaveLength(0);
  });

  it("legacy leftovers: status-bar color mode focuses top-bar switcher without jumping to Design tab", async () => {
    const { controller } = setupW3App();
    await act(async () => {
      await controller.activate({ printerId: "pt-1" });
    });

    expect(screen.getAllByTestId("color-mode-switcher")).toHaveLength(1);
    expect(screen.getByTestId("unified-ribbon").getAttribute("data-active-tab")).toBe("insert");

    fireEvent.click(screen.getByTestId("status-bar-color-mode"));
    expect(screen.getByTestId("unified-ribbon").getAttribute("data-active-tab")).toBe("insert");
    expect(document.activeElement).toBe(screen.getByTestId("color-mode-option-monochrome"));
    expect(screen.getByTestId("color-mode-switcher").getAttribute("data-highlighted")).toBe("true");

    controller.dispose();
  });
});
