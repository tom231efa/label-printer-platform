// @vitest-environment happy-dom
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import { createDefaultUnifiedDocument, type UnifiedColorMode } from "../../model/index.ts";
import { createUnifiedEditorStore, type UnifiedEditorStoreApi } from "../../store/index.ts";
import { DataDatasetPanel } from "./DataDatasetPanel.tsx";
import { DataMergeDialog } from "./DataMergeDialog.tsx";
import { DataPreviewBar } from "./DataPreviewBar.tsx";
import type { ActiveDatasetSnapshot } from "./types.ts";
import { type DataMergeController, useDataMergeController } from "./use-data-merge-controller.ts";

afterEach(() => {
  cleanup();
});

function makeFiveRowSeed(): ActiveDatasetSnapshot {
  return {
    id: "ds-filter-add",
    revision: 1,
    name: "筛选测试",
    dirty: false,
    data: {
      columns: ["列1", "列2"],
      rows: [
        ["X-01", "R1"],
        ["B-02", "R2"],
        ["C-03", "R3"],
        ["D-04", "R4"],
        ["E-05", "R5"],
      ],
      marked: [false, false, false, false, false],
    },
  };
}

function FilteredBarHarness({
  store,
  initialDataset,
  showDatasetPanel = false,
  onController,
}: {
  readonly store: UnifiedEditorStoreApi;
  readonly initialDataset: ActiveDatasetSnapshot;
  readonly showDatasetPanel?: boolean;
  readonly onController: (ctrl: DataMergeController) => void;
}) {
  const controller = useDataMergeController({
    store,
    initialDataset,
    defaultDataBarOpen: true,
  });
  onController(controller);
  return (
    <div>
      <button type="button" data-testid="outside-focus-target">
        outside
      </button>
      <div data-testid="live-visible-count">{controller.dataView.visibleRows.length}</div>
      <div data-testid="live-hidden-count">{controller.dataView.hiddenCount}</div>
      <div data-testid="live-total-rows">{controller.dataset?.data.rows.length ?? 0}</div>
      <div data-testid="live-preview-row">{controller.previewRow}</div>
      <div data-testid="live-cols">{(controller.dataset?.data.columns ?? []).join(",")}</div>
      <DataPreviewBar controller={controller} />
      {showDatasetPanel && <DataDatasetPanel controller={controller} onOpenFillForCol={() => {}} />}
    </div>
  );
}

function DialogEscHarness({
  store,
  initialDataset,
  onController,
}: {
  readonly store: UnifiedEditorStoreApi;
  readonly initialDataset: ActiveDatasetSnapshot;
  readonly onController: (ctrl: DataMergeController) => void;
}) {
  const ctrl = useDataMergeController({
    store,
    initialDataset,
    defaultDataBarOpen: false,
  });
  onController(ctrl);
  return (
    <div>
      <button
        type="button"
        data-testid="open-esc-dialog"
        onClick={() => ctrl.openDialog("dataset")}
      >
        open
      </button>
      <DataMergeDialog controller={ctrl} />
    </div>
  );
}

describe("DataPreviewBar filtered row/column insertion", () => {
  it("keeps newly appended row temporarily visible and focused while filtering, then re-applies filter on leaving the row", () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "monochrome" }),
    );
    let controller!: DataMergeController;
    render(
      <FilteredBarHarness
        store={store}
        initialDataset={makeFiveRowSeed()}
        onController={(c) => {
          controller = c;
        }}
      />,
    );

    // Filter 5 rows down to 1 visible row ("X-01"), 4 hidden
    act(() => {
      controller.setFilters([
        { field: "列1", operator: "contains", value: "X", compare: "auto", case_sensitive: false },
      ]);
    });
    expect(screen.getByTestId("live-visible-count").textContent).toBe("1");
    expect(screen.getByTestId("live-hidden-count").textContent).toBe("4");
    expect(screen.getByTestId("live-preview-row").textContent).toBe("0");

    // Click `+` row: new row must be temporarily visible (2 visible, hidden stays 4),
    // active record switches to the new row (2/2), and its first cell editor is focused.
    fireEvent.click(screen.getByTestId("data-bar-sheet-add-row"));
    expect(screen.getByTestId("live-total-rows").textContent).toBe("6");
    expect(screen.getByTestId("live-visible-count").textContent).toBe("2");
    expect(screen.getByTestId("live-hidden-count").textContent).toBe("4");
    expect(screen.getByTestId("live-preview-row").textContent).toBe("1");
    expect((screen.getByTestId("data-bar-row-input") as HTMLInputElement).value).toBe("2");

    const editor0 = screen.getByTestId("data-bar-cell-editor") as HTMLTextAreaElement;
    expect(document.activeElement).toBe(editor0);

    // Fill first cell with a non-matching value, press Tab to move to column 2 in the SAME row:
    // row must stay temporarily visible so the user can finish editing the row.
    fireEvent.change(editor0, { target: { value: "Z-06" } });
    fireEvent.keyDown(editor0, { key: "Tab" });
    expect(screen.getByTestId("live-visible-count").textContent).toBe("2");
    const editor1 = screen.getByTestId("data-bar-cell-editor") as HTMLTextAreaElement;
    expect(document.activeElement).toBe(editor1);
    fireEvent.change(editor1, { target: { value: "R6" } });

    // Leave the row by moving focus outside: filter re-applies and hides non-matching row.
    const outside = screen.getByTestId("outside-focus-target");
    fireEvent.blur(editor1, { relatedTarget: outside });
    expect(screen.getByTestId("live-visible-count").textContent).toBe("1");
    expect(screen.getByTestId("live-hidden-count").textContent).toBe("5");
    expect(screen.getByTestId("live-preview-row").textContent).toBe("0");

    // Clearing filters reveals all 6 rows including the newly saved row.
    act(() => {
      controller.clearFilters();
    });
    expect(screen.getByTestId("live-visible-count").textContent).toBe("6");
    expect(controller.dataset?.data.rows[5]).toEqual(["Z-06", "R6"]);
  });

  it("keeps newly inserted row visible after leaving when the user fills a filter-matching value", () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "monochrome" }),
    );
    let controller!: DataMergeController;
    render(
      <FilteredBarHarness
        store={store}
        initialDataset={makeFiveRowSeed()}
        onController={(c) => {
          controller = c;
        }}
      />,
    );

    act(() => {
      controller.setQuery("X");
    });
    expect(screen.getByTestId("live-visible-count").textContent).toBe("1");

    fireEvent.click(screen.getByTestId("data-bar-sheet-add-row"));
    const editor0 = screen.getByTestId("data-bar-cell-editor") as HTMLTextAreaElement;
    fireEvent.change(editor0, { target: { value: "X-06" } });
    fireEvent.keyDown(editor0, { key: "Enter" });

    // Click back to row 0 (leaving the newly added row)
    fireEvent.click(screen.getByTestId("data-bar-row-0"));
    expect(screen.getByTestId("live-visible-count").textContent).toBe("2");
    expect(screen.getByTestId("live-hidden-count").textContent).toBe("4");
  });

  it("handles row insertion when filter matches 0 rows and supports context-menu insert above/below while filtered", () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "monochrome" }),
    );
    let controller!: DataMergeController;
    render(
      <FilteredBarHarness
        store={store}
        initialDataset={makeFiveRowSeed()}
        onController={(c) => {
          controller = c;
        }}
      />,
    );

    // 1) Filter to 0 matching rows
    act(() => {
      controller.setQuery("NO-MATCH");
    });
    expect(screen.getByTestId("live-visible-count").textContent).toBe("0");
    expect(screen.getByTestId("live-hidden-count").textContent).toBe("5");

    fireEvent.click(screen.getByTestId("data-bar-sheet-add-row"));
    expect(screen.getByTestId("live-visible-count").textContent).toBe("1");
    expect(screen.getByTestId("live-hidden-count").textContent).toBe("5");
    expect(screen.getByTestId("live-preview-row").textContent).toBe("0");
    const editor = screen.getByTestId("data-bar-cell-editor") as HTMLTextAreaElement;
    expect(document.activeElement).toBe(editor);
    fireEvent.blur(editor, { relatedTarget: screen.getByTestId("outside-focus-target") });
    expect(screen.getByTestId("live-visible-count").textContent).toBe("0");
    expect(screen.getByTestId("live-hidden-count").textContent).toBe("6");

    // 2) Filter to 1 row ("X-01"), insert above via row context menu
    act(() => {
      controller.setQuery("X");
    });
    expect(screen.getByTestId("live-visible-count").textContent).toBe("1");
    fireEvent.contextMenu(screen.getByTestId("data-bar-row-num-0"), { clientX: 80, clientY: 120 });
    fireEvent.click(screen.getByTestId("ctx-item-row-insert-above"));
    expect(screen.getByTestId("live-visible-count").textContent).toBe("2");
    expect(screen.getByTestId("live-preview-row").textContent).toBe("0");
    expect(screen.getByTestId("data-bar-cell-editor")).toBeTruthy();
  });

  it("shows newly added columns immediately and focuses inline rename even when rows are filtered", () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "monochrome" }),
    );
    let controller!: DataMergeController;
    render(
      <FilteredBarHarness
        store={store}
        initialDataset={makeFiveRowSeed()}
        onController={(c) => {
          controller = c;
        }}
      />,
    );

    act(() => {
      controller.setQuery("NO-MATCH");
    });
    expect(screen.getByTestId("live-visible-count").textContent).toBe("0");

    // Click `+` column header while 0 rows match filter
    fireEvent.click(screen.getByTestId("data-bar-sheet-add-col"));
    expect(screen.getByTestId("live-cols").textContent).toBe("列1,列2,列3");
    const renameInput = screen.getByTestId("data-bar-col-rename-input") as HTMLInputElement;
    expect(document.activeElement).toBe(renameInput);
    expect(renameInput.value).toBe("列3");

    fireEvent.change(renameInput, { target: { value: "批号" } });
    fireEvent.keyDown(renameInput, { key: "Enter" });
    expect(screen.getByTestId("live-cols").textContent).toBe("列1,列2,批号");
    expect(screen.getByTestId("data-bar-col-head-批号")).toBeTruthy();

    // Right-click column header while filtered -> insert left opens inline rename immediately
    fireEvent.contextMenu(screen.getByTestId("data-bar-col-head-批号"), {
      clientX: 120,
      clientY: 80,
    });
    fireEvent.click(screen.getByTestId("ctx-item-col-insert-left"));
    const leftRename = screen.getByTestId("data-bar-col-rename-input") as HTMLInputElement;
    expect(document.activeElement).toBe(leftRename);
    expect(screen.getByTestId("live-cols").textContent).toBe("列1,列2,列3,批号");
    fireEvent.keyDown(leftRename, { key: "Escape" });

    // Toolbar add-column icon while filtered -> opens inline rename immediately
    fireEvent.click(screen.getByTestId("data-bar-add-col"));
    const barRename = screen.getByTestId("data-bar-col-rename-input") as HTMLInputElement;
    expect(document.activeElement).toBe(barRename);
    expect(screen.getByTestId("live-cols").textContent).toBe("列1,列2,列3,批号,列4");
  });

  it("also keeps newly inserted row temporarily visible and focuses first cell in DataDatasetPanel, re-applying filter on blur", () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "monochrome" }),
    );
    let controller!: DataMergeController;
    render(
      <FilteredBarHarness
        store={store}
        initialDataset={makeFiveRowSeed()}
        showDatasetPanel
        onController={(c) => {
          controller = c;
        }}
      />,
    );

    act(() => {
      controller.setQuery("X");
    });
    expect(screen.getByTestId("live-visible-count").textContent).toBe("1");

    act(() => {
      controller.insertRow();
    });
    expect(screen.getByTestId("live-visible-count").textContent).toBe("2");
    expect(screen.getByTestId("live-hidden-count").textContent).toBe("4");

    const panelInput = screen.getByLabelText("2-列1") as HTMLInputElement;
    expect(document.activeElement).toBe(panelInput);
    fireEvent.change(panelInput, { target: { value: "Z-panel" } });
    fireEvent.blur(panelInput, { relatedTarget: screen.getByTestId("outside-focus-target") });
    expect(screen.getByTestId("live-visible-count").textContent).toBe("1");
    expect(screen.getByTestId("live-hidden-count").textContent).toBe("5");
  });

  it("stays visible when moving focus to another cell in the same pinned row, and clears pin cleanly on undo", () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "monochrome" }),
    );
    let controller!: DataMergeController;
    render(
      <FilteredBarHarness
        store={store}
        initialDataset={makeFiveRowSeed()}
        onController={(c) => {
          controller = c;
        }}
      />,
    );

    act(() => {
      controller.setQuery("X");
    });
    fireEvent.click(screen.getByTestId("data-bar-sheet-add-row"));
    const editor0 = screen.getByTestId("data-bar-cell-editor") as HTMLTextAreaElement;
    const siblingCell = screen.getByTestId("data-bar-cell-5-1");
    fireEvent.change(editor0, { target: { value: "Z-stay" } });
    // Moving focus to sibling cell inside the same row must NOT hide the pinned row
    fireEvent.blur(editor0, { relatedTarget: siblingCell });
    expect(screen.getByTestId("live-visible-count").textContent).toBe("2");
    expect(screen.getByTestId("live-hidden-count").textContent).toBe("4");

    // Undo cell edit + undo row insert restores original 5 rows (1 visible, 4 hidden)
    act(() => {
      store.getState().undo();
      store.getState().undo();
    });
    expect(screen.getByTestId("live-total-rows").textContent).toBe("5");
    expect(screen.getByTestId("live-visible-count").textContent).toBe("1");
    expect(screen.getByTestId("live-hidden-count").textContent).toBe("4");
  });

  it.each<UnifiedColorMode>(["monochrome", "bicolor_black_red", "full_color"])(
    "Escape in a newly added row cancels input without saving or adding an extra undo step, matching normal rows (%s)",
    (colorMode) => {
      const store = createUnifiedEditorStore(createDefaultUnifiedDocument({ colorMode }));
      let controller!: DataMergeController;
      render(
        <FilteredBarHarness
          store={store}
          initialDataset={makeFiveRowSeed()}
          onController={(c) => {
            controller = c;
          }}
        />,
      );

      // Baseline: Escape on a normal existing row cancels edit, keeps row intact, adds 0 undo steps
      const pastBeforeNormal = store.getState().past.length;
      fireEvent.doubleClick(screen.getByTestId("data-bar-cell-0-0"));
      const normalEditor = screen.getByTestId("data-bar-cell-editor") as HTMLTextAreaElement;
      fireEvent.change(normalEditor, { target: { value: "应当取消" } });
      fireEvent.keyDown(normalEditor, { key: "Escape" });
      expect(screen.queryByTestId("data-bar-cell-editor")).toBeNull();
      expect(controller.dataset?.data.rows[0]?.[0]).toBe("X-01");
      expect(controller.dataset?.data.rows).toHaveLength(5);
      expect(store.getState().past.length).toBe(pastBeforeNormal);

      // Recheck case: add row via `+`, type "应当取消", press Escape -> cell stays blank,
      // new empty row is kept (consistent with normal row Escape), and only 1 undo step (insertRow) exists.
      fireEvent.click(screen.getByTestId("data-bar-sheet-add-row"));
      const pastAfterInsert = store.getState().past.length;
      expect(pastAfterInsert).toBe(pastBeforeNormal + 1);
      expect(controller.dataset?.data.rows).toHaveLength(6);

      const newRowEditor = screen.getByTestId("data-bar-cell-editor") as HTMLTextAreaElement;
      expect(document.activeElement).toBe(newRowEditor);
      fireEvent.change(newRowEditor, { target: { value: "应当取消" } });
      fireEvent.keyDown(newRowEditor, { key: "Escape" });

      expect(screen.queryByTestId("data-bar-cell-editor")).toBeNull();
      expect(controller.dataset?.data.rows[5]?.[0]).toBe("");
      expect(controller.dataset?.data.rows).toHaveLength(6);
      expect(store.getState().past.length).toBe(pastAfterInsert);

      // A single undo reverts the inserted empty row directly (no extra cell-edit undo step).
      act(() => {
        store.getState().undo();
      });
      expect(controller.dataset?.data.rows).toHaveLength(5);
      expect(store.getState().past.length).toBe(pastBeforeNormal);

      // Context menu insert-above + type + Escape also cancels cleanly without an extra undo step.
      fireEvent.contextMenu(screen.getByTestId("data-bar-row-num-0"), {
        clientX: 100,
        clientY: 120,
      });
      fireEvent.click(screen.getByTestId("ctx-item-row-insert-above"));
      const pastAfterCtxInsert = store.getState().past.length;
      const ctxEditor = screen.getByTestId("data-bar-cell-editor") as HTMLTextAreaElement;
      fireEvent.change(ctxEditor, { target: { value: "应当取消-右键" } });
      fireEvent.keyDown(ctxEditor, { key: "Escape" });
      expect(controller.dataset?.data.rows[0]?.[0]).toBe("");
      expect(store.getState().past.length).toBe(pastAfterCtxInsert);
    },
  );

  it("cancels input on Escape in a newly added row while filtered, keeps row temporarily visible, and re-applies filter on leave", () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "monochrome" }),
    );
    let controller!: DataMergeController;
    render(
      <FilteredBarHarness
        store={store}
        initialDataset={makeFiveRowSeed()}
        onController={(c) => {
          controller = c;
        }}
      />,
    );

    // Filter down to 1 visible row ("X-01"), 4 hidden
    act(() => {
      controller.setQuery("X");
    });
    expect(screen.getByTestId("live-visible-count").textContent).toBe("1");
    expect(screen.getByTestId("live-hidden-count").textContent).toBe("4");

    // Insert row via `+` while filtered
    fireEvent.click(screen.getByTestId("data-bar-sheet-add-row"));
    const pastAfterInsert = store.getState().past.length;
    expect(screen.getByTestId("live-visible-count").textContent).toBe("2");
    expect(screen.getByTestId("live-hidden-count").textContent).toBe("4");

    // Type a value and press Escape -> cancelled, blank cell, no extra undo step, row still temporarily visible
    const editor = screen.getByTestId("data-bar-cell-editor") as HTMLTextAreaElement;
    fireEvent.change(editor, { target: { value: "X-应当取消" } });
    fireEvent.keyDown(editor, { key: "Escape" });

    expect(screen.queryByTestId("data-bar-cell-editor")).toBeNull();
    expect(controller.dataset?.data.rows[5]?.[0]).toBe("");
    expect(store.getState().past.length).toBe(pastAfterInsert);
    expect(screen.getByTestId("live-visible-count").textContent).toBe("2");
    expect(screen.getByTestId("live-hidden-count").textContent).toBe("4");

    // Double-click column 0 again on the same pinned row, enter value, Tab to col 1, type and press Escape on col 1
    fireEvent.doubleClick(screen.getByTestId("data-bar-cell-5-0"));
    const editor0 = screen.getByTestId("data-bar-cell-editor") as HTMLTextAreaElement;
    fireEvent.change(editor0, { target: { value: "Z-KEEP" } });
    fireEvent.keyDown(editor0, { key: "Tab" });
    const pastAfterCol0 = store.getState().past.length;
    expect(pastAfterCol0).toBe(pastAfterInsert + 1);
    const editor1 = screen.getByTestId("data-bar-cell-editor") as HTMLTextAreaElement;
    fireEvent.change(editor1, { target: { value: "应当取消2" } });
    fireEvent.keyDown(editor1, { key: "Escape" });
    expect(controller.dataset?.data.rows[5]).toEqual(["Z-KEEP", ""]);
    expect(store.getState().past.length).toBe(pastAfterCol0);
    expect(screen.getByTestId("live-visible-count").textContent).toBe("2");

    // Leaving the row re-applies filter (hides non-matching row Z-KEEP)
    const rowEl = screen.getByTestId("data-bar-row-1");
    fireEvent.blur(rowEl, { relatedTarget: screen.getByTestId("outside-focus-target") });
    expect(screen.getByTestId("live-visible-count").textContent).toBe("1");
    expect(screen.getByTestId("live-hidden-count").textContent).toBe("5");
  });

  it("cancels dirty cell input on Escape inside DataMergeDialog DataDatasetPanel without saving or closing dialog on first press", () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "monochrome" }),
    );
    let controller!: DataMergeController;
    render(
      <DialogEscHarness
        store={store}
        initialDataset={makeFiveRowSeed()}
        onController={(c) => {
          controller = c;
        }}
      />,
    );
    fireEvent.click(screen.getByTestId("open-esc-dialog"));
    expect(screen.getByTestId("data-merge-dialog")).toBeTruthy();

    act(() => {
      controller.insertRow();
    });
    const pastAfterInsert = store.getState().past.length;
    const cellInput = screen.getByLabelText("6-列1") as HTMLInputElement;
    expect(document.activeElement).toBe(cellInput);

    // Type text and press Escape -> reverts input to blank, does not save, keeps dialog open
    fireEvent.change(cellInput, { target: { value: "应当取消" } });
    fireEvent.keyDown(cellInput, { key: "Escape" });
    expect(cellInput.value).toBe("");
    expect(controller.dataset?.data.rows[5]?.[0]).toBe("");
    expect(store.getState().past.length).toBe(pastAfterInsert);
    expect(screen.getByTestId("data-merge-dialog")).toBeTruthy();

    // Second Escape (now clean) closes the dialog without saving anything
    fireEvent.keyDown(cellInput, { key: "Escape" });
    expect(screen.queryByTestId("data-merge-dialog")).toBeNull();
    expect(controller.dataset?.data.rows[5]?.[0]).toBe("");
    expect(store.getState().past.length).toBe(pastAfterInsert);
  });
});
