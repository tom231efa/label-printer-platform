// @vitest-environment happy-dom
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { resolveUnifiedPrintPlan } from "../canvas/export/unified-geometry.ts";
import { projectUnifiedDocumentToMono } from "../canvas/mono-bridge/index.ts";
import {
  type ActiveDatasetSnapshot,
  type DataMergeController,
  type DataMergeHostApi,
  type EvaluatedDataView,
  getDefaultSequenceSpec,
  useDataMergeController,
} from "../features/data-merge/index.ts";
import { useUnifiedShortcuts } from "../features/ribbon/index.ts";
import { TopActionBar } from "../features/shell/index.ts";
import {
  createDefaultUnifiedDocument,
  type UnifiedColorMode,
  type UnifiedDocument,
  type UnifiedOrientation,
} from "../model/index.ts";
import { editorModel, type MonoDataView, type MonoSequence } from "../shared-mono/index.ts";
import { createUnifiedEditorStore, type UnifiedEditorStoreApi } from "../store/index.ts";

afterEach(() => {
  cleanup();
});

type UndoRedoEntry = "topbar" | "shortcut" | "databar";

function makeGridDataset(
  rowCount: number,
  colCount: number,
  firstCell = "X-01",
): ActiveDatasetSnapshot {
  const columns = Array.from({ length: colCount }, (_, i) => `列${String(i + 1)}`);
  const blankTail = Array<string>(Math.max(0, colCount - 1)).fill("");
  const rows = Array.from({ length: rowCount }, (_, r) => [r === 0 ? firstCell : "", ...blankTail]);
  const marked = Array<boolean>(rowCount).fill(false);
  return {
    id: null,
    revision: null,
    name: `大表-${String(rowCount)}x${String(colCount)}`,
    dirty: false,
    data: { columns, rows, marked },
  };
}

function evaluatePrintPreviewValidity(
  doc: UnifiedDocument,
  dataView: EvaluatedDataView,
  hasDataset: boolean,
): { readonly previewPages: number; readonly error: string | null } {
  const plan = resolveUnifiedPrintPlan(doc, {
    dataView: hasDataset ? (dataView as unknown as MonoDataView) : null,
    rangeOptions: {
      range_mode: "current",
      preview_row: 0,
      copies: 1,
    },
  });
  if (hasDataset && plan.uniqueEntries.length === 0) {
    return { previewPages: 0, error: "无可见数据行" };
  }
  const seq = doc.sequence.enabled ? (doc.sequence as unknown as MonoSequence) : null;
  const monoDoc = projectUnifiedDocumentToMono(doc);
  for (const entry of plan.uniqueEntries) {
    const warnings = editorModel.documentWarnings(monoDoc, entry.row, seq, entry.serialIndex, {});
    const blocking = warnings.filter(
      (w) =>
        !w.includes("超出纸面") &&
        !w.includes("超出边距") &&
        (w.includes("未绑定") ||
          w.includes("没有可见") ||
          w.includes("冲突") ||
          w.includes("偏移字段")),
    );
    if (blocking.length > 0) {
      return {
        previewPages: 0,
        error: `第 ${String(entry.displayRowNumber)} 行：${blocking.join("；")}`,
      };
    }
  }
  return { previewPages: plan.totalOutputPages, error: null };
}

function getFirstTextContent(store: UnifiedEditorStoreApi): string {
  const txt = store.getState().document.objects.find((o) => o.type === "text");
  return txt && txt.type === "text" ? txt.content : "";
}

function makeImportHostApi(
  columns: readonly string[],
  rows: readonly (readonly string[])[],
): DataMergeHostApi {
  return {
    listDatasets: vi.fn(async () => []),
    getDataset: vi.fn(async () => {
      throw new Error("unused");
    }),
    createDataset: vi.fn(async () => {
      throw new Error("unused");
    }),
    updateDataset: vi.fn(async () => {
      throw new Error("unused");
    }),
    deleteDataset: vi.fn(async () => {}),
    importDataFile: vi.fn(async (req) => ({
      filename: req.filename,
      format: "csv",
      columns,
      rows,
      sheets: [],
      selected_sheet: "",
      total_rows: rows.length,
      formula_cells: 0,
      warnings: [],
      column_mappings: [],
      column_types: [],
      diagnostics: [],
    })),
    exportDatasetXlsx: vi.fn(async () => ({ xlsx_base64: "", rows: 0, columns: 0 })),
    exportDatasetCsv: vi.fn(async () => ({ csv_base64: "", rows: 0, columns: 0 })),
  };
}

function LargeHistoryHarness({
  store,
  hostApi,
  initialDataset,
  onController,
}: {
  readonly store: UnifiedEditorStoreApi;
  readonly hostApi: DataMergeHostApi | null;
  readonly initialDataset: ActiveDatasetSnapshot | null;
  readonly onController: (ctrl: DataMergeController) => void;
}) {
  useUnifiedShortcuts({ store, enabled: true });
  const controller = useDataMergeController({
    store,
    hostApi,
    initialDataset,
    defaultDataBarOpen: false,
  });
  onController(controller);
  return (
    <div>
      <TopActionBar store={store} />
      <button
        type="button"
        data-testid="databar-undo-btn"
        disabled={!controller.canUndoData}
        onClick={controller.undoData}
      >
        undo
      </button>
      <button
        type="button"
        data-testid="databar-redo-btn"
        disabled={!controller.canRedoData}
        onClick={controller.redoData}
      >
        redo
      </button>
    </div>
  );
}

function createLargeHarness(options: {
  readonly initialDataset: ActiveDatasetSnapshot;
  readonly hostApi?: DataMergeHostApi | null;
  readonly initialText?: string;
  readonly colorMode?: UnifiedColorMode;
  readonly orientation?: UnifiedOrientation;
}) {
  const doc = createDefaultUnifiedDocument({
    colorMode: options.colorMode ?? "monochrome",
    widthMm: 50,
    heightMm: 18,
  });
  doc.canvas.orientation = options.orientation ?? "landscape";
  const store = createUnifiedEditorStore(doc);
  if (options.initialText !== undefined) {
    const added = store.getState().createAndAddObject("text", { content: options.initialText });
    expect(added.ok).toBe(true);
  }
  store.getState().clearHistory();

  let latestController!: DataMergeController;
  render(
    <LargeHistoryHarness
      store={store}
      hostApi={options.hostApi ?? null}
      initialDataset={options.initialDataset}
      onController={(ctrl) => {
        latestController = ctrl;
      }}
    />,
  );

  const triggerUndo = (entry: UndoRedoEntry) => {
    if (entry === "topbar") {
      fireEvent.click(screen.getByTestId("topbar-undo"));
    } else if (entry === "databar") {
      fireEvent.click(screen.getByTestId("databar-undo-btn"));
    } else {
      fireEvent.keyDown(window, { key: "z", ctrlKey: true });
    }
  };

  const triggerRedo = (entry: UndoRedoEntry) => {
    if (entry === "topbar") {
      fireEvent.click(screen.getByTestId("topbar-redo"));
    } else if (entry === "databar") {
      fireEvent.click(screen.getByTestId("databar-redo-btn"));
    } else {
      fireEvent.keyDown(window, { key: "y", ctrlKey: true });
    }
  };

  const isUndoDisabled = () =>
    (screen.getByTestId("topbar-undo") as HTMLButtonElement).disabled &&
    (screen.getByTestId("databar-undo-btn") as HTMLButtonElement).disabled;

  const readPreview = () =>
    evaluatePrintPreviewValidity(
      store.getState().document,
      latestController.dataView,
      latestController.dataset !== null,
    );

  return {
    store,
    getController: () => latestController,
    triggerUndo,
    triggerRedo,
    isUndoDisabled,
    readPreview,
  };
}

// These cases build 200,000-cell datasets; under a fully loaded machine they can pass the default
// 5 s per-test limit without anything being wrong.
describe("Blocker 7: atomic whole-step history truncation for large datasets (>200,000 cells)", {
  timeout: 30_000,
}, () => {
  it.each<readonly [UndoRedoEntry, UnifiedColorMode, UnifiedOrientation]>([
    ["topbar", "monochrome", "landscape"],
    ["shortcut", "bicolor_black_red", "portrait"],
    ["databar", "full_color", "landscape"],
  ])(
    "recheck case (1,001x200): rename bound column then edit cell twice, 3 undos via %s (%s, %s) never leave dangling binding",
    (entry, colorMode, orientation) => {
      const h = createLargeHarness({
        initialDataset: makeGridDataset(1001, 200, "X-01"),
        initialText: "{{列1}}",
        colorMode,
        orientation,
      });
      expect(h.readPreview()).toEqual({ previewPages: 1, error: null });

      // Step 1: rename bound column 列1 -> 批号 (updates both dataset & document atomically)
      act(() => {
        expect(h.getController().renameColumn(0, "批号")).toBe(true);
      });
      expect(h.getController().dataset?.data.columns[0]).toBe("批号");
      expect(getFirstTextContent(h.store)).toBe("{{批号}}");

      // Step 2 & Step 3: two cell edits exceed the 2-entry large-dataset cap -> whole-step truncation drops rename step
      act(() => {
        h.getController().updateCell(0, 0, "X-02");
      });
      act(() => {
        h.getController().updateCell(0, 0, "X-03");
      });
      expect(h.store.getState().past).toHaveLength(2);
      expect(h.isUndoDisabled()).toBe(false);

      // Undo 1: X-03 -> X-02
      act(() => {
        h.triggerUndo(entry);
      });
      expect(h.getController().dataset?.data.rows[0]?.[0]).toBe("X-02");
      expect(h.getController().dataset?.data.columns[0]).toBe("批号");
      expect(getFirstTextContent(h.store)).toBe("{{批号}}");
      expect(h.readPreview()).toEqual({ previewPages: 1, error: null });

      // Undo 2: X-02 -> X-01; timeline is now at truncation boundary -> undo buttons disabled
      act(() => {
        h.triggerUndo(entry);
      });
      expect(h.getController().dataset?.data.rows[0]?.[0]).toBe("X-01");
      expect(h.getController().dataset?.data.columns[0]).toBe("批号");
      expect(getFirstTextContent(h.store)).toBe("{{批号}}");
      expect(h.store.getState().past).toHaveLength(0);
      expect(h.isUndoDisabled()).toBe(true);
      expect(h.readPreview()).toEqual({ previewPages: 1, error: null });

      // Undo 3: must be a no-op (no half-step document revert to {{列1}})
      act(() => {
        h.triggerUndo(entry);
      });
      expect(h.getController().dataset?.data.rows[0]?.[0]).toBe("X-01");
      expect(h.getController().dataset?.data.columns[0]).toBe("批号");
      expect(getFirstTextContent(h.store)).toBe("{{批号}}");
      expect(h.readPreview()).toEqual({ previewPages: 1, error: null });

      // Redo twice restores X-02 -> X-03 cleanly
      act(() => {
        h.triggerRedo(entry);
        h.triggerRedo(entry);
      });
      expect(h.getController().dataset?.data.rows[0]?.[0]).toBe("X-03");
      expect(h.getController().dataset?.data.columns[0]).toBe("批号");
      expect(getFirstTextContent(h.store)).toBe("{{批号}}");
      expect(h.readPreview()).toEqual({ previewPages: 1, error: null });
    },
  );

  it("drops earlier pure-document steps before a truncated rename step while keeping later document steps intact", () => {
    const h = createLargeHarness({
      initialDataset: makeGridDataset(1001, 200, "X-01"),
      initialText: "{{列1}}",
    });
    const txtId = h.store.getState().document.objects[0]?.id ?? "";
    const origX = h.store.getState().document.objects[0]?.x_mm ?? 0;

    // Earlier document-only step recorded while text was still {{列1}}
    act(() => {
      h.store.getState().updateObject(txtId, { x_mm: origX + 3 });
    });
    // Paired rename step: 列1 -> 批号
    act(() => {
      h.getController().renameColumn(0, "批号");
    });
    // Later document-only step recorded after text became {{批号}}
    act(() => {
      h.store.getState().updateObject(txtId, { x_mm: origX + 8 });
    });
    // Two cell edits push rename past the 2-entry large-dataset cap
    act(() => {
      h.getController().updateCell(0, 0, "X-02");
      h.getController().updateCell(0, 0, "X-03");
    });

    // Remaining timeline must keep ONLY [move to +8, cell X-02, cell X-03] (3 steps);
    // the rename step AND the earlier move (+3 with {{列1}}) must both be truncated.
    expect(h.store.getState().past).toHaveLength(3);

    act(() => {
      h.triggerUndo("topbar"); // undo X-03
      h.triggerUndo("topbar"); // undo X-02
      h.triggerUndo("topbar"); // undo move to +8 -> back to +3, still {{批号}}
    });
    expect(h.store.getState().document.objects[0]?.x_mm).toBeCloseTo(origX + 3, 3);
    expect(h.getController().dataset?.data.columns[0]).toBe("批号");
    expect(getFirstTextContent(h.store)).toBe("{{批号}}");
    expect(h.store.getState().past).toHaveLength(0);
    expect(h.isUndoDisabled()).toBe(true);
    expect(h.readPreview()).toEqual({ previewPages: 1, error: null });

    // Extra Ctrl+Z cannot revert into pre-rename {{列1}}
    act(() => {
      h.triggerUndo("shortcut");
    });
    expect(getFirstTextContent(h.store)).toBe("{{批号}}");
    expect(h.readPreview()).toEqual({ previewPages: 1, error: null });
  });

  it("boundary: exact 200,000 cells (1,000x200) keeps all 3 steps; crossing to 200,200 via row/col insert truncates cleanly", () => {
    // 1) Exactly 200,000 cells (<= limit): all 3 steps undo/redo completely
    const exact = createLargeHarness({
      initialDataset: makeGridDataset(1000, 200, "X-01"),
      initialText: "{{列1}}",
    });
    act(() => {
      exact.getController().renameColumn(0, "批号");
      exact.getController().updateCell(0, 0, "X-02");
      exact.getController().updateCell(0, 0, "X-03");
    });
    expect(exact.store.getState().past).toHaveLength(3);
    act(() => {
      exact.triggerUndo("topbar");
      exact.triggerUndo("topbar");
      exact.triggerUndo("topbar");
    });
    expect(exact.getController().dataset?.data.columns[0]).toBe("列1");
    expect(getFirstTextContent(exact.store)).toBe("{{列1}}");
    expect(exact.getController().dataset?.data.rows[0]?.[0]).toBe("X-01");
    expect(exact.readPreview()).toEqual({ previewPages: 1, error: null });
    cleanup();

    // 2) Crossing 200,000 -> 200,200 by inserting a row truncates the oldest rename step cleanly
    const crossRow = createLargeHarness({
      initialDataset: makeGridDataset(1000, 200, "X-01"),
      initialText: "{{列1}}",
    });
    act(() => {
      crossRow.getController().renameColumn(0, "批号");
      crossRow.getController().updateCell(0, 0, "X-02");
      crossRow.getController().insertRow(1000);
    });
    expect(crossRow.getController().dataset?.data.rows).toHaveLength(1001);
    expect(crossRow.store.getState().past).toHaveLength(2);

    act(() => {
      crossRow.triggerUndo("topbar"); // undo insertRow -> 1000 rows
      crossRow.triggerUndo("topbar"); // undo updateCell -> X-01
    });
    expect(crossRow.getController().dataset?.data.rows).toHaveLength(1000);
    expect(crossRow.getController().dataset?.data.rows[0]?.[0]).toBe("X-01");
    expect(crossRow.getController().dataset?.data.columns[0]).toBe("批号");
    expect(getFirstTextContent(crossRow.store)).toBe("{{批号}}");
    expect(crossRow.isUndoDisabled()).toBe(true);
    expect(crossRow.readPreview()).toEqual({ previewPages: 1, error: null });

    act(() => {
      crossRow.triggerRedo("topbar");
      crossRow.triggerRedo("topbar");
    });
    expect(crossRow.getController().dataset?.data.rows).toHaveLength(1001);
    expect(crossRow.getController().dataset?.data.rows[0]?.[0]).toBe("X-02");
    cleanup();

    // 3) Crossing 199,199 (1,001x199) -> 200,200 (1,001x200) by inserting a column truncates cleanly
    const crossCol = createLargeHarness({
      initialDataset: makeGridDataset(1001, 199, "X-01"),
      initialText: "{{列1}}",
    });
    act(() => {
      crossCol.getController().renameColumn(0, "批号");
      crossCol.getController().updateCell(0, 0, "X-02");
      crossCol.getController().insertColumn({ index: 199 });
    });
    expect(crossCol.getController().dataset?.data.columns).toHaveLength(200);
    expect(crossCol.store.getState().past).toHaveLength(2);

    act(() => {
      crossCol.triggerUndo("databar");
      crossCol.triggerUndo("databar");
      crossCol.triggerUndo("databar");
    });
    expect(crossCol.getController().dataset?.data.columns).toHaveLength(199);
    expect(crossCol.getController().dataset?.data.columns[0]).toBe("批号");
    expect(getFirstTextContent(crossCol.store)).toBe("{{批号}}");
    expect(crossCol.isUndoDisabled()).toBe(true);
    expect(crossCol.readPreview()).toEqual({ previewPages: 1, error: null });
  });

  it("covers large-dataset delete rows/columns, bulk data fill/paste/transform, and import replace undo/redo without dangling bindings", async () => {
    const replacementHost = makeImportHostApi(
      ["批号", "备注"],
      [
        ["IMP-01", "A"],
        ["IMP-02", "B"],
      ],
    );
    const h = createLargeHarness({
      initialDataset: makeGridDataset(1001, 200, "X-01"),
      hostApi: replacementHost,
      initialText: "{{列1}}",
    });

    // 1) Rename + delete rows + delete unbound column
    act(() => {
      h.getController().renameColumn(0, "批号");
      h.getController().deleteSelectedRows([1000]); // 1000x200
      h.getController().deleteColumn(199); // 1000x199 (still uses limitBefore=2? prev was 1000x200, so wait: deleteSelectedRows had limitBefore=2!)
    });
    // Ensure undo/redo over delete column & delete rows stays bound and printable
    act(() => {
      h.triggerUndo("topbar"); // restore col 199
      h.triggerUndo("topbar"); // restore row 1000 -> 1001x200
    });
    expect(h.getController().dataset?.data.columns).toHaveLength(200);
    expect(h.getController().dataset?.data.rows).toHaveLength(1001);
    expect(h.getController().dataset?.data.columns[0]).toBe("批号");
    expect(getFirstTextContent(h.store)).toBe("{{批号}}");
    expect(h.readPreview()).toEqual({ previewPages: 1, error: null });

    // Redo back to deleted state
    act(() => {
      h.triggerRedo("topbar");
      h.triggerRedo("topbar");
    });
    expect(h.getController().dataset?.data.columns).toHaveLength(199);
    expect(h.getController().dataset?.data.rows).toHaveLength(1000);
    expect(h.readPreview()).toEqual({ previewPages: 1, error: null });

    // 2) Bulk multi-line pasted cell + bulk sequence fill crossing >200,000 cells + batch transform
    const bulkText = Array.from({ length: 10 }, (_, i) => `LINE-${String(i + 1)}`).join("\n");
    act(() => {
      h.getController().updateCell(0, 0, bulkText);
      h.getController().applySequenceFill({
        sequence: {
          ...getDefaultSequenceSpec(),
          start: 1,
          step: 1,
          digits: 4,
          zero_fill: true,
          prefix: "SN-",
          suffix: "",
        },
        count: 100,
        columnIndex: 0,
        newColumnName: null,
        startRow: 0,
        mode: "append",
      }); // expands to 1100x199 = 218,900 cells (> 200,000) -> truncates to last 2 steps
    });
    expect(h.getController().dataset?.data.rows).toHaveLength(1100);
    expect(h.getController().dataset?.data.rows[1000]?.[0]).toBe("SN-0001");
    expect(h.store.getState().past).toHaveLength(2);

    const preview = h.getController().previewTransform("批号", "affix", "[", "]");
    expect(preview?.changes.length).toBe(1100);
    act(() => {
      if (preview) h.getController().applyTransform(preview);
    });
    expect(h.getController().dataset?.data.rows[1000]?.[0]).toBe("[SN-0001]");
    expect(h.store.getState().past).toHaveLength(2);

    // Undo transform -> undo sequence fill -> timeline truncated cleanly
    act(() => {
      h.triggerUndo("shortcut");
      h.triggerUndo("shortcut");
      h.triggerUndo("shortcut");
    });
    expect(h.getController().dataset?.data.rows).toHaveLength(1000);
    expect(h.getController().dataset?.data.rows[0]?.[0]).toBe(bulkText);
    expect(h.getController().dataset?.data.columns[0]).toBe("批号");
    expect(getFirstTextContent(h.store)).toBe("{{批号}}");
    expect(h.isUndoDisabled()).toBe(true);
    expect(h.readPreview()).toEqual({ previewPages: 1, error: null });

    // Redo sequence fill + transform
    act(() => {
      h.triggerRedo("shortcut");
      h.triggerRedo("shortcut");
    });
    expect(h.getController().dataset?.data.rows[1000]?.[0]).toBe("[SN-0001]");

    // 3) Import replace from large dataset -> small dataset, then undo & redo
    const csvFile = new File(["批号,备注\nIMP-01,A\nIMP-02,B\n"], "replace.csv", {
      type: "text/csv",
    });
    // Clear dirty flag so replace doesn't wait on confirmation modal in headless hook test
    act(() => {
      h.getController().restoreDraftSnapshot(h.getController().getDraftSnapshot());
    });
    // Mark clean by opening a fresh harness with dirty=false for replace test
    cleanup();

    const hReplace = createLargeHarness({
      initialDataset: makeGridDataset(1001, 200, "X-01"),
      hostApi: replacementHost,
      initialText: "{{列1}}",
    });
    act(() => {
      hReplace.getController().renameColumn(0, "批号");
      hReplace.getController().updateCell(0, 0, "X-02");
    });
    // Confirm dirty replace via confirmState
    let importPromise!: Promise<boolean>;
    act(() => {
      importPromise = hReplace.getController().importFile(csvFile, "replace");
    });
    expect(hReplace.getController().confirmState).not.toBeNull();
    await act(async () => {
      hReplace.getController().confirmState?.onConfirm();
      expect(await importPromise).toBe(true);
    });
    expect(hReplace.getController().dataset?.data.columns).toEqual(["批号", "备注"]);
    expect(hReplace.getController().dataset?.data.rows).toHaveLength(2);
    expect(hReplace.store.getState().past).toHaveLength(2);
    expect(hReplace.readPreview()).toEqual({ previewPages: 1, error: null });

    // Undo import replace -> restores 1001x200 with X-02; undo cell -> X-01; extra undo -> no-op, no dangling binding
    act(() => {
      hReplace.triggerUndo("topbar");
    });
    expect(hReplace.getController().dataset?.data.rows).toHaveLength(1001);
    expect(hReplace.getController().dataset?.data.rows[0]?.[0]).toBe("X-02");
    expect(hReplace.getController().dataset?.data.columns[0]).toBe("批号");
    expect(getFirstTextContent(hReplace.store)).toBe("{{批号}}");
    expect(hReplace.readPreview()).toEqual({ previewPages: 1, error: null });

    act(() => {
      hReplace.triggerUndo("topbar");
      hReplace.triggerUndo("topbar");
    });
    expect(hReplace.getController().dataset?.data.rows[0]?.[0]).toBe("X-01");
    expect(hReplace.getController().dataset?.data.columns[0]).toBe("批号");
    expect(getFirstTextContent(hReplace.store)).toBe("{{批号}}");
    expect(hReplace.isUndoDisabled()).toBe(true);
    expect(hReplace.readPreview()).toEqual({ previewPages: 1, error: null });

    // Redo back to replaced dataset
    act(() => {
      hReplace.triggerRedo("topbar");
      hReplace.triggerRedo("topbar");
    });
    expect(hReplace.getController().dataset?.data.columns).toEqual(["批号", "备注"]);
    expect(hReplace.getController().dataset?.data.rows).toHaveLength(2);
    expect(hReplace.readPreview()).toEqual({ previewPages: 1, error: null });
    cleanup();

    // 4) Import replace from small dataset -> large dataset (1,001x200) crosses limit and truncates cleanly
    const largeCols = Array.from({ length: 200 }, (_, i) =>
      i === 0 ? "批号" : `大列${String(i + 1)}`,
    );
    const largeTail = Array<string>(199).fill("");
    const largeRows = Array.from({ length: 1001 }, (_, r) => [
      r === 0 ? "BIG-01" : "",
      ...largeTail,
    ]);
    const hSmallToLarge = createLargeHarness({
      initialDataset: makeGridDataset(5, 3, "S-01"),
      hostApi: makeImportHostApi(largeCols, largeRows),
      initialText: "{{列1}}",
    });
    act(() => {
      hSmallToLarge.getController().renameColumn(0, "批号");
      hSmallToLarge.getController().updateCell(0, 0, "S-02");
    });
    let bigImport!: Promise<boolean>;
    act(() => {
      bigImport = hSmallToLarge.getController().importFile(csvFile, "replace");
    });
    await act(async () => {
      hSmallToLarge.getController().confirmState?.onConfirm();
      expect(await bigImport).toBe(true);
    });
    expect(hSmallToLarge.getController().dataset?.data.rows).toHaveLength(1001);
    expect(hSmallToLarge.store.getState().past).toHaveLength(2);
    act(() => {
      hSmallToLarge.triggerUndo("topbar"); // back to 5x3 S-02
      hSmallToLarge.triggerUndo("topbar"); // back to 5x3 S-01
      hSmallToLarge.triggerUndo("topbar"); // truncated no-op
    });
    expect(hSmallToLarge.getController().dataset?.data.rows).toHaveLength(5);
    expect(hSmallToLarge.getController().dataset?.data.rows[0]?.[0]).toBe("S-01");
    expect(hSmallToLarge.getController().dataset?.data.columns[0]).toBe("批号");
    expect(getFirstTextContent(hSmallToLarge.store)).toBe("{{批号}}");
    expect(hSmallToLarge.isUndoDisabled()).toBe(true);
    expect(hSmallToLarge.readPreview()).toEqual({ previewPages: 1, error: null });
  });

  it("pruning companion history on draft restore drops paired rename steps atomically in both past and future", () => {
    const h = createLargeHarness({
      initialDataset: makeGridDataset(5, 3, "X-01"),
      initialText: "{{列1}}",
    });
    act(() => {
      h.getController().renameColumn(0, "批号");
    });
    const draft = h.getController().getDraftSnapshot();
    act(() => {
      h.getController().restoreDraftSnapshot(draft);
    });
    // Past must be truncated cleanly; clicking undo must NOT revert {{批号}} back to {{列1}}
    expect(h.store.getState().past).toHaveLength(0);
    expect(h.isUndoDisabled()).toBe(true);
    act(() => {
      h.triggerUndo("shortcut");
    });
    expect(h.getController().dataset?.data.columns[0]).toBe("批号");
    expect(getFirstTextContent(h.store)).toBe("{{批号}}");
    expect(h.readPreview()).toEqual({ previewPages: 1, error: null });

    // Also verify future stack pruning after undo -> restoreDraftSnapshot drops paired rename redo atomically
    act(() => {
      h.getController().renameColumn(0, "新批号");
    });
    act(() => {
      h.triggerUndo("topbar"); // moves paired rename (批号 -> 新批号) onto future
    });
    expect(h.store.getState().future).toHaveLength(1);
    const revertedDraft = h.getController().getDraftSnapshot();
    act(() => {
      h.getController().restoreDraftSnapshot(revertedDraft);
    });
    expect(h.store.getState().future).toHaveLength(0);
    act(() => {
      h.triggerRedo("topbar");
    });
    expect(h.getController().dataset?.data.columns[0]).toBe("批号");
    expect(getFirstTextContent(h.store)).toBe("{{批号}}");
    expect(h.readPreview()).toEqual({ previewPages: 1, error: null });
  });
});
