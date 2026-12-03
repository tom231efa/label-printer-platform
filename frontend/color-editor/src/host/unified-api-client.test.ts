import { afterEach, describe, expect, it, vi } from "vitest";
import { createDefaultUnifiedDocument } from "../model/index.ts";
import type { HostHttpError, PrinterSummary } from "./bridge.ts";
import {
  createStaticAssetTextFetcher,
  createUnifiedAssetLoaders,
  createUnifiedHostApiClient,
  normalizeStaticAssetPath,
  resolveStaticAssetBasePath,
} from "./unified-api-client.ts";
import { createUnifiedHostEventBus, type UnifiedEditorHostBridge } from "./unified-host-types.ts";

const VALID_ASSET_ID = `sha256_${"a".repeat(64)}`;
const DRAFT_UUID = "11111111-2222-4333-8444-555555555555";

function makeHttpError(message: string, http: number): HostHttpError {
  const err = new Error(message) as HostHttpError;
  err.http = http;
  err.status = http;
  return err;
}

function createMockBridge(overrides: Partial<UnifiedEditorHostBridge> = {}) {
  const api = vi
    .fn<(path: string, options?: RequestInit) => Promise<unknown>>()
    .mockResolvedValue({});
  const apiBinary = vi
    .fn<UnifiedEditorHostBridge["apiBinary"]>()
    .mockResolvedValue(new Blob([new Uint8Array([1, 2, 3])], { type: "image/png" }));
  const bridge: UnifiedEditorHostBridge = {
    api: ((path: string, options?: RequestInit) =>
      api(path, options)) as UnifiedEditorHostBridge["api"],
    apiBinary,
    getPrinters: () => [],
    getDefaultStrategy: () => "balanced",
    toast: vi.fn(),
    onSubmitted: vi.fn(),
    syncPrinters: vi.fn().mockResolvedValue(undefined),
    navigateTo: vi.fn(),
    ...overrides,
  };
  return { bridge, api, apiBinary };
}

afterEach(() => {
  vi.restoreAllMocks();
});

describe("UnifiedHostApiClient — templates, drafts, and assets", () => {
  it("reads templates with ?editor_kind=all by default and writes with editor_kind=unified", async () => {
    const { bridge, api } = createMockBridge();
    const client = createUnifiedHostApiClient(bridge);
    const doc = createDefaultUnifiedDocument({ colorMode: "monochrome" });

    api.mockResolvedValueOnce([]);
    await client.listTemplates();
    expect(api).toHaveBeenLastCalledWith("/api/templates?editor_kind=all", undefined);

    api.mockResolvedValueOnce([]);
    await client.listTemplates("mono");
    expect(api).toHaveBeenLastCalledWith("/api/templates?editor_kind=mono", undefined);

    api.mockResolvedValueOnce({
      id: "tpl-1",
      name: "Old",
      document: doc,
      revision: 1,
      updated_at: 1,
    });
    await client.getTemplate("tpl-1");
    expect(api).toHaveBeenLastCalledWith("/api/templates/tpl-1?editor_kind=all", undefined);

    api.mockResolvedValueOnce({
      id: "tpl-2",
      name: "New",
      document: doc,
      revision: 1,
      updated_at: 2,
    });
    await client.createTemplate("New", doc);
    expect(api).toHaveBeenLastCalledWith("/api/templates?editor_kind=unified", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ name: "New", document: doc, editor_kind: "unified" }),
    });

    // Atomic in-place upgrade of legacy template uses PUT /api/templates/{id}?editor_kind=unified
    api.mockResolvedValueOnce({
      id: "tpl-1",
      name: "Upgraded",
      document: doc,
      revision: 2,
      updated_at: 3,
    });
    await client.updateTemplate("tpl-1", "Upgraded", doc, 1);
    expect(api).toHaveBeenLastCalledWith("/api/templates/tpl-1?editor_kind=unified", {
      method: "PUT",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({
        name: "Upgraded",
        document: doc,
        revision: 1,
        editor_kind: "unified",
      }),
    });

    api.mockResolvedValueOnce(null);
    await client.deleteTemplate("tpl-1", 2, "mono");
    expect(api).toHaveBeenLastCalledWith("/api/templates/tpl-1?revision=2&editor_kind=mono", {
      method: "DELETE",
    });

    await expect(
      client.deleteTemplate("tpl-1", 2, "all" as unknown as "unified"),
    ).rejects.toThrow();
  });

  it("reads drafts with ?editor_kind=all, saves unified drafts, and validates UUID/editor_kind", async () => {
    const { bridge, api } = createMockBridge();
    const client = createUnifiedHostApiClient(bridge);
    const doc = createDefaultUnifiedDocument();

    api.mockResolvedValueOnce([]);
    await client.listDrafts();
    expect(api).toHaveBeenLastCalledWith("/api/drafts?editor_kind=all", undefined);

    api.mockResolvedValueOnce({
      id: DRAFT_UUID,
      name: "D",
      snapshot: { document: doc },
      revision: 1,
      updated_at: 1,
    });
    await client.getDraft(DRAFT_UUID);
    expect(api).toHaveBeenLastCalledWith(`/api/drafts/${DRAFT_UUID}?editor_kind=all`, undefined);

    api.mockResolvedValueOnce({
      id: DRAFT_UUID,
      name: "D",
      snapshot: { document: doc },
      revision: 2,
      updated_at: 2,
    });
    await client.saveDraft(DRAFT_UUID, { name: "D", snapshot: { document: doc }, revision: 1 });
    expect(api).toHaveBeenLastCalledWith(`/api/drafts/${DRAFT_UUID}?editor_kind=unified`, {
      method: "PUT",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({
        name: "D",
        snapshot: { document: doc },
        revision: 1,
        editor_kind: "unified",
      }),
    });

    api.mockResolvedValueOnce(null);
    await client.deleteDraft(DRAFT_UUID, 2, "color");
    expect(api).toHaveBeenLastCalledWith(`/api/drafts/${DRAFT_UUID}?revision=2&editor_kind=color`, {
      method: "DELETE",
    });

    await expect(client.getDraft("not-a-uuid")).rejects.toThrow();
    await expect(
      client.deleteDraft(DRAFT_UUID, 2, "all" as unknown as "unified"),
    ).rejects.toThrow();
  });

  it("validates asset uploads, downloads, deletes, and fires onUnauthorized on 401", async () => {
    const onUnauthorized = vi.fn();
    const { bridge, api, apiBinary } = createMockBridge();
    const client = createUnifiedHostApiClient(bridge, { onUnauthorized });

    await expect(client.uploadAsset(new Blob([], { type: "image/png" }))).rejects.toThrow();
    await expect(client.fetchAssetBlob("bad-id")).rejects.toThrow();
    await expect(client.deleteAsset("bad-id")).rejects.toThrow();

    const png = new Blob([new Uint8Array([0x89, 0x50, 0x4e, 0x47])], { type: "image/png" });
    api.mockResolvedValueOnce({
      asset_id: VALID_ASSET_ID,
      mime_type: "image/png",
      width: 64,
      height: 32,
      byte_len: 4,
      deduplicated: false,
    });
    const uploaded = await client.uploadAsset(png);
    expect(uploaded.asset_id).toBe(VALID_ASSET_ID);
    expect(api).toHaveBeenLastCalledWith("/api/editor/assets", {
      method: "POST",
      headers: { "Content-Type": "image/png" },
      body: png,
    });

    await client.fetchAssetBlob(VALID_ASSET_ID);
    expect(apiBinary).toHaveBeenLastCalledWith(`/api/editor/assets/${VALID_ASSET_ID}`, undefined);

    api.mockRejectedValueOnce(makeHttpError("unauthorized", 401));
    await expect(client.deleteAsset(VALID_ASSET_ID)).rejects.toThrow("unauthorized");
    expect(onUnauthorized).toHaveBeenCalledTimes(1);
  });
});

describe("UnifiedHostApiClient — barcodes, label types, datasets, imaging, PDF, print, and fonts", () => {
  it("caches static API catalogs and clears/retries cleanly", async () => {
    const { bridge, api } = createMockBridge();
    const client = createUnifiedHostApiClient(bridge);

    api.mockResolvedValueOnce({ items: [{ id: "code128" }], unsupported_official: [] });
    const c1 = await client.getBarcodeCatalog();
    const c2 = await client.getBarcodeCatalog();
    expect(c1).toBe(c2);
    expect(api).toHaveBeenCalledTimes(1);
    expect(api).toHaveBeenCalledWith("/api/barcodes", undefined);

    api.mockRejectedValueOnce(new Error("transient"));
    await expect(client.getLabelTypeCatalog()).rejects.toThrow("transient");
    api.mockResolvedValueOnce({ items: [{ id: "tape-12" }] });
    const lt = await client.getLabelTypeCatalog();
    expect(lt.items).toHaveLength(1);

    api.mockResolvedValueOnce({ brother: {} });
    await client.getSupplyCatalog();
    await client.getSupplyCatalog();
    expect(api).toHaveBeenCalledTimes(4);

    client.clearCatalogCaches();
    api.mockResolvedValueOnce({ items: [], unsupported_official: [] });
    await client.getBarcodeCatalog();
    expect(api).toHaveBeenCalledTimes(5);
  });

  it("calls barcode, media, dataset, import/export, imaging, PDF, print, and recovery routes", async () => {
    const { bridge, api } = createMockBridge();
    const client = createUnifiedHostApiClient(bridge);

    await client.generateBarcode({ symbology: "code128", text: "ABC-123", scale: 2 });
    expect(api).toHaveBeenLastCalledWith("/api/barcodes", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ symbology: "code128", text: "ABC-123", scale: 2 }),
    });

    await client.decodeBarcode("AQID");
    expect(api).toHaveBeenLastCalledWith("/api/barcodes/decode", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ payload_base64: "AQID" }),
    });

    await client.getPrinterMedia("p-1");
    expect(api).toHaveBeenLastCalledWith("/api/printers/p-1/media", undefined);

    const dsData = { columns: ["名称"], rows: [["设备 A"]] };
    await client.listDatasets();
    expect(api).toHaveBeenLastCalledWith("/api/datasets", undefined);
    await client.getDataset("ds-1");
    expect(api).toHaveBeenLastCalledWith("/api/datasets/ds-1", undefined);
    await client.createDataset("清单", dsData);
    expect(api).toHaveBeenLastCalledWith("/api/datasets", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ name: "清单", data: dsData }),
    });
    await client.updateDataset("ds-1", "清单", dsData, 3);
    expect(api).toHaveBeenLastCalledWith("/api/datasets/ds-1", {
      method: "PUT",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ name: "清单", data: dsData, revision: 3 }),
    });
    await client.deleteDataset("ds-1", 3);
    expect(api).toHaveBeenLastCalledWith("/api/datasets/ds-1?revision=3", { method: "DELETE" });

    await client.importDataFile({ filename: "list.csv", payload_base64: "QQ==" });
    expect(api).toHaveBeenLastCalledWith(
      "/api/data/import",
      expect.objectContaining({ method: "POST" }),
    );
    await client.exportDatasetXlsx(dsData);
    expect(api).toHaveBeenLastCalledWith(
      "/api/data/export-xlsx",
      expect.objectContaining({ method: "POST" }),
    );
    await client.exportDatasetCsv({ ...dsData, safe: true });
    expect(api).toHaveBeenLastCalledWith(
      "/api/data/export-csv",
      expect.objectContaining({ method: "POST" }),
    );

    await client.identifyLabelFile({ filename: "a.lbx", payload_base64: "QQ==" });
    expect(api).toHaveBeenLastCalledWith(
      "/api/labels/identify",
      expect.objectContaining({ method: "POST" }),
    );
    await client.convertMonochromeImage({ payload_base64: "QQ==" });
    expect(api).toHaveBeenLastCalledWith(
      "/api/images/monochrome",
      expect.objectContaining({ method: "POST" }),
    );

    await client.exportPdf({
      pages: [{ png_base64: "QQ==", width_mm: 50, height_mm: 24 }],
      title: "Mono",
      color_mode: "monochrome",
    });
    expect(api).toHaveBeenLastCalledWith("/api/export/pdf", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({
        pages: [{ png_base64: "QQ==", width_mm: 50, height_mm: 24 }],
        title: "Mono",
        color_mode: "monochrome",
      }),
    });

    await client.exportPdf({
      pages: [{ png_base64: "QQ==", width_mm: 52.32, height_mm: 52.32 }],
      title: "CD",
      color_mode: "monochrome",
      label_shape: { kind: "round", center_hole: { diameter_mm: 22 } },
      orientation: "landscape",
      upright_bitmap: false,
      clip_to_shape: true,
      draw_outline: true,
    });
    expect(api).toHaveBeenLastCalledWith("/api/export/pdf", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({
        pages: [{ png_base64: "QQ==", width_mm: 52.32, height_mm: 52.32 }],
        title: "CD",
        color_mode: "monochrome",
        label_shape: { kind: "round", center_hole: { diameter_mm: 22 } },
        orientation: "landscape",
        upright_bitmap: false,
        clip_to_shape: true,
        draw_outline: true,
      }),
    });

    await client.proposePrintConfiguration("p-1", { source: "editor", settings: null });
    expect(api).toHaveBeenLastCalledWith(
      "/api/printers/p-1/print-configuration",
      expect.objectContaining({ method: "POST" }),
    );
    await client.matchDesign({
      length_mm: 50,
      height_mm: 50,
      label_shape: { kind: "round", center_hole: { diameter_mm: 22 } },
      media_shape: "round",
      color_mode: "monochrome",
      require_rfid: false,
    });
    expect(api).toHaveBeenLastCalledWith("/api/print/match-design", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({
        length_mm: 50,
        height_mm: 50,
        label_shape: { kind: "round", center_hole: { diameter_mm: 22 } },
        media_shape: "round",
        color_mode: "monochrome",
        require_rfid: false,
      }),
    });
    await client.previewPrint({
      printer_id: "p-1",
      pages_base64: ["QQ=="],
      copies: 2,
      settings: { mode: "standard" },
      candidate_printer_ids: ["p-2"],
      priority: 50,
      scheduling_strategy: "width_and_color",
      split: true,
      group_rejections: { "p-3": "耗材宽度不符" },
      tiled: false,
    });
    expect(api).toHaveBeenLastCalledWith("/api/print/preview", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({
        printer_id: "p-1",
        pages_base64: ["QQ=="],
        copies: 2,
        settings: { mode: "standard" },
        candidate_printer_ids: ["p-2"],
        priority: 50,
        scheduling_strategy: "width_and_color",
        split: true,
        group_rejections: { "p-3": "耗材宽度不符" },
        tiled: false,
      }),
    });
    await client.submitBatchJobs({ batch_id: "batch_0001", jobs: [] });
    expect(api).toHaveBeenLastCalledWith(
      "/api/jobs/batch",
      expect.objectContaining({ method: "POST" }),
    );
    await client.getJobRecoveryOptions("job-9");
    expect(api).toHaveBeenLastCalledWith("/api/jobs/job-9/recovery", undefined);
    await client.recoverJob("job-9", {
      action: "retry",
      resume_from_page: 2,
      confirmed_pages: 1,
      idempotency_key: "rec-key-12345678",
    });
    expect(api).toHaveBeenLastCalledWith("/api/jobs/job-9/recover", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({
        action: "retry",
        resume_from_page: 2,
        confirmed_pages: 1,
        idempotency_key: "rec-key-12345678",
      }),
    });
    await client.resolveJob("job-9", { outcome: "completed", note: "已人工核实完成" });
    expect(api).toHaveBeenLastCalledWith("/api/jobs/job-9/resolve", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ outcome: "completed", note: "已人工核实完成" }),
    });
  });

  it("exposes client-side font catalog and Local Font Access without hitting nonexistent HTTP routes", async () => {
    const { bridge, api } = createMockBridge({
      getCustomFonts: () => [
        { family: "Brand Sans", label: "品牌黑体", category: "custom", source: "custom" },
      ],
    });
    const client = createUnifiedHostApiClient(bridge);
    const catalog = client.getFontCatalog();
    expect(catalog.presets.length).toBeGreaterThan(0);
    expect(catalog.custom).toEqual([
      { family: "Brand Sans", label: "品牌黑体", category: "custom", source: "custom" },
    ]);
    expect(api).not.toHaveBeenCalled();

    const win = globalThis.window as unknown as {
      queryLocalFonts?: () => Promise<Array<{ family: string }>>;
      isSecureContext?: boolean;
    };
    const origQuery = win?.queryLocalFonts;
    const origSecure = win?.isSecureContext;
    if (win) {
      win.isSecureContext = true;
      win.queryLocalFonts = vi
        .fn()
        .mockResolvedValue([
          { family: "DejaVu Sans" },
          { family: "DejaVu Sans" },
          { family: "Custom Mono" },
        ]);
      try {
        const localFonts = await client.queryLocalSystemFonts();
        expect(localFonts.map((f) => f.family)).toEqual(["Custom Mono", "DejaVu Sans"]);
        expect(localFonts.every((f) => f.source === "local")).toBe(true);
      } finally {
        win.queryLocalFonts = origQuery;
        win.isSecureContext = origSecure;
      }
    }
  });
});

describe("StaticAssetTextFetcher & UnifiedAssetLoaders", () => {
  it("resolves versioned and unversioned backend static paths and rejects traversal", () => {
    expect(
      resolveStaticAssetBasePath(
        undefined,
        "http://192.0.2.10:8080/assets/0123456789abcdef/color-editor/entry.js",
      ),
    ).toBe("/assets/0123456789abcdef");
    expect(
      resolveStaticAssetBasePath(undefined, "http://192.0.2.10:8080/color-editor/entry.js"),
    ).toBe("");
    expect(resolveStaticAssetBasePath("/assets/abc12345/")).toBe("/assets/abc12345");
    expect(resolveStaticAssetBasePath("/")).toBe("");

    expect(normalizeStaticAssetPath("templates-asset.json")).toBe("/templates-asset.json");
    expect(normalizeStaticAssetPath("/assets/v123/symbols-electric.json")).toBe(
      "/assets/v123/symbols-electric.json",
    );
    for (const bad of [
      "",
      "../secret.json",
      "/assets/v1/../index.html",
      "https://192.0.2.20/templates-asset.json",
      "/templates-asset.js",
      "/templates-asset.json?x=1",
    ]) {
      expect(() => normalizeStaticAssetPath(bad)).toThrow();
    }
  });

  it("loads monochrome template packs and symbol packs via injected StaticAssetTextFetcher", async () => {
    const fetchMock = vi.fn(async (url: string) => {
      if (url === "/assets/deadbeef12345678/templates-asset.json") {
        return new Response(
          JSON.stringify({
            category: "asset",
            templates: [
              {
                id: "asset-tag-24",
                name: "固定资产标签",
                category: "asset",
                tape_mm: 24,
                keywords: ["资产"],
                document: {
                  schema_version: 1,
                  type_id: "tape-24",
                  width_mm: 76,
                  height_mm: 18,
                  orientation: "landscape",
                  objects: [
                    {
                      id: "o1",
                      type: "text",
                      x_mm: 4,
                      y_mm: 4,
                      width_mm: 20,
                      height_mm: 8,
                      text: "资产",
                    },
                  ],
                },
              },
            ],
          }),
          { status: 200 },
        );
      }
      if (url === "/assets/deadbeef12345678/symbols-electric.json") {
        return new Response(
          JSON.stringify({
            category: "electric",
            name: "电工安全",
            symbols: [
              { id: "high-voltage", name: "高压", zh: ["高压"], en: ["hv"], d: "c 24 24 10" },
            ],
          }),
          { status: 200 },
        );
      }
      return new Response("not found", { status: 404 });
    });

    const loaders = createUnifiedAssetLoaders({
      moduleUrl: "http://198.51.100.5/assets/deadbeef12345678/color-editor/entry.js",
      fetchImpl: fetchMock,
    });
    expect(loaders.basePath).toBe("/assets/deadbeef12345678");

    const doc = await loaders.templateLoader.loadDocument("asset-tag-24");
    expect(doc.schema_version).toBe(3);
    expect(doc.color_mode).toBe("monochrome");

    const pack = await loaders.symbolLoader.loadPack("electric");
    expect(pack.symbols[0]?.id).toBe("high-voltage");

    expect(fetchMock).toHaveBeenCalledWith(
      "/assets/deadbeef12345678/templates-asset.json",
      expect.objectContaining({ method: "GET", credentials: "same-origin", redirect: "error" }),
    );
    expect(fetchMock).toHaveBeenCalledWith(
      "/assets/deadbeef12345678/symbols-electric.json",
      expect.objectContaining({ method: "GET", credentials: "same-origin", redirect: "error" }),
    );
  });

  it("propagates HTTP status errors and prefers bridge.fetchStaticText when provided", async () => {
    const fetchStaticText = vi.fn().mockResolvedValue('{"ok":true}');
    const { bridge } = createMockBridge({ fetchStaticText });
    const fetcher = createStaticAssetTextFetcher({ bridge });
    await expect(fetcher("symbols-marks.json")).resolves.toBe('{"ok":true}');
    expect(fetchStaticText).toHaveBeenCalledWith("/symbols-marks.json");

    const onUnauthorized = vi.fn();
    const failFetcher = createStaticAssetTextFetcher({
      onUnauthorized,
      fetchImpl: vi.fn().mockResolvedValue(new Response("expired", { status: 401 })),
    });
    await expect(failFetcher("/templates-home.json")).rejects.toMatchObject({ http: 401 });
    expect(onUnauthorized).toHaveBeenCalledTimes(1);
  });
});

describe("UnifiedHostEventBus", () => {
  it("synchronizes printers, supplies, active dataset, preview row, and isolates listener errors", () => {
    const onListenerError = vi.fn();
    const printerA: PrinterSummary = { id: "p-a", name: "Brother PT", endpoint: "192.0.2.50" };
    const printerB: PrinterSummary = { id: "p-b", name: "Brother VC", endpoint: "192.0.2.51" };
    const bus = createUnifiedHostEventBus({
      initialPrinters: [printerA],
      initialSelectedPrinterId: "p-a",
      onListenerError,
    });

    const events: string[] = [];
    const offSelect = bus.on("printer:selected", (p) => {
      events.push(`select:${p.printerId}:${p.source}`);
    });
    bus.once("supply:changed", (s) => {
      events.push(`supply:${s.printerId}:${String(s.rollMediaKind)}`);
    });
    bus.on("dataset:changed", () => {
      throw new Error("boom");
    });
    bus.on("dataset:changed", (d) => {
      events.push(`dataset:${d.dataset?.name ?? "null"}:${d.source}`);
    });
    bus.on("dataset:column-renamed", (r) => {
      events.push(`rename:${r.oldName}->${r.newName}`);
    });

    bus.setPrinters([printerA, printerB], "shell");
    expect(bus.getPrinters()).toHaveLength(2);
    bus.selectPrinter("p-b", "shell");
    expect(bus.getSelectedPrinterId()).toBe("p-b");

    bus.emit("supply:changed", {
      printerId: "p-b",
      media: { source: "status", recognized: true, width_mm: 62 },
      rollMediaKind: "dk_2251_bicolor",
      source: "shell",
    });
    // `once` listener must not fire twice.
    bus.emit("supply:changed", {
      printerId: "p-b",
      media: null,
      source: "shell",
    });

    bus.setActiveDataset(
      {
        id: "ds-1",
        revision: 1,
        name: "资产表",
        data: { columns: ["编号"], rows: [["A1"], ["A2"], ["A3"]] },
      },
      { view: { query: "A" }, source: "data-view" },
    );
    bus.setPreviewRow(2, "data-view");
    expect(bus.getPreviewRow()).toBe(2);

    // Shrinking dataset clamps previewRow to last valid index.
    bus.setActiveDataset(
      { id: "ds-1", revision: 2, name: "资产表", data: { columns: ["编号"], rows: [["A1"]] } },
      { source: "data-view" },
    );
    expect(bus.getPreviewRow()).toBe(0);

    bus.notifyColumnRenamed("编号", "资产编号", { datasetId: "ds-1", source: "data-view" });
    offSelect();
    bus.selectPrinter("p-a", "editor");

    expect(onListenerError).toHaveBeenCalledTimes(2);
    expect(events).toEqual([
      "select:p-b:shell",
      "supply:p-b:dk_2251_bicolor",
      "dataset:资产表:data-view",
      "dataset:资产表:data-view",
      "rename:编号->资产编号",
    ]);

    bus.clear();
    bus.setPreviewRow(5, "editor");
    expect(bus.getPreviewRow()).toBe(5);
  });

  it("supports platform font library API methods and fonts:loaded bus event", async () => {
    const { bridge, api, apiBinary } = createMockBridge();
    const client = createUnifiedHostApiClient(bridge);
    const fontId = `sha256_${"b".repeat(64)}`;
    const fontMeta = {
      id: fontId,
      family: "Brand Sans",
      file_name: "brand.ttf",
      format: "ttf" as const,
      mime_type: "font/ttf",
      byte_len: 128,
      created_at: 1,
      updated_at: 1,
    };

    api.mockResolvedValueOnce({
      fonts: [fontMeta],
      quota: { used_count: 1, max_count: 200, used_bytes: 128, max_bytes: 1024 * 1024 * 1024 },
    });
    const list = await client.listPlatformFonts();
    expect(api).toHaveBeenLastCalledWith("/api/editor/fonts", undefined);
    expect(list.fonts).toHaveLength(1);

    const sampleBytes = new Uint8Array([0x00, 0x01, 0x00, 0x00, 1, 2, 3, 4]);
    api.mockResolvedValueOnce({ font: fontMeta, deduplicated: false });
    const uploaded = await client.uploadPlatformFont(sampleBytes, {
      fileName: "brand.ttf",
      family: "Brand Sans",
    });
    expect(uploaded.font.id).toBe(fontId);
    expect(api).toHaveBeenLastCalledWith(
      "/api/editor/fonts?file_name=brand.ttf&family=Brand+Sans",
      expect.objectContaining({
        method: "POST",
        headers: { "Content-Type": "application/octet-stream" },
      }),
    );

    apiBinary.mockResolvedValueOnce(new Blob([sampleBytes], { type: "font/ttf" }));
    const fetched = await client.fetchPlatformFontBytes(fontId);
    expect(apiBinary).toHaveBeenLastCalledWith(`/api/editor/fonts/${fontId}`, undefined);
    expect(new Uint8Array(fetched)).toEqual(sampleBytes);

    api.mockResolvedValueOnce({ ...fontMeta, family: "新字体" });
    const renamed = await client.renamePlatformFont(fontId, "新字体");
    expect(renamed.family).toBe("新字体");
    expect(api).toHaveBeenLastCalledWith(`/api/editor/fonts/${fontId}`, {
      method: "PUT",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ family: "新字体" }),
    });

    api.mockResolvedValueOnce(null);
    await client.deletePlatformFont(fontId);
    expect(api).toHaveBeenLastCalledWith(`/api/editor/fonts/${fontId}`, { method: "DELETE" });

    await expect(client.fetchPlatformFontBytes("invalid-id")).rejects.toThrow();
    await expect(client.uploadPlatformFont(new Uint8Array(0))).rejects.toThrow();

    const loadedEvents: (readonly string[])[] = [];
    const bus = createUnifiedHostEventBus();
    bus.on("fonts:loaded", (payload) => {
      loadedEvents.push(payload.families);
    });
    bus.emit("fonts:loaded", { families: ["Brand Sans"], source: "editor" });
    expect(loadedEvents).toEqual([["Brand Sans"]]);
  });
});
