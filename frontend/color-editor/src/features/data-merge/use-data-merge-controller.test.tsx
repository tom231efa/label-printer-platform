// @vitest-environment happy-dom
import { act, cleanup, renderHook } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { createDefaultUnifiedDocument } from "../../model/index.ts";
import { createUnifiedEditorStore } from "../../store/index.ts";
import type {
  ActiveDatasetSnapshot,
  DataMergeHostApi,
  DatasetViewState,
  UnifiedDatasetData,
  UnifiedDatasetListItem,
  UnifiedDatasetRecord,
  UnifiedHostEventBus,
} from "./types.ts";
import { useDataMergeController } from "./use-data-merge-controller.ts";

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

function createMockHostApi(initialRecords: UnifiedDatasetRecord[] = []) {
  const store = new Map<string, UnifiedDatasetRecord>(initialRecords.map((r) => [r.id, r]));
  let seq = initialRecords.length;

  const api: DataMergeHostApi = {
    listDatasets: vi.fn(async (): Promise<UnifiedDatasetListItem[]> => {
      return [...store.values()].map((r) => ({
        id: r.id,
        name: r.name,
        summary: { columns: r.data.columns.length, rows: r.data.rows.length },
        revision: r.revision,
        updated_at: r.updated_at,
      }));
    }),
    getDataset: vi.fn(async (id: string): Promise<UnifiedDatasetRecord> => {
      const found = store.get(id);
      if (!found) throw new Error("not found");
      return structuredClone(found);
    }),
    createDataset: vi.fn(
      async (name: string, data: UnifiedDatasetData): Promise<UnifiedDatasetRecord> => {
        seq += 1;
        const rec: UnifiedDatasetRecord = {
          id: `ds-${seq}`,
          name,
          revision: 1,
          data: structuredClone(data),
          updated_at: 1700000000,
        };
        store.set(rec.id, rec);
        return structuredClone(rec);
      },
    ),
    updateDataset: vi.fn(
      async (
        id: string,
        name: string,
        data: UnifiedDatasetData,
        expectedRevision: number,
      ): Promise<UnifiedDatasetRecord> => {
        const rec: UnifiedDatasetRecord = {
          id,
          name,
          revision: expectedRevision + 1,
          data: structuredClone(data),
          updated_at: 1700000001,
        };
        store.set(id, rec);
        return structuredClone(rec);
      },
    ),
    deleteDataset: vi.fn(async (id: string, _revision: number) => {
      store.delete(id);
    }),
    importDataFile: vi.fn(async (req) => {
      const cols = req.sheet === "Sheet2" ? ["SKU", "Extra"] : ["SKU", "Name"];
      const rows =
        req.sheet === "Sheet2"
          ? [["S-2", "Bonus"]]
          : [
              ["A-1", "Alpha"],
              ["B-2", "Beta"],
            ];
      return {
        filename: req.filename,
        format: "xlsx",
        sheets: ["Sheet1", "Sheet2"],
        selected_sheet: req.sheet || "Sheet1",
        columns: cols,
        rows,
        warnings: [],
        total_rows: rows.length,
        formula_cells: 0,
        column_mappings: [],
        column_types: [],
        diagnostics: [],
      };
    }),
    exportDatasetXlsx: vi.fn(async (req) => ({
      xlsx_base64: "UEsDBA==",
      rows: req.rows.length,
      columns: req.columns.length,
    })),
    exportDatasetCsv: vi.fn(async (req) => ({
      csv_base64: "U0tVLE5hbWU=",
      rows: req.rows.length,
      columns: req.columns.length,
    })),
  };

  return api;
}

function createMockEventBus(): UnifiedHostEventBus & {
  emitExternalDataset: (
    dataset: ActiveDatasetSnapshot | null,
    view?: DatasetViewState | null,
  ) => void;
  emitExternalRename: (oldName: string, newName: string) => void;
} {
  type Handler = (payload: unknown) => void;
  const listeners = new Map<string, Set<Handler>>();
  let activeDataset: ActiveDatasetSnapshot | null = null;
  let datasetView: DatasetViewState | null = null;
  let previewRow = 0;

  const emit = (event: string, payload: unknown) => {
    for (const fn of listeners.get(event) ?? []) {
      fn(payload);
    }
  };

  const on: UnifiedHostEventBus["on"] = (event, handler) => {
    const set = listeners.get(event) ?? new Set<Handler>();
    set.add(handler as Handler);
    listeners.set(event, set);
    return () => {
      set.delete(handler as Handler);
    };
  };

  return {
    on,
    once(event, handler) {
      const off = on(event, (payload) => {
        off();
        handler(payload);
      });
      return off;
    },
    emit(event, payload) {
      emit(event, payload);
    },
    getPrinters: () => [],
    getSelectedPrinterId: () => null,
    getActiveDataset: () => activeDataset,
    getDatasetView: () => datasetView,
    getPreviewRow: () => previewRow,
    setPrinters: () => {},
    notifyPrintersSynced: () => {},
    selectPrinter: () => {},
    setActiveDataset(dataset, options) {
      activeDataset = dataset;
      if (options?.view !== undefined) datasetView = options.view;
      emit("dataset:changed", {
        dataset,
        view: options?.view,
        source: options?.source ?? "editor",
      });
    },
    setPreviewRow(rowIndex, source = "editor") {
      previewRow = rowIndex;
      emit("dataset:preview-row", { rowIndex, source });
    },
    notifyColumnRenamed(oldName, newName, options) {
      emit("dataset:column-renamed", {
        oldName,
        newName,
        datasetId: options?.datasetId ?? null,
        source: options?.source ?? "editor",
      });
    },
    clear() {
      listeners.clear();
    },
    emitExternalDataset(dataset, view) {
      activeDataset = dataset;
      if (view !== undefined) datasetView = view;
      emit("dataset:changed", { dataset, view, source: "data-page" });
    },
    emitExternalRename(oldName, newName) {
      emit("dataset:column-renamed", { oldName, newName, datasetId: null, source: "data-page" });
    },
  };
}

describe("useDataMergeController", () => {
  it("performs dataset CRUD, import/hot-reparse, and export solely via hostApi without network calls", async () => {
    const fetchSpy = vi.spyOn(globalThis, "fetch").mockImplementation(() => {
      throw new Error("direct fetch is forbidden in data-merge");
    });

    const hostApi = createMockHostApi();
    const downloads: Array<{ base64: string; mime: string; filename: string }> = [];
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "full_color" }),
    );

    const { result } = renderHook(() =>
      useDataMergeController({
        store,
        hostApi,
        onDownloadFile: (base64, mime, filename) => downloads.push({ base64, mime, filename }),
      }),
    );

    // Import XLSX via hostApi
    const file = new File(["dummy"], "products.xlsx", {
      type: "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
    });
    await act(async () => {
      const ok = await result.current.importFile(file, "replace");
      expect(ok).toBe(true);
    });
    expect(result.current.dataset?.name).toBe("products");
    expect(result.current.dataset?.data.rows).toHaveLength(2);
    expect(result.current.dirty).toBe(true);

    // Hot-reparse by switching sheet
    await act(async () => {
      await result.current.updateImportOptions({ sheet: "Sheet2" });
    });
    expect(result.current.dataset?.data.columns).toEqual(["SKU", "Extra"]);
    expect(hostApi.importDataFile).toHaveBeenCalledTimes(2);

    // Save (create) -> Save again (update) -> Save as copy
    await act(async () => {
      expect(await result.current.saveDataset(false)).toBe(true);
    });
    expect(result.current.dataset?.id).toBe("ds-1");
    expect(result.current.dataset?.revision).toBe(1);
    expect(result.current.dirty).toBe(false);

    act(() => {
      result.current.setDatasetName("products-v2");
    });
    await act(async () => {
      expect(await result.current.saveDataset(false)).toBe(true);
    });
    expect(result.current.dataset?.revision).toBe(2);

    await act(async () => {
      expect(await result.current.saveDataset(true)).toBe(true);
    });
    expect(result.current.dataset?.id).toBe("ds-2");

    // Export XLSX & Safe CSV
    await act(async () => {
      expect(await result.current.exportXlsx()).toBe(true);
      expect(await result.current.exportCsv(true)).toBe(true);
    });
    expect(downloads).toHaveLength(2);
    expect(downloads[0]?.filename).toBe("products-v2.xlsx");
    expect(downloads[1]?.filename).toBe("products-v2.csv");

    // Raw CSV requires confirmation before export
    let rawExportPromise: Promise<boolean> | null = null;
    act(() => {
      rawExportPromise = result.current.exportCsv(false);
    });
    expect(result.current.confirmState).not.toBeNull();
    await act(async () => {
      result.current.confirmState?.onConfirm();
      expect(await rawExportPromise).toBe(true);
    });
    expect(downloads).toHaveLength(3);

    expect(fetchSpy).not.toHaveBeenCalled();
  });

  it("syncs column rename to v3 canvas, eventBus, and supports undo/redo cleanly", async () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "monochrome" }),
    );
    const created = store.getState().createAndAddObject("text", { content: "Code={{SKU}}" });
    expect(created.ok).toBe(true);
    const txtId = created.ok ? created.value.id : "";
    const bus = createMockEventBus();
    const renamedEvents: Array<{ oldName: string; newName: string }> = [];
    bus.on("dataset:column-renamed", (p) =>
      renamedEvents.push({ oldName: p.oldName, newName: p.newName }),
    );

    const { result } = renderHook(() =>
      useDataMergeController({
        store,
        eventBus: bus,
        initialDataset: {
          id: "ds-9",
          revision: 1,
          name: "Demo",
          dirty: false,
          data: { columns: ["SKU", "Qty"], rows: [["A1", "5"]] },
        },
      }),
    );

    act(() => {
      result.current.renameColumn(0, "PartNo");
    });

    expect(result.current.dataset?.data.columns[0]).toBe("PartNo");
    expect(
      (store.getState().document.objects.find((o) => o.id === txtId) as { content: string })
        .content,
    ).toBe("Code={{PartNo}}");
    expect(renamedEvents.at(-1)).toEqual({ oldName: "SKU", newName: "PartNo" });

    // Undo restores both dataset column and v3 document binding
    act(() => {
      result.current.undoData();
    });
    expect(result.current.dataset?.data.columns[0]).toBe("SKU");
    expect(
      (store.getState().document.objects.find((o) => o.id === txtId) as { content: string })
        .content,
    ).toBe("Code={{SKU}}");

    // Redo reapplies rename
    act(() => {
      result.current.redoData();
    });
    expect(result.current.dataset?.data.columns[0]).toBe("PartNo");
    expect(
      (store.getState().document.objects.find((o) => o.id === txtId) as { content: string })
        .content,
    ).toBe("Code={{PartNo}}");
  });

  it("syncs inbound #data eventBus updates and round-trips draft snapshots", () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "bicolor_black_red" }),
    );
    const created = store.getState().createAndAddObject("text", { content: "{{Item}}" });
    expect(created.ok).toBe(true);
    const txtId = created.ok ? created.value.id : "";
    const bus = createMockEventBus();

    const { result } = renderHook(() =>
      useDataMergeController({
        store,
        eventBus: bus,
      }),
    );

    // Inbound dataset update from `#data`
    act(() => {
      bus.emitExternalDataset(
        {
          id: "ext-1",
          revision: 3,
          name: "FromDataPage",
          dirty: false,
          data: {
            columns: ["Item", "Qty"],
            rows: [
              ["Bolt", "12"],
              ["Nut", "24"],
            ],
          },
        },
        { query: "", filters: [], sorts: [], preview_row: 1 },
      );
    });
    expect(result.current.dataset?.name).toBe("FromDataPage");
    expect(result.current.previewRow).toBe(1);
    expect(result.current.canvasDataContext.row.Item).toBe("Nut");

    // Inbound column rename from `#data`
    act(() => {
      bus.emitExternalRename("Item", "Part");
    });
    expect(
      (store.getState().document.objects.find((o) => o.id === txtId) as { content: string })
        .content,
    ).toBe("{{Part}}");

    // Draft snapshot export & restore
    const snap = result.current.getDraftSnapshot();
    expect(snap.dataset?.name).toBe("FromDataPage");
    expect(snap.preview_row).toBe(1);

    act(() => {
      result.current.restoreDraftSnapshot(null);
    });
    expect(result.current.dataset).toBeNull();

    act(() => {
      result.current.restoreDraftSnapshot(snap);
    });
    expect(result.current.dataset?.name).toBe("FromDataPage");
    expect(result.current.previewRow).toBe(1);
  });

  it("Stage 8: hydrating a #data dataset onto a blank canvas leaves the document pristine without editor echo", () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "monochrome" }),
    );
    const initialDocJson = JSON.stringify(store.getState().document);
    const initialRevision = store.getState().revision;
    const bus = createMockEventBus();
    const editorEmissions: string[] = [];
    bus.on("dataset:changed", (payload) => {
      if (payload.source === "editor") editorEmissions.push(payload.dataset?.name ?? "");
    });

    // Simulate #data importing a dataset BEFORE switching to #editor
    bus.emitExternalDataset(
      {
        id: "ds-stage8",
        revision: 1,
        name: "导入清单",
        dirty: false,
        data: { columns: ["名称", "编号"], rows: [["接头", "A01"]] },
      },
      { query: "", filters: [], sorts: [], preview_row: 0 },
    );

    const { result } = renderHook(() =>
      useDataMergeController({
        store,
        eventBus: bus,
      }),
    );

    expect(result.current.dataset?.name).toBe("导入清单");
    expect(store.getState().document.objects).toHaveLength(0);
    expect(store.getState().past).toHaveLength(0);
    expect(store.getState().revision).toBe(initialRevision);
    expect(JSON.stringify(store.getState().document)).toBe(initialDocJson);
    expect(editorEmissions).toHaveLength(0);
  });
});
