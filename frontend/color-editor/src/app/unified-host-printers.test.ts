import { readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it, vi } from "vitest";
import type {
  UnifiedSymbolCategory,
  UnifiedSymbolLibrary,
  UnifiedSymbolLoader,
  UnifiedSymbolRecord,
} from "../assets/unified-catalog.ts";
import type { HostToastKind, HostToastOptions, PrinterSummary } from "../host/bridge.ts";
import { createUnifiedHostApiClient } from "../host/unified-api-client.ts";
import {
  createUnifiedHostEventBus,
  type UnifiedEditorHostBridge,
} from "../host/unified-host-types.ts";
import { reconcileAlertOnNotice, shouldClearAlert } from "../shared-mono/notice-timer.ts";
import { createPaperLengthTracker, createUnifiedEditorStore } from "../store/index.ts";
import { createUnifiedHostDeviceService } from "./unified-host-printers.ts";

function makeDeviceService(opts?: {
  printers?: PrinterSummary[];
  apiImpl?: (path: string, init?: RequestInit) => Promise<unknown>;
}) {
  const emit = vi.fn();
  const eventBus = createUnifiedHostEventBus();
  const toasts: Array<{ message: string; kind?: HostToastKind; options?: HostToastOptions }> = [];
  const initialPrinters = opts?.printers ?? [];
  const bridge: UnifiedEditorHostBridge = {
    api: vi.fn(async (path, init) =>
      opts?.apiImpl ? ((await opts.apiImpl(path, init)) as never) : ({} as never),
    ),
    apiBinary: vi.fn(async () => new Blob()),
    getPrinters: () => [...initialPrinters],
    getDefaultStrategy: () => "least_loaded",
    toast: (message, kind, options) => {
      toasts.push({ message, kind, options });
    },
    onSubmitted: vi.fn(),
    syncPrinters: vi.fn(async () => {}),
    navigateTo: vi.fn(),
    eventBus,
    staticAssetBasePath: "",
    fetchStaticText: async () => "{}",
  };
  const store = createUnifiedEditorStore();
  const apiClient = createUnifiedHostApiClient(bridge);
  const sampleSymbol: UnifiedSymbolRecord = {
    id: "sym-check",
    name: "Check",
    category: "marks",
    categoryName: "标记",
    zh: ["对勾"],
    en: ["check"],
    d: "M4 12l5 5L20 6",
    layers: [],
  };
  const sampleCategory: UnifiedSymbolCategory = {
    id: "marks",
    name: "标记",
    symbols: [sampleSymbol],
  };
  const symbolLib: UnifiedSymbolLibrary = {
    categories: [sampleCategory],
    byId: new Map([[sampleSymbol.id, sampleSymbol]]),
    all: [sampleSymbol],
  };
  const symbolLoader: UnifiedSymbolLoader = {
    loadAll: vi.fn(async () => symbolLib),
    loadPack: vi.fn(async () => sampleCategory),
    getLoadedLibrary: () => symbolLib,
    getLoadedSymbol: (id) => symbolLib.byId.get(id),
    isPackLoaded: () => true,
  };

  const service = createUnifiedHostDeviceService({
    bridge,
    store,
    apiClient,
    eventBus,
    symbolLoader,
    paperLengthTracker: createPaperLengthTracker(),
    hasActiveTemplate: () => false,
    emit,
  });

  return { service, emit, symbolLoader, toasts, store, eventBus };
}

describe("createUnifiedHostDeviceService lazy asset catalog", () => {
  it("keeps unified-catalog out of static runtime imports in unified-host-printers.ts", () => {
    const src = readFileSync(join(import.meta.dirname, "unified-host-printers.ts"), "utf8");
    expect(src).not.toMatch(
      /import\s+\{[^}]*createUnifiedAssetRegistry[^}]*\}\s+from\s+["']\.\.\/assets\/unified-catalog\.ts["']/,
    );
    expect(src).toContain('import("../assets/unified-catalog.ts")');
  });

  it("loads the built-in asset catalog on demand on first lookup and notifies subscribers with a fresh reference", async () => {
    const { service, emit } = makeDeviceService();
    const initialRegistry = service.getAssetRegistry();

    // First synchronous lookup triggers dynamic import and returns undefined until resolved.
    expect(initialRegistry.getPattern("pattern-dots")).toBeUndefined();

    const loaded = await service.ensureAssetRegistryLoaded();
    expect(loaded).not.toBeNull();
    expect(emit).toHaveBeenCalled();

    const refreshedRegistry = service.getAssetRegistry();
    expect(refreshedRegistry).not.toBe(initialRegistry);

    const catalog = await import("../assets/unified-catalog.ts");
    const firstFrameId = catalog.UNIFIED_FRAMES[0]?.id ?? "";
    const firstStickerId = catalog.UNIFIED_STICKERS[0]?.id ?? "";

    // Both the refreshed reference and the previously captured proxy resolve built-in assets.
    expect(refreshedRegistry.getPattern("pattern-dots")).toBeDefined();
    expect(initialRegistry.getPattern("pattern-dots")).toBeDefined();
    expect(refreshedRegistry.getFrame(firstFrameId)).toBeDefined();
    expect(refreshedRegistry.getSticker(firstStickerId)).toBeDefined();
  });

  it("loads symbols independently and preserves symbol lookups after catalog loads", async () => {
    const { service, emit } = makeDeviceService();
    await service.ensureSymbolLibraryLoaded();
    expect(emit).toHaveBeenCalled();

    const regAfterSymbols = service.getAssetRegistry() as unknown as {
      getSymbol(id: string): unknown;
    };
    expect(regAfterSymbols.getSymbol("sym-check")).toBeDefined();

    await service.ensureAssetRegistryLoaded();
    const regAfterCatalog = service.getAssetRegistry() as unknown as {
      getSymbol(id: string): unknown;
    };
    expect(regAfterCatalog.getSymbol("sym-check")).toBeDefined();
  });

  it("propagates multi-step sync errors and scopes toast sources per printer", async () => {
    const pA: PrinterSummary = {
      id: "p-a",
      name: "设备 A",
      adapter: "brother_raster",
      model: "PT-P950NW",
      status: "ready",
    };
    const pB: PrinterSummary = {
      id: "p-b",
      name: "设备 B",
      adapter: "brother_raster",
      model: "PT-P950NW",
      status: "ready",
    };
    let failMediaA = true;
    const { service, toasts } = makeDeviceService({
      printers: [pA, pB],
      apiImpl: async (path, init) => {
        const method = String(init?.method ?? "GET").toUpperCase();
        if (path === "/api/printers/p-a/probe" && method === "POST") return pA;
        if (path === "/api/printers/p-b/probe" && method === "POST") return pB;
        if (path === "/api/printers" && method === "GET") return [pA, pB];
        if (path.includes("/print-capabilities")) {
          return { adapter: "brother_raster", model: "PT-P950NW", native: true, modes: [] };
        }
        if (path === "/api/printers/p-a/media" && failMediaA) {
          throw new Error("读取耗材失败");
        }
        if (path.includes("/media")) {
          return { source: "probe", recognized: true, width_mm: 24 };
        }
        return {};
      },
    });

    // 1. Probe succeeds, but /media fails -> must report error with source "sync:p-a" (never "ok")
    await service.syncPrinters("p-a");
    const errA = toasts.at(-1);
    expect(errA?.kind).toBe("error");
    expect(errA?.options?.source).toBe("sync:p-a");
    expect(errA?.options?.details?.[0]?.detail).toContain("读取耗材失败");
    expect(typeof errA?.options?.formatBatchSummary).toBe("function");

    // Merging a second single-printer sync failure retains p-a and updates count to 2
    const mergedWithB = reconcileAlertOnNotice(
      {
        message: errA?.message ?? "",
        tone: "error",
        source: errA?.options?.source ?? "",
        sources: errA?.options?.sources ?? [],
        details: errA?.options?.details ?? [],
        formatBatchSummary: errA?.options?.formatBatchSummary ?? null,
      },
      {
        tone: "error",
        message: "同步失败",
        source: "sync:p-b",
        sources: ["sync:p-b"],
        details: [{ source: "sync:p-b", title: "设备 B", detail: "超时", tone: "error" }],
        formatBatchSummary: errA?.options?.formatBatchSummary ?? null,
      },
    );
    expect(mergedWithB.status).toBe("updated");
    expect(mergedWithB.alert?.message).toBe("2 台同步失败");
    expect(mergedWithB.alert?.sources).toEqual(["sync:p-a", "sync:p-b"]);

    // 2. Syncing device B succeeds -> source "sync:p-b" must NOT clear "sync:p-a"
    await service.syncPrinters("p-b");
    const okB = toasts.at(-1);
    expect(okB?.kind).toBe("ok");
    expect(okB?.options?.source).toBe("sync:p-b");
    expect(
      shouldClearAlert(errA?.options?.source ?? "", "success", okB?.options?.source ?? ""),
    ).toBe(false);

    // 3. Retrying device A succeeds -> source "sync:p-a" clears "sync:p-a"
    failMediaA = false;
    await service.syncPrinters("p-a");
    const okA = toasts.at(-1);
    expect(okA?.kind).toBe("ok");
    expect(okA?.options?.source).toBe("sync:p-a");
    expect(
      shouldClearAlert(errA?.options?.source ?? "", "success", okA?.options?.source ?? ""),
    ).toBe(true);
  });

  it("R3c: suppresses late sync toasts and device refreshes when aborted or after printer switch", async () => {
    const pA: PrinterSummary = {
      id: "p-a",
      name: "设备 A",
      adapter: "brother_raster",
      model: "PT-P950NW",
      status: "ready",
      media_width_mm: 24,
    };
    const pB: PrinterSummary = {
      id: "p-b",
      name: "设备 B",
      adapter: "brother_raster",
      model: "PT-P950NW",
      status: "ready",
      media_width_mm: 12,
    };
    const probePending: Array<{ resolve: (v: unknown) => void; reject: (e: Error) => void }> = [];
    const { service, toasts } = makeDeviceService({
      printers: [pA, pB],
      apiImpl: async (path, init) => {
        const method = String(init?.method ?? "GET").toUpperCase();
        if (path === "/api/printers/p-a/probe" && method === "POST") {
          return new Promise((resolve, reject) => {
            probePending.push({ resolve, reject });
          });
        }
        if (path === "/api/printers" && method === "GET") return [pA, pB];
        if (path.includes("/print-capabilities")) {
          return { adapter: "brother_raster", model: "PT-P950NW", native: true, modes: [] };
        }
        if (path.includes("/media")) {
          return { source: "probe", recognized: true, width_mm: 24 };
        }
        return {};
      },
    });

    const controller = new AbortController();
    const pendingSync = service.syncPrinters("p-a", { signal: controller.signal } as never);
    await new Promise((r) => setTimeout(r, 10));
    expect(probePending).toHaveLength(1);

    // Abort (simulating print dialog unmount or printer switch) before probe finishes
    controller.abort();
    probePending[0]?.resolve(pA);
    await pendingSync;

    expect(toasts).toHaveLength(0);
  });

  it("R3c: skips late selectPrinter pristine paper sync after switching to another printer", async () => {
    const pA: PrinterSummary = {
      id: "p-a",
      name: "设备 A",
      adapter: "brother_raster",
      model: "PT-P950NW",
      status: "ready",
      media_width_mm: 24,
    };
    const pB: PrinterSummary = {
      id: "p-b",
      name: "设备 B",
      adapter: "brother_raster",
      model: "PT-P950NW",
      status: "ready",
      media_width_mm: 12,
    };
    const mediaPendingA: Array<(v: unknown) => void> = [];
    const { service, emit } = makeDeviceService({
      printers: [pA, pB],
      apiImpl: async (path) => {
        if (path.includes("/print-capabilities")) {
          return { adapter: "brother_raster", model: "PT-P950NW", native: true, modes: [] };
        }
        if (path === "/api/printers/p-a/media") {
          return new Promise((resolve) => {
            mediaPendingA.push(resolve);
          });
        }
        if (path === "/api/printers/p-b/media") {
          return { source: "probe", recognized: true, width_mm: 12 };
        }
        return {};
      },
    });
    service.refreshPrinters();
    const selA = service.selectPrinter("p-a");
    await new Promise((r) => setTimeout(r, 10));
    expect(mediaPendingA).toHaveLength(1);

    await service.selectPrinter("p-b");
    emit.mockClear();
    mediaPendingA[0]?.({ source: "probe", recognized: true, width_mm: 24 });
    await selA;
    // Stale p-a selection must not emit or overwrite p-b
    expect(emit).not.toHaveBeenCalled();
    expect(service.getSelectedPrinterId()).toBe("p-b");
  });

  it("R3d-4: A -> B -> A ignores late first-A media/caps response so 12 mm is never overwritten by stale 24 mm", async () => {
    const pA: PrinterSummary = {
      id: "p-a",
      name: "设备 A",
      adapter: "brother_raster",
      model: "PT-P950NW",
      status: "ready",
      media_width_mm: 12,
    };
    const pB: PrinterSummary = {
      id: "p-b",
      name: "设备 B",
      adapter: "brother_raster",
      model: "PT-P950NW",
      status: "ready",
      media_width_mm: 18,
    };
    const makePtCaps = (widthMm: number) => ({
      adapter: "brother_raster",
      model: "PT-P950NW",
      native: true,
      color_capability: "monochrome_1bit",
      default_settings: { mode: "standard", margin_mm: 1 },
      loaded_media: { width_mm: widthMm, media_type: 1 },
      modes: [
        {
          id: "standard",
          label: "标准",
          head_dpi: 360,
          feed_dpi: 360,
          printable_height_points: Math.round((widthMm / 25.4) * 360),
          min_length_dots: 64,
          max_length_dots: 14000,
          tape_width_mm: widthMm,
          cross_min_margin_mm: 0,
        },
      ],
      fields: { margin_mm: { supported: true, min: 1, max: 127 } },
    });
    const mediaPendingA: Array<(v: unknown) => void> = [];
    const capsPendingA: Array<(v: unknown) => void> = [];
    const { service, emit, store } = makeDeviceService({
      printers: [pA, pB],
      apiImpl: async (path) => {
        if (path === "/api/printers/p-a/print-capabilities") {
          return new Promise((resolve) => {
            capsPendingA.push(resolve);
          });
        }
        if (path === "/api/printers/p-a/media") {
          return new Promise((resolve) => {
            mediaPendingA.push(resolve);
          });
        }
        if (path === "/api/printers/p-b/print-capabilities") {
          return makePtCaps(18);
        }
        if (path === "/api/printers/p-b/media") {
          return { source: "probe", recognized: true, width_mm: 18 };
        }
        return {};
      },
    });
    service.refreshPrinters();

    // 1. First select A (slow: will return 24 mm last)
    const firstA = service.selectPrinter("p-a");
    await new Promise((r) => setTimeout(r, 10));
    expect(mediaPendingA).toHaveLength(1);
    expect(capsPendingA).toHaveLength(1);

    // 2. Switch to B (resolves immediately)
    await service.selectPrinter("p-b");
    expect(service.getSelectedPrinterId()).toBe("p-b");

    // 3. Re-select A (second A resolves first with 12 mm)
    const secondA = service.selectPrinter("p-a");
    await new Promise((r) => setTimeout(r, 10));
    expect(mediaPendingA).toHaveLength(2);
    expect(capsPendingA).toHaveLength(2);

    capsPendingA[1]?.(makePtCaps(12));
    mediaPendingA[1]?.({ source: "probe", recognized: true, width_mm: 12 });
    const resSecondA = await secondA;
    expect(resSecondA.media?.width_mm).toBe(12);
    expect(service.getSelectedContext().media?.width_mm).toBe(12);
    expect(service.getSelectedContext().capabilities?.loaded_media).toMatchObject({ width_mm: 12 });
    const heightAfterSecondA = store.getState().document.canvas.height_mm;
    expect(heightAfterSecondA).toBeCloseTo(12, 1);

    // 4. Now late first-A response arrives with stale 24 mm -> MUST NOT overwrite cache, store, or emit
    emit.mockClear();
    capsPendingA[0]?.(makePtCaps(24));
    mediaPendingA[0]?.({ source: "probe", recognized: true, width_mm: 24 });
    const resFirstA = await firstA;

    expect(resFirstA.media).toBeNull();
    expect(resFirstA.printer).toBeNull();
    expect(service.getSelectedPrinterId()).toBe("p-a");
    expect(service.getSelectedContext().media?.width_mm).toBe(12);
    expect(service.getSelectedContext().capabilities?.loaded_media).toMatchObject({ width_mm: 12 });
    expect(store.getState().document.canvas.height_mm).toBeCloseTo(12, 1);
    expect(emit).not.toHaveBeenCalled();
  });

  it("R3d-4: overlapping printersSynced and clearCaches never let stale details overwrite newer media", async () => {
    const pA: PrinterSummary = {
      id: "p-a",
      name: "设备 A",
      adapter: "brother_raster",
      model: "PT-P950NW",
      status: "ready",
      media_width_mm: 12,
    };
    const makePtCaps = (widthMm: number) => ({
      adapter: "brother_raster",
      model: "PT-P950NW",
      native: true,
      color_capability: "monochrome_1bit",
      default_settings: { mode: "standard", margin_mm: 1 },
      loaded_media: { width_mm: widthMm, media_type: 1 },
      modes: [
        {
          id: "standard",
          label: "标准",
          head_dpi: 360,
          feed_dpi: 360,
          printable_height_points: Math.round((widthMm / 25.4) * 360),
          min_length_dots: 64,
          max_length_dots: 14000,
          tape_width_mm: widthMm,
          cross_min_margin_mm: 0,
        },
      ],
      fields: { margin_mm: { supported: true, min: 1, max: 127 } },
    });
    const mediaPendingA: Array<(v: unknown) => void> = [];
    const capsPendingA: Array<(v: unknown) => void> = [];
    const { service, store } = makeDeviceService({
      printers: [pA],
      apiImpl: async (path) => {
        if (path === "/api/printers/p-a/print-capabilities") {
          return new Promise((resolve) => {
            capsPendingA.push(resolve);
          });
        }
        if (path === "/api/printers/p-a/media") {
          return new Promise((resolve) => {
            mediaPendingA.push(resolve);
          });
        }
        return {};
      },
    });
    service.setInitialPrinter("p-a");

    // Two overlapping printersSynced calls: second finishes first (12 mm), first finishes last (24 mm)
    const sync1 = service.printersSynced();
    await new Promise((r) => setTimeout(r, 10));
    const sync2 = service.printersSynced();
    await new Promise((r) => setTimeout(r, 10));
    expect(mediaPendingA).toHaveLength(2);

    capsPendingA[1]?.(makePtCaps(12));
    mediaPendingA[1]?.({ source: "probe", recognized: true, width_mm: 12 });
    await sync2;
    expect(service.getSelectedContext().media?.width_mm).toBe(12);
    expect(store.getState().document.canvas.height_mm).toBeCloseTo(12, 1);

    capsPendingA[0]?.(makePtCaps(24));
    mediaPendingA[0]?.({ source: "probe", recognized: true, width_mm: 24 });
    await sync1;
    expect(service.getSelectedContext().media?.width_mm).toBe(12);
    expect(store.getState().document.canvas.height_mm).toBeCloseTo(12, 1);

    // clearCaches() invalidates any in-flight fetch started before the clear
    const inflight = service.fetchPrinterDetails("p-a", true);
    await new Promise((r) => setTimeout(r, 10));
    expect(mediaPendingA).toHaveLength(3);
    service.clearCaches();
    capsPendingA[2]?.(makePtCaps(36));
    mediaPendingA[2]?.({ source: "probe", recognized: true, width_mm: 36 });
    await inflight;
    expect(service.getSelectedContext().media).toBeNull();
  });

  it("R3d-4: confirmRollMediaKind ignores stale earlier response when confirmed twice rapidly", async () => {
    const pQl: PrinterSummary = {
      id: "p-ql",
      name: "QL-820NWB",
      adapter: "brother_ql",
      model: "QL-820NWB",
      status: "ready",
      roll_media_kind: "unknown",
    };
    const rollPending: Array<{ kind: string; resolve: (v: unknown) => void }> = [];
    const supplyEvents: Array<unknown> = [];
    const { service, toasts, eventBus } = makeDeviceService({
      printers: [pQl],
      apiImpl: async (path, init) => {
        const method = String(init?.method ?? "GET").toUpperCase();
        if (path === "/api/printers/p-ql/roll-kind" && method === "PUT") {
          const body = JSON.parse(String(init?.body ?? "{}")) as { roll_media_kind: string };
          return new Promise((resolve) => {
            rollPending.push({ kind: body.roll_media_kind, resolve });
          });
        }
        if (path === "/api/printers/p-ql/print-capabilities") {
          return { adapter: "brother_ql", model: "QL-820NWB", native: true, modes: [] };
        }
        if (path === "/api/printers/p-ql/media") {
          return { source: "probe", recognized: true, width_mm: 62 };
        }
        return {};
      },
    });
    eventBus.on("supply:changed", (payload) => supplyEvents.push(payload));
    service.setInitialPrinter("p-ql");

    const req1 = service.confirmRollMediaKind("p-ql", "dk_2251_bicolor");
    await new Promise((r) => setTimeout(r, 10));
    const req2 = service.confirmRollMediaKind("p-ql", "dk_2205_mono");
    await new Promise((r) => setTimeout(r, 10));
    expect(rollPending).toHaveLength(2);

    // Second request resolves first (mono)
    rollPending[1]?.resolve({ ...pQl, roll_media_kind: "dk_2205_mono" });
    await req2;
    expect(service.getPrinters()[0]?.roll_media_kind).toBe("dk_2205_mono");
    expect(toasts).toHaveLength(1);
    expect(supplyEvents).toHaveLength(1);

    // Late first request resolves second (bicolor) -> MUST NOT overwrite printer, emit, or toast
    rollPending[0]?.resolve({ ...pQl, roll_media_kind: "dk_2251_bicolor" });
    const res1 = await req1;
    expect(res1).toBeNull();
    expect(service.getPrinters()[0]?.roll_media_kind).toBe("dk_2205_mono");
    expect(toasts).toHaveLength(1);
    expect(supplyEvents).toHaveLength(1);
  });
});
