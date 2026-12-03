import { describe, expect, it, vi } from "vitest";
import { createUnifiedSnippetStore } from "../assets/unified-catalog.ts";
import {
  createUnifiedHostEventBus,
  type PrinterSummary,
  type StorageLike,
  type UnifiedEditorHostBridge,
} from "../host/unified-host-types.ts";
import { createDefaultDocument, createDefaultUnifiedDocument } from "../model/index.ts";
import { createUnifiedEditorStore, selectUnifiedIsDirty } from "../store/index.ts";
import {
  commitGuidesToStore,
  commitInlineTextToStore,
  executeCanvasContextAction,
} from "./unified-canvas-actions.ts";
import {
  buildDeviceStatusIssues,
  buildDeviceSupplyColorTarget,
  computeSyncPaperCanvasPatch,
} from "./unified-device-context.ts";
import { createUnifiedHostController } from "./unified-host-controller.ts";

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

const SAMPLE_PRINTERS: readonly PrinterSummary[] = [
  {
    id: "p-color",
    name: "VC-500W",
    adapter: "brother_vc500w",
    enabled: true,
    status: "ready",
    color_capability: "full_color_rgb24",
    media_width_mm: 50,
  },
  {
    id: "p-bicolor",
    name: "QL-820NWB",
    adapter: "brother_ql",
    enabled: true,
    status: "ready",
    color_capability: "bicolor_black_red",
    roll_media_kind: "dk_2251_bicolor",
    roll_media_confirmable: true,
    media_width_mm: 62,
  },
  {
    id: "p-mono",
    name: "PT-P950NW",
    adapter: "brother_raster",
    enabled: true,
    status: "ready",
    color_capability: "monochrome_1bit",
    media_width_mm: 24,
  },
];

function createMockBridge(options: {
  readonly printers?: readonly PrinterSummary[];
  readonly apiImpl?: (path: string, init?: RequestInit) => Promise<unknown>;
}) {
  const calls: { path: string; method: string; body?: unknown }[] = [];
  const toasts: { message: string; kind?: string }[] = [];
  const navigated: string[] = [];
  const eventBus = createUnifiedHostEventBus();
  const printers = [...(options.printers ?? SAMPLE_PRINTERS)];

  const bridge: UnifiedEditorHostBridge = {
    api: async <T = unknown>(path: string, init?: RequestInit): Promise<T> => {
      const method = String(init?.method ?? "GET").toUpperCase();
      let parsedBody: unknown;
      if (typeof init?.body === "string") {
        try {
          parsedBody = JSON.parse(init.body);
        } catch {
          parsedBody = init.body;
        }
      } else {
        parsedBody = init?.body;
      }
      calls.push({ path, method, body: parsedBody });
      if (options.apiImpl) {
        return (await options.apiImpl(path, init)) as T;
      }
      if (path.startsWith("/api/barcodes")) {
        return { items: [], unsupported_official: [] } as T;
      }
      if (path.startsWith("/api/label-types")) {
        return { items: [] } as T;
      }
      if (path.includes("/print-capabilities")) {
        return {
          adapter: "brother_vc500w",
          model: "VC-500W",
          native: true,
          color_capability: "full_color_rgb24",
          default_settings: { mode: "vivid" },
          modes: [
            {
              adapter: "brother_vc500w",
              model: "VC-500W",
              id: "vivid",
              label: "鲜艳",
              feed_dpi: 313,
              head_dpi: 313,
              printable_height_points: 616,
              min_length_dots: 100,
              max_length_dots: 5000,
              total_max_length_dots: 5000,
              margin_dots: 12,
              actual_margin_mm: 1,
              tape_width_mm: 50,
              cross_min_margin_mm: 1,
            },
          ],
          fields: {},
        } as T;
      }
      if (path.includes("/media")) {
        return { source: "probe", recognized: true, width_mm: 50 } as T;
      }
      return {} as T;
    },
    apiBinary: async () => new Blob([new Uint8Array([137, 80, 78, 71])], { type: "image/png" }),
    getPrinters: () => printers,
    getDefaultStrategy: () => "least_loaded",
    toast: (message, kind) => {
      toasts.push({ message, kind });
    },
    onSubmitted: vi.fn(),
    syncPrinters: async () => {},
    navigateTo: (hash) => {
      navigated.push(hash);
    },
    eventBus,
    staticAssetBasePath: "",
    fetchStaticText: async () => JSON.stringify({ items: [] }),
  };

  return { bridge, calls, toasts, navigated, eventBus, printers };
}

describe("unified-host-controller & legacy migration rules", () => {
  it("opens legacy v1 mono and v2 color templates with zero writes and creates a new unified entry on first save", async () => {
    const legacyMonoDoc = {
      schema_version: 1,
      width_mm: 60,
      height_mm: 24,
      dpi: 360,
      objects: [
        {
          id: "t1",
          type: "text",
          x_mm: 2,
          y_mm: 2,
          width_mm: 40,
          height_mm: 10,
          content: "Legacy Mono",
        },
      ],
    };
    const legacyColorDoc = createDefaultDocument({ colorMode: "full_color" });

    let createdSeq = 0;
    const { bridge, calls } = createMockBridge({
      apiImpl: async (path, init) => {
        const method = String(init?.method ?? "GET").toUpperCase();
        if (path === "/api/templates/legacy-mono-1?editor_kind=all" && method === "GET") {
          return {
            id: "legacy-mono-1",
            name: "旧单色模板",
            editor_kind: "mono",
            schema_version: 1,
            revision: 3,
            updated_at: 1000,
            document: legacyMonoDoc,
          };
        }
        if (path === "/api/templates/legacy-color-1?editor_kind=all" && method === "GET") {
          return {
            id: "legacy-color-1",
            name: "旧彩色模板",
            editor_kind: "color",
            schema_version: 2,
            revision: 2,
            updated_at: 1000,
            document: legacyColorDoc,
          };
        }
        if (path === "/api/templates?editor_kind=unified" && method === "POST") {
          createdSeq += 1;
          const body = JSON.parse(String(init?.body ?? "{}")) as {
            name: string;
            document: unknown;
          };
          return {
            id: `unified-new-${createdSeq}`,
            name: body.name,
            editor_kind: "unified",
            schema_version: 3,
            revision: 1,
            updated_at: 2000,
            document: body.document,
          };
        }
        if (path.startsWith("/api/templates/unified-new-") && method === "PUT") {
          const body = JSON.parse(String(init?.body ?? "{}")) as {
            name: string;
            document: unknown;
          };
          return {
            id: `unified-new-${createdSeq}`,
            name: body.name,
            editor_kind: "unified",
            schema_version: 3,
            revision: 2,
            updated_at: 2001,
            document: body.document,
          };
        }
        return { items: [] };
      },
    });

    const store = createUnifiedEditorStore();
    const controller = createUnifiedHostController(bridge, store, {
      storage: createMemoryStorage(),
    });

    // 1. Open legacy v1 mono template -> 0 write requests
    const openedMono = await controller.openTemplate("legacy-mono-1");
    expect(openedMono.migratedFrom).toBe(1);
    expect(store.getState().document.schema_version).toBe(3);
    expect(store.getState().document.color_mode).toBe("monochrome");
    expect(calls.filter((c) => c.method !== "GET")).toHaveLength(0);

    // First save creates a NEW unified entry (POST), never overwrites legacy-mono-1
    const firstSave = await controller.saveTemplate();
    expect(firstSave.savedAsNewUnified).toBe(true);
    expect(
      calls.some((c) => c.method === "POST" && c.path === "/api/templates?editor_kind=unified"),
    ).toBe(true);
    expect(calls.some((c) => c.path.includes("legacy-mono-1") && c.method === "PUT")).toBe(false);
    expect(controller.getState().activeTemplate?.id).toBe("unified-new-1");
    expect(controller.getState().activeTemplate?.editorKind).toBe("unified");

    // Second save updates the newly created unified entry in place (PUT)
    const secondSave = await controller.saveTemplate();
    expect(secondSave.savedAsNewUnified).toBe(false);
    expect(
      calls.some(
        (c) => c.method === "PUT" && c.path === "/api/templates/unified-new-1?editor_kind=unified",
      ),
    ).toBe(true);

    // 2. Open legacy v2 color template -> first save creates a NEW unified entry
    const openedColor = await controller.openTemplate("legacy-color-1");
    expect(openedColor.migratedFrom).toBe(2);
    expect(store.getState().document.color_mode).toBe("full_color");
    const colorSave = await controller.saveTemplate();
    expect(colorSave.savedAsNewUnified).toBe(true);
    expect(controller.getState().activeTemplate?.id).toBe("unified-new-2");

    controller.dispose();
  });

  it("restores legacy drafts detached from legacy draft ID and syncs dataset via accessor & event bus", async () => {
    const legacyDraftId = "11111111-1111-4111-8111-111111111111";
    const savedDraftPuts: string[] = [];
    const { bridge, eventBus } = createMockBridge({
      apiImpl: async (path, init) => {
        const method = String(init?.method ?? "GET").toUpperCase();
        if (path === `/api/drafts/${legacyDraftId}?editor_kind=all` && method === "GET") {
          return {
            id: legacyDraftId,
            name: "旧草稿",
            editor_kind: "mono",
            schema_version: 1,
            revision: 4,
            updated_at: 1000,
            snapshot: {
              name: "旧草稿",
              document: {
                schema_version: 1,
                width_mm: 50,
                height_mm: 18,
                dpi: 360,
                objects: [],
              },
              dataset: {
                id: "ds-1",
                revision: 1,
                name: "资产清单",
                data: { columns: ["编号"], rows: [["A-01"], ["A-02"]] },
              },
              preview_row: 1,
            },
          };
        }
        if (path.startsWith("/api/drafts/") && method === "PUT") {
          savedDraftPuts.push(path);
          return {
            id: path.slice("/api/drafts/".length).split("?")[0],
            name: "旧草稿",
            editor_kind: "unified",
            schema_version: 3,
            revision: 1,
            updated_at: 2000,
            snapshot: JSON.parse(String(init?.body ?? "{}")).snapshot,
          };
        }
        return { items: [] };
      },
    });

    const store = createUnifiedEditorStore();
    const controller = createUnifiedHostController(bridge, store, {
      storage: createMemoryStorage(),
    });

    const restored = await controller.restoreDraft(legacyDraftId);
    expect(restored.migratedFrom).toBe(1);
    expect(restored.detachedFromLegacyDraft).toBe(true);
    expect(eventBus.getActiveDataset()?.name).toBe("资产清单");
    expect(eventBus.getPreviewRow()).toBe(1);

    // Edit migrated draft so saveDraftNow writes a new unified draft entry
    store.getState().createAndAddObject("text", { content: "Edited" });
    await controller.saveDraftNow();
    expect(savedDraftPuts.length).toBe(1);
    expect(savedDraftPuts[0]).not.toContain(legacyDraftId);
    expect(savedDraftPuts[0]).toContain("editor_kind=unified");

    controller.dispose();
  });

  it("activates with printerId, auto-adapts pristine doc, and confirms 62mm roll media kind", async () => {
    const rollCalls: unknown[] = [];
    const { bridge, eventBus } = createMockBridge({
      apiImpl: async (path, init) => {
        const method = String(init?.method ?? "GET").toUpperCase();
        if (path === "/api/printers/p-bicolor/roll-kind" && method === "PUT") {
          rollCalls.push(JSON.parse(String(init?.body ?? "{}")));
          return {
            ...SAMPLE_PRINTERS[1],
            roll_media_kind: "dk_2205_mono",
            color_capability: "monochrome_1bit",
          };
        }
        if (path === "/api/printers/p-bicolor/print-capabilities") {
          return {
            adapter: "brother_ql",
            model: "QL-820NWB",
            native: true,
            color_capability: rollCalls.length > 0 ? "monochrome_1bit" : "bicolor_black_red",
            roll_media_kind: rollCalls.length > 0 ? "dk_2205_mono" : "dk_2251_bicolor",
            roll_media_confirmable: true,
            default_settings: { mode: "standard" },
            modes: [
              {
                adapter: "brother_ql",
                model: "QL-820NWB",
                id: "standard",
                label: "标准",
                feed_dpi: 300,
                head_dpi: 300,
                printable_height_points: 696,
                min_length_dots: 100,
                max_length_dots: 5000,
                total_max_length_dots: 5000,
                margin_dots: 35,
                actual_margin_mm: 3,
                tape_width_mm: 62,
                cross_min_margin_mm: 1.5,
              },
            ],
            fields: {},
          };
        }
        if (path === "/api/printers/p-bicolor/media") {
          return {
            source: "probe",
            recognized: true,
            width_mm: 62,
            roll_media_kind: rollCalls.length > 0 ? "dk_2205_mono" : "dk_2251_bicolor",
            roll_media_confirmable: true,
          };
        }
        return { items: [] };
      },
    });

    const store = createUnifiedEditorStore();
    const controller = createUnifiedHostController(bridge, store, {
      storage: createMemoryStorage(),
    });

    await controller.activate({ printerId: "p-bicolor" });
    expect(controller.getState().selectedPrinterId).toBe("p-bicolor");
    expect(store.getState().document.color_mode).toBe("bicolor_black_red");
    expect(store.getState().document.canvas.height_mm).toBe(62);

    const supplyEvents: unknown[] = [];
    eventBus.on("supply:changed", (payload) => supplyEvents.push(payload));
    await controller.confirmRollMediaKind("p-bicolor", "dk_2205_mono");
    expect(rollCalls).toEqual([{ roll_media_kind: "dk_2205_mono" }]);
    expect(supplyEvents).toHaveLength(1);

    const target = buildDeviceSupplyColorTarget(
      controller.getState().printers.find((p) => p.id === "p-bicolor") ?? null,
      controller.getState().capabilities,
      controller.getState().printerMedia,
    );
    expect(target?.rollMediaKind).toBe("dk_2205_mono");

    const patch = computeSyncPaperCanvasPatch(
      controller.getState().printers.find((p) => p.id === "p-bicolor") ?? null,
      controller.getState().capabilities,
      controller.getState().printerMedia,
      store.getState().document,
    );
    // After switching to monochrome DK-2205 roll, printable height is 696 dots @ 300 dpi = 58.928 mm.
    expect(store.getState().document.color_mode).toBe("monochrome");
    expect(store.getState().document.canvas.height_mm).toBeCloseTo((696 * 25.4) / 300, 6);
    expect(patch?.height_mm).toBeCloseTo((696 * 25.4) / 300, 6);
    expect(patch?.dpi).toBe(300);

    const issues = buildDeviceStatusIssues(
      { ...SAMPLE_PRINTERS[2], status: "offline" } as PrinterSummary,
      null,
      null,
      createDefaultUnifiedDocument({ colorMode: "monochrome", widthMm: 60, heightMm: 50 }),
    );
    expect(issues.some((i) => typeof i !== "string" && i.id === "device-offline")).toBe(true);
    expect(issues.some((i) => typeof i !== "string" && i.id === "device-width-mismatch")).toBe(
      true,
    );

    controller.dispose();
  });

  it("executes canvas context actions, inline text commits, and guide transactions cleanly", () => {
    const store = createUnifiedEditorStore();
    const snippetStore = createUnifiedSnippetStore(createMemoryStorage());
    const t1 = store
      .getState()
      .createAndAddObject("text", { x_mm: 5, y_mm: 4, width_mm: 20, height_mm: 8, content: "A" });
    const t2 = store
      .getState()
      .createAndAddObject("text", { x_mm: 15, y_mm: 10, width_mm: 25, height_mm: 8, content: "B" });
    expect(t1.ok && t2.ok).toBe(true);
    if (!t1.ok || !t2.ok) return;

    store.getState().setSelectedIds([t1.value.id, t2.value.id]);
    const notified: string[] = [];
    const errors: string[] = [];
    const fitSpy = vi.fn();
    const editTableSpy = vi.fn();
    const deps = {
      store,
      snippetStore,
      onFitCanvas: fitSpy,
      onEditTable: editTableSpy,
      onNotify: (msg: string) => notified.push(msg),
      onError: (msg: string) => errors.push(msg),
    };

    executeCanvasContextAction({ actionId: "group" }, deps);
    expect(store.getState().document.groups).toHaveLength(1);
    executeCanvasContextAction({ actionId: "ungroup" }, deps);
    expect(store.getState().document.groups).toHaveLength(0);

    store.getState().setSelectedIds([t1.value.id, t2.value.id]);
    executeCanvasContextAction({ actionId: "add-snippet" }, deps);
    expect(snippetStore.list()).toHaveLength(1);

    executeCanvasContextAction({ actionId: "copy" }, deps);
    executeCanvasContextAction({ actionId: "paste-at", pointMm: { x: 2, y: 2 } }, deps);
    expect(store.getState().document.objects.length).toBe(4);

    executeCanvasContextAction({ actionId: "auto-length" }, deps);
    executeCanvasContextAction({ actionId: "fit" }, deps);
    expect(fitSpy).toHaveBeenCalledTimes(1);

    commitInlineTextToStore(
      store,
      { kind: "text", objectId: t1.value.id, tableGroupId: null, tableCell: null },
      "Updated Inline",
      (msg) => errors.push(msg),
    );
    const updated = store.getState().document.objects.find((o) => o.id === t1.value.id);
    expect(updated?.type === "text" && updated.content).toBe("Updated Inline");

    commitGuidesToStore(
      store,
      [
        { id: "g1", axis: "x", pos_mm: 10 },
        { id: "g2", axis: "y", pos_mm: 8 },
      ],
      (msg) => errors.push(msg),
    );
    expect(store.getState().document.guides).toHaveLength(2);
    store.getState().undo();
    expect(store.getState().document.guides).toHaveLength(0);
    expect(errors).toEqual([]);
  });

  it("silently syncs pristine blank doc to Epson 24mm / PT 12mm printable heights, reacts to printersSynced, and preserves templates/drafts", async () => {
    let ptWidthMm = 24;
    let ptPrintablePoints = 256;
    const hwPrinters: PrinterSummary[] = [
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
        id: "pt-dyn",
        name: "PT-P950NW",
        adapter: "brother_raster",
        enabled: true,
        status: "ready",
        color_capability: "monochrome_1bit",
        media_width_mm: 24,
      },
    ];

    const { bridge, printers: mockPrinters } = createMockBridge({
      printers: hwPrinters,
      apiImpl: async (path, init) => {
        const method = String(init?.method ?? "GET").toUpperCase();
        if (path === "/api/printers/epson-24/print-capabilities") {
          return {
            adapter: "epson_labelworks",
            model: "LW-Z5000",
            native: true,
            color_capability: "monochrome_1bit",
            default_settings: { mode: "standard" },
            loaded_media: { width_mm: 24, media_type: 0 },
            modes: [
              {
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
            fields: { margin_mm: { supported: false } },
          };
        }
        if (path === "/api/printers/epson-24/media") {
          return { source: "probe", recognized: true, width_mm: 24, media_type: 0 };
        }
        if (path === "/api/printers/pt-dyn/print-capabilities") {
          return {
            adapter: "brother_raster",
            model: "PT-P950NW",
            native: true,
            color_capability: "monochrome_1bit",
            default_settings: { mode: "standard", margin_mm: 1 },
            loaded_media: { width_mm: ptWidthMm, media_type: 1 },
            modes: [
              {
                id: "standard",
                label: "标准",
                head_dpi: 360,
                feed_dpi: 360,
                printable_height_points: ptPrintablePoints,
                min_length_dots: 64,
                max_length_dots: 14000,
                margin_dots: 14,
                min_margin_dots: 14,
                max_margin_dots: 1800,
                tape_width_mm: ptWidthMm,
                cross_min_margin_mm: 0,
              },
            ],
            fields: { margin_mm: { supported: true, min: 1, max: 127 } },
          };
        }
        if (path === "/api/printers/pt-dyn/media") {
          return { source: "probe", recognized: true, width_mm: ptWidthMm, media_type: 1 };
        }
        if (path === "/api/templates/tpl-custom?editor_kind=all" && method === "GET") {
          return {
            id: "tpl-custom",
            name: "保留尺寸模板",
            editor_kind: "unified",
            schema_version: 3,
            revision: 1,
            updated_at: 1000,
            document: createDefaultUnifiedDocument({
              colorMode: "monochrome",
              widthMm: 95,
              heightMm: 32,
              dpi: 360,
            }),
          };
        }
        return { items: [] };
      },
    });

    const store = createUnifiedEditorStore();
    const controller = createUnifiedHostController(bridge, store, {
      storage: createMemoryStorage(),
    });

    const setPtWidth = (w: number, pts: number) => {
      ptWidthMm = w;
      ptPrintablePoints = pts;
      const cur = mockPrinters[1];
      if (cur) mockPrinters[1] = { ...cur, media_width_mm: w };
    };

    // 1. Activate with Epson LW 24 mm -> silent pristine sync to 20.32 mm @ 300 dpi
    await controller.activate({ printerId: "epson-24" });
    expect(store.getState().document.canvas.height_mm).toBeCloseTo((240 * 25.4) / 300, 6);
    expect(store.getState().document.canvas.dpi).toBe(300);
    expect(selectUnifiedIsDirty(store.getState())).toBe(false);
    expect(store.getState().past).toHaveLength(0);

    // 2. Switch to PT-P950NW 12 mm (printable 150 dots @ 360 dpi = 10.5833 mm)
    setPtWidth(12, 150);
    await controller.selectPrinter("pt-dyn");
    expect(store.getState().document.canvas.height_mm).toBeCloseTo((150 * 25.4) / 360, 6);
    expect(store.getState().document.canvas.dpi).toBe(360);
    expect(selectUnifiedIsDirty(store.getState())).toBe(false);
    expect(store.getState().past).toHaveLength(0);

    // 3. Background printersSynced reports tape changed 12 mm -> 24 mm while doc is still pristine
    setPtWidth(24, 256);
    await controller.printersSynced();
    expect(store.getState().document.canvas.height_mm).toBeCloseTo((256 * 25.4) / 360, 6);
    expect(selectUnifiedIsDirty(store.getState())).toBe(false);
    expect(store.getState().past).toHaveLength(0);

    // 4. Insert text (doc becomes non-pristine) -> tape changes back to 12 mm -> canvas NOT overwritten
    store.getState().createAndAddObject("text", { content: "Keep Size" });
    const heightBeforeSync = store.getState().document.canvas.height_mm;
    setPtWidth(12, 150);
    await controller.printersSynced();
    expect(store.getState().document.canvas.height_mm).toBeCloseTo(heightBeforeSync, 6);

    // 5. Open user template -> saved 95x32 mm dimensions preserved despite 12 mm tape loaded
    await controller.openTemplate("tpl-custom");
    expect(store.getState().document.canvas.width_mm).toBe(95);
    expect(store.getState().document.canvas.height_mm).toBe(32);

    // 6. Explicit newDocument re-syncs to current PT 12 mm printable height silently
    await controller.newDocument({ colorMode: "monochrome" });
    expect(store.getState().document.canvas.height_mm).toBeCloseTo((150 * 25.4) / 360, 6);
    expect(selectUnifiedIsDirty(store.getState())).toBe(false);
    expect(store.getState().past).toHaveLength(0);

    controller.dispose();
  });

  it("probes only the selected printer on syncPrinters and keeps failure toasts concise (UF-10)", async () => {
    const globalSyncSpy = vi.fn(async () => {});
    let failProbe = false;
    const { bridge, calls, toasts, eventBus } = createMockBridge({
      apiImpl: async (path, init) => {
        const method = String(init?.method ?? "GET").toUpperCase();
        if (path === "/api/printers/p-mono/probe" && method === "POST") {
          if (failProbe) {
            throw new Error(
              "10 台打印机同步失败：设备 1 超时、设备 2 离线、设备 3 未装标签带、设备 4 舱盖未关、设备 5 无法连接",
            );
          }
          return { ...SAMPLE_PRINTERS[2], status: "ready" };
        }
        if (path === "/api/printers" && method === "GET") {
          return SAMPLE_PRINTERS;
        }
        if (path.includes("/print-capabilities")) {
          return {
            adapter: "brother_raster",
            model: "PT-P950NW",
            native: true,
            default_settings: { mode: "standard" },
            modes: [],
            fields: {},
          };
        }
        if (path.includes("/media")) {
          return { source: "probe", recognized: true, width_mm: 24, media_name: "覆膜带" };
        }
        return { items: [] };
      },
    });
    const patchedBridge: UnifiedEditorHostBridge = { ...bridge, syncPrinters: globalSyncSpy };
    const store = createUnifiedEditorStore();
    const controller = createUnifiedHostController(patchedBridge, store, {
      storage: createMemoryStorage(),
    });
    const syncedEvents: Array<{ printerIds?: readonly string[] }> = [];
    eventBus.on("printers:synced", (payload) => syncedEvents.push(payload));

    await controller.selectPrinter("p-mono");
    calls.length = 0;
    toasts.length = 0;

    await controller.syncPrinters();
    expect(globalSyncSpy).not.toHaveBeenCalled();
    expect(calls.filter((c) => c.path.includes("/probe"))).toEqual([
      { path: "/api/printers/p-mono/probe", method: "POST", body: undefined },
    ]);
    expect(syncedEvents.at(-1)?.printerIds).toEqual(["p-mono"]);
    expect(toasts.at(-1)?.message).toBe("已同步设备状态");

    failProbe = true;
    toasts.length = 0;
    await controller.syncPrinters();
    expect(globalSyncSpy).not.toHaveBeenCalled();
    expect(toasts.at(-1)?.kind).toBe("error");
    expect(toasts.at(-1)?.message).toBe("设备同步失败");
    expect((toasts.at(-1)?.message ?? "").length).toBeLessThanOrEqual(20);

    // B-5: silent refresh probes the selected printer without emitting toasts
    failProbe = false;
    calls.length = 0;
    toasts.length = 0;
    await controller.syncPrinters("p-mono", { silent: true });
    expect(calls.filter((c) => c.path.includes("/probe"))).toEqual([
      { path: "/api/printers/p-mono/probe", method: "POST", body: undefined },
    ]);
    expect(toasts).toHaveLength(0);

    // Empty printer list falls back to bridge.syncPrinters().
    const emptyBridge = createMockBridge({ printers: [] });
    const emptySyncSpy = vi.fn(async () => {});
    const emptyCtrl = createUnifiedHostController(
      { ...emptyBridge.bridge, syncPrinters: emptySyncSpy },
      createUnifiedEditorStore(),
      { storage: createMemoryStorage() },
    );
    await emptyCtrl.syncPrinters();
    expect(emptySyncSpy).toHaveBeenCalledTimes(1);

    emptyCtrl.dispose();
    controller.dispose();
  });
});
