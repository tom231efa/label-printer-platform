// @vitest-environment happy-dom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { createDefaultUnifiedDocument } from "../../model/index.ts";
import { createUnifiedEditorStore, type UnifiedEditorStoreApi } from "../../store/index.ts";
import { DataPreviewBar } from "./DataPreviewBar.tsx";
import type { ActiveDatasetSnapshot } from "./types.ts";
import { useDataMergeController } from "./use-data-merge-controller.ts";

afterEach(() => {
  cleanup();
});

function GridOpsHarness({
  store,
  initialDataset = null,
  onNotify,
  onError,
}: {
  readonly store: UnifiedEditorStoreApi;
  readonly initialDataset?: ActiveDatasetSnapshot | null;
  readonly onNotify?: (msg: string) => void;
  readonly onError?: (msg: string) => void;
}) {
  const controller = useDataMergeController({
    store,
    initialDataset,
    defaultDataBarOpen: true,
    onNotify,
    onError,
  });
  return (
    <div>
      <div data-testid="live-row-idx">{controller.previewRow}</div>
      <div data-testid="live-total-records">{controller.totalRecords}</div>
      <div data-testid="live-row-json">{JSON.stringify(controller.canvasDataContext.row)}</div>
      <div data-testid="live-cols">{(controller.dataset?.data.columns ?? []).join(",")}</div>
      <div data-testid="live-row-count">{controller.dataset?.data.rows.length ?? 0}</div>
      <button type="button" data-testid="harness-undo" onClick={controller.undoData}>
        undo
      </button>
      <button type="button" data-testid="harness-redo" onClick={controller.redoData}>
        redo
      </button>
      <DataPreviewBar controller={controller} />
    </div>
  );
}

function makeSeed(): ActiveDatasetSnapshot {
  return {
    id: "ds-d2",
    revision: 1,
    name: "Parts",
    dirty: false,
    data: {
      columns: ["SKU", "Rack"],
      rows: [
        ["A-01", "R1"],
        ["B-02", "R2"],
        ["C-03", "R3"],
      ],
      marked: [false, false, false],
    },
  };
}

describe("D2: DataPreviewBar inline row/column creation, context menus, and keyboard rules", () => {
  it("appends a row via the bottom plus row, moves active record to the new row, edits first cell, and supports undo/redo", () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "monochrome" }),
    );
    render(<GridOpsHarness store={store} initialDataset={makeSeed()} />);

    expect(screen.getByTestId("data-bar-summary").textContent).toContain("3 行 · 2 列");
    expect(screen.getByTestId("live-row-idx").textContent).toBe("0");

    const addRowBtn = screen.getByTestId("data-bar-sheet-add-row");
    fireEvent.click(addRowBtn);

    expect(screen.getByTestId("live-row-count").textContent).toBe("4");
    expect(screen.getByTestId("data-bar-summary").textContent).toContain("4 行 · 2 列");
    expect(screen.getByTestId("live-total-records").textContent).toBe("4");
    expect(screen.getByTestId("live-row-idx").textContent).toBe("3");
    expect((screen.getByTestId("data-bar-row-input") as HTMLInputElement).value).toBe("4");

    // First cell of the newly appended row enters inline edit mode immediately.
    const editor = screen.getByTestId("data-bar-cell-editor") as HTMLTextAreaElement;
    expect(document.activeElement).toBe(editor);
    fireEvent.change(editor, { target: { value: "D-04" } });
    fireEvent.keyDown(editor, { key: "Enter" });
    expect(JSON.parse(screen.getByTestId("live-row-json").textContent ?? "{}").SKU).toBe("D-04");

    // Undo cell edit -> empty, undo row insert -> back to 3 rows & row 0
    fireEvent.click(screen.getByTestId("harness-undo"));
    expect(JSON.parse(screen.getByTestId("live-row-json").textContent ?? "{}").SKU).toBe("");
    fireEvent.click(screen.getByTestId("harness-undo"));
    expect(screen.getByTestId("live-row-count").textContent).toBe("3");
    expect(screen.getByTestId("live-row-idx").textContent).toBe("0");

    // Redo restores the 4th row
    fireEvent.click(screen.getByTestId("harness-redo"));
    expect(screen.getByTestId("live-row-count").textContent).toBe("4");
  });

  it("appends a column via the right plus header with auto-naming and immediate rename, and supports Escape cancel", () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "monochrome" }),
    );
    render(<GridOpsHarness store={store} initialDataset={makeSeed()} />);

    const addColBtn = screen.getByTestId("data-bar-sheet-add-col");
    fireEvent.click(addColBtn);

    expect(screen.getByTestId("live-cols").textContent).toBe("SKU,Rack,列1");
    expect(screen.getByTestId("data-bar-summary").textContent).toContain("3 行 · 3 列");

    const renameInput = screen.getByTestId("data-bar-col-rename-input") as HTMLInputElement;
    expect(document.activeElement).toBe(renameInput);
    expect(renameInput.value).toBe("列1");

    fireEvent.change(renameInput, { target: { value: "Lot" } });
    fireEvent.keyDown(renameInput, { key: "Enter" });
    expect(screen.queryByTestId("data-bar-col-rename-input")).toBeNull();
    expect(screen.getByTestId("live-cols").textContent).toBe("SKU,Rack,Lot");

    // Add another column and press Escape to keep default auto-generated name
    fireEvent.click(screen.getByTestId("data-bar-sheet-add-col"));
    const secondInput = screen.getByTestId("data-bar-col-rename-input") as HTMLInputElement;
    expect(secondInput.value).toBe("列1");
    fireEvent.change(secondInput, { target: { value: "Temp" } });
    fireEvent.keyDown(secondInput, { key: "Escape" });
    expect(screen.queryByTestId("data-bar-col-rename-input")).toBeNull();
    expect(screen.getByTestId("live-cols").textContent).toBe("SKU,Rack,Lot,列1");
  });

  it("supports row number context menu: insert above, insert below, single delete, and multi-select delete", () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "monochrome" }),
    );
    render(<GridOpsHarness store={store} initialDataset={makeSeed()} />);

    // Right-click row 2 (display index 1, sourceIndex 1) -> insert above
    fireEvent.contextMenu(screen.getByTestId("data-bar-row-num-1"), { clientX: 120, clientY: 160 });
    expect(screen.getByTestId("data-bar-context-menu")).toBeTruthy();
    fireEvent.click(screen.getByTestId("ctx-item-row-insert-above"));
    expect(screen.getByTestId("live-row-count").textContent).toBe("4");
    expect(screen.getByTestId("live-row-idx").textContent).toBe("1");
    expect(screen.getByTestId("data-bar-cell-editor")).toBeTruthy();
    // Commit empty edit to leave edit mode
    fireEvent.keyDown(screen.getByTestId("data-bar-cell-editor"), { key: "Escape" });

    // Right-click row 1 (sourceIndex 0) -> insert below
    fireEvent.contextMenu(screen.getByTestId("data-bar-row-num-0"), { clientX: 120, clientY: 160 });
    fireEvent.click(screen.getByTestId("ctx-item-row-insert-below"));
    expect(screen.getByTestId("live-row-count").textContent).toBe("5");
    expect(screen.getByTestId("live-row-idx").textContent).toBe("1");
    fireEvent.keyDown(screen.getByTestId("data-bar-cell-editor"), { key: "Escape" });

    // Multi-select rows 0 and 1 via Shift/Ctrl click on row numbers, then right-click to delete all selected
    fireEvent.click(screen.getByTestId("data-bar-row-num-0"));
    fireEvent.click(screen.getByTestId("data-bar-row-num-1"), { ctrlKey: true });
    fireEvent.contextMenu(screen.getByTestId("data-bar-row-num-1"), { clientX: 120, clientY: 160 });
    const delItem = screen.getByTestId("ctx-item-row-delete");
    expect(delItem.textContent).toContain("2");
    fireEvent.click(delItem);
    expect(screen.getByTestId("live-row-count").textContent).toBe("3");
  });

  it("supports column header context menu: insert left/right, rename with canvas sync, and delete with reference notice", () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "monochrome" }),
    );
    const created = store.getState().createAndAddObject("text", { content: "{{SKU}}" });
    expect(created.ok).toBe(true);
    const txtId = created.ok ? created.value.id : "";
    const onNotify = vi.fn();
    const onError = vi.fn();

    render(
      <GridOpsHarness
        store={store}
        initialDataset={makeSeed()}
        onNotify={onNotify}
        onError={onError}
      />,
    );

    // Insert left of Rack (col 1) -> becomes index 1
    fireEvent.contextMenu(screen.getByTestId("data-bar-col-head-Rack"), {
      clientX: 200,
      clientY: 120,
    });
    fireEvent.click(screen.getByTestId("ctx-item-col-insert-left"));
    expect(screen.getByTestId("live-cols").textContent).toBe("SKU,列1,Rack");
    fireEvent.keyDown(screen.getByTestId("data-bar-col-rename-input"), { key: "Escape" });

    // Insert right of SKU (col 0) -> becomes index 1
    fireEvent.contextMenu(screen.getByTestId("data-bar-col-head-SKU"), {
      clientX: 150,
      clientY: 120,
    });
    fireEvent.click(screen.getByTestId("ctx-item-col-insert-right"));
    expect(screen.getByTestId("live-cols").textContent).toBe("SKU,列2,列1,Rack");
    fireEvent.keyDown(screen.getByTestId("data-bar-col-rename-input"), { key: "Escape" });

    // Rename SKU -> Code and verify canvas text object updates
    fireEvent.contextMenu(screen.getByTestId("data-bar-col-head-SKU"), {
      clientX: 150,
      clientY: 120,
    });
    fireEvent.click(screen.getByTestId("ctx-item-col-rename"));
    const renameInput = screen.getByTestId("data-bar-col-rename-input") as HTMLInputElement;
    fireEvent.change(renameInput, { target: { value: "Code" } });
    fireEvent.keyDown(renameInput, { key: "Enter" });
    expect(
      (store.getState().document.objects.find((o) => o.id === txtId) as { content: string })
        .content,
    ).toBe("{{Code}}");

    // Delete bound column "Code" -> notifies reference count per existing rules
    onNotify.mockClear();
    fireEvent.contextMenu(screen.getByTestId("data-bar-col-head-Code"), {
      clientX: 150,
      clientY: 120,
    });
    fireEvent.click(screen.getByTestId("ctx-item-col-delete"));
    expect(screen.getByTestId("live-cols").textContent).toBe("列2,列1,Rack");
    expect(onNotify).toHaveBeenCalledWith(expect.stringContaining("1"));

    // Delete until only 1 column remains -> delete option becomes disabled
    fireEvent.contextMenu(screen.getByTestId("data-bar-col-head-列2"), {
      clientX: 150,
      clientY: 120,
    });
    fireEvent.click(screen.getByTestId("ctx-item-col-delete"));
    fireEvent.contextMenu(screen.getByTestId("data-bar-col-head-列1"), {
      clientX: 150,
      clientY: 120,
    });
    fireEvent.click(screen.getByTestId("ctx-item-col-delete"));
    expect(screen.getByTestId("live-cols").textContent).toBe("Rack");

    fireEvent.contextMenu(screen.getByTestId("data-bar-col-head-Rack"), {
      clientX: 150,
      clientY: 120,
    });
    expect((screen.getByTestId("ctx-item-col-delete") as HTMLButtonElement).disabled).toBe(true);
  });

  it("does not auto-add a row on Tab or Enter in the last cell, and supports keyboard focus + Enter on plus controls", () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "monochrome" }),
    );
    render(<GridOpsHarness store={store} initialDataset={makeSeed()} />);

    // Double click last row (index 2) last col (index 1) and press Enter -> must NOT add row
    fireEvent.doubleClick(screen.getByTestId("data-bar-cell-2-1"));
    const editor1 = screen.getByTestId("data-bar-cell-editor") as HTMLTextAreaElement;
    fireEvent.change(editor1, { target: { value: "R3-edited" } });
    fireEvent.keyDown(editor1, { key: "Enter" });
    expect(screen.getByTestId("live-row-count").textContent).toBe("3");

    // Double click last cell and press Tab -> must NOT add row
    fireEvent.doubleClick(screen.getByTestId("data-bar-cell-2-1"));
    const editor2 = screen.getByTestId("data-bar-cell-editor") as HTMLTextAreaElement;
    fireEvent.keyDown(editor2, { key: "Tab" });
    expect(screen.getByTestId("live-row-count").textContent).toBe("3");

    // Focus plus row button and press Enter -> adds row
    const addRowBtn = screen.getByTestId("data-bar-sheet-add-row") as HTMLButtonElement;
    addRowBtn.focus();
    expect(document.activeElement).toBe(addRowBtn);
    fireEvent.keyDown(addRowBtn, { key: "Enter" });
    fireEvent.click(addRowBtn);
    expect(screen.getByTestId("live-row-count").textContent).toBe("4");
    fireEvent.keyDown(screen.getByTestId("data-bar-cell-editor"), { key: "Escape" });

    // Focus plus col button and press Enter -> adds col
    const addColBtn = screen.getByTestId("data-bar-sheet-add-col") as HTMLButtonElement;
    addColBtn.focus();
    expect(document.activeElement).toBe(addColBtn);
    fireEvent.keyDown(addColBtn, { key: "Enter" });
    fireEvent.click(addColBtn);
    expect(screen.getByTestId("live-cols").textContent).toBe("SKU,Rack,列1");
  });

  it("shows only action buttons with zero placeholder prose when all rows are deleted or dataset is empty", () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "monochrome" }),
    );
    const singleRowSeed: ActiveDatasetSnapshot = {
      id: null,
      revision: null,
      name: "OneRow",
      dirty: false,
      data: { columns: ["SKU"], rows: [["A-01"]], marked: [false] },
    };
    render(<GridOpsHarness store={store} initialDataset={singleRowSeed} />);

    // Delete the only row -> 0 rows left; must show plus row button without "无数据行" / "暂无" prose
    fireEvent.contextMenu(screen.getByTestId("data-bar-row-num-0"), { clientX: 100, clientY: 120 });
    fireEvent.click(screen.getByTestId("ctx-item-row-delete"));

    expect(screen.getByTestId("live-row-count").textContent).toBe("0");
    const sheet = screen.getByTestId("data-bar-sheet");
    expect(sheet.textContent).not.toContain("无数据行");
    expect(sheet.textContent).not.toContain("暂无");
    expect(screen.getByTestId("data-bar-sheet-add-row")).toBeTruthy();

    // Clicking plus row in 0-row table adds row 1 immediately
    fireEvent.click(screen.getByTestId("data-bar-sheet-add-row"));
    expect(screen.getByTestId("live-row-count").textContent).toBe("1");
    expect(screen.getByTestId("data-bar-cell-editor")).toBeTruthy();
  });

  it("enforces column limits, blocks deleting joint-referenced columns, keeps invalid rename open, and paginates to appended row 51", () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "monochrome" }),
    );
    const onError = vi.fn();

    // 1) Joint-referenced column deletion is blocked per existing rules + duplicate rename stays open on Enter
    const jointSeed: ActiveDatasetSnapshot = {
      id: null,
      revision: null,
      name: "JointGuard",
      dirty: false,
      data: {
        columns: ["SKU", "Rack"],
        rows: Array.from({ length: 50 }, (_, i) => [`S-${i + 1}`, `R-${i + 1}`]),
        marked: Array(50).fill(false),
        joint_fields: [
          {
            name: "Combo",
            parts: [{ kind: "column", column: "SKU" }],
          },
        ],
      },
    };
    const { unmount } = render(
      <GridOpsHarness store={store} initialDataset={jointSeed} onError={onError} />,
    );

    // Try deleting SKU referenced by joint field "Combo"
    fireEvent.contextMenu(screen.getByTestId("data-bar-col-head-SKU"), {
      clientX: 120,
      clientY: 120,
    });
    fireEvent.click(screen.getByTestId("ctx-item-col-delete"));
    expect(onError).toHaveBeenCalledWith(expect.stringContaining("Combo"));
    expect(screen.getByTestId("live-cols").textContent).toBe("SKU,Rack");

    // Try renaming Rack -> SKU (duplicate) on Enter -> reports error and keeps rename input open
    onError.mockClear();
    fireEvent.contextMenu(screen.getByTestId("data-bar-col-head-Rack"), {
      clientX: 180,
      clientY: 120,
    });
    fireEvent.click(screen.getByTestId("ctx-item-col-rename"));
    const renameInput = screen.getByTestId("data-bar-col-rename-input") as HTMLInputElement;
    fireEvent.change(renameInput, { target: { value: "SKU" } });
    fireEvent.keyDown(renameInput, { key: "Enter" });
    expect(onError).toHaveBeenCalledWith(expect.stringContaining("已存在"));
    expect(screen.getByTestId("data-bar-col-rename-input")).toBeTruthy();
    fireEvent.keyDown(renameInput, { key: "Escape" });

    // Append row 51 -> automatically switches to page 2, sets preview row to 50, and opens editor
    fireEvent.click(screen.getByTestId("data-bar-sheet-add-row"));
    expect(screen.getByTestId("live-row-count").textContent).toBe("51");
    expect(screen.getByTestId("live-row-idx").textContent).toBe("50");
    expect(screen.getByTestId("data-bar-pager").textContent).toContain("51–51");
    expect(screen.getByTestId("data-bar-cell-editor")).toBeTruthy();
    fireEvent.keyDown(screen.getByTestId("data-bar-cell-editor"), { key: "Escape" });

    // Toolbar undo/redo icons mirror dataset history in one step each
    fireEvent.click(screen.getByTestId("data-bar-undo"));
    expect(screen.getByTestId("live-row-count").textContent).toBe("50");
    fireEvent.click(screen.getByTestId("data-bar-redo"));
    expect(screen.getByTestId("live-row-count").textContent).toBe("51");
    unmount();

    // 2) Column count limit (200 columns) triggers existing limit error without adding a column
    onError.mockClear();
    const maxCols = Array.from({ length: 200 }, (_, i) => `C${i + 1}`);
    const maxColSeed: ActiveDatasetSnapshot = {
      id: null,
      revision: null,
      name: "MaxCols",
      dirty: false,
      data: {
        columns: maxCols,
        rows: [Array(200).fill("")],
        marked: [false],
      },
    };
    render(<GridOpsHarness store={store} initialDataset={maxColSeed} onError={onError} />);
    fireEvent.click(screen.getByTestId("data-bar-sheet-add-col"));
    expect(onError).toHaveBeenCalledWith(expect.stringContaining("200"));
    expect(screen.getByTestId("live-cols").textContent?.split(",")).toHaveLength(200);
  });

  it("supports Shift-range multi-select row deletion in one undoable step", () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "monochrome" }),
    );
    render(<GridOpsHarness store={store} initialDataset={makeSeed()} />);

    fireEvent.click(screen.getByTestId("data-bar-row-num-0"));
    fireEvent.click(screen.getByTestId("data-bar-row-num-2"), { shiftKey: true });
    fireEvent.contextMenu(screen.getByTestId("data-bar-row-num-1"), {
      clientX: 120,
      clientY: 160,
    });
    const delItem = screen.getByTestId("ctx-item-row-delete");
    expect(delItem.textContent).toContain("3");
    fireEvent.click(delItem);
    expect(screen.getByTestId("live-row-count").textContent).toBe("0");

    // One-step undo restores all 3 rows
    fireEvent.click(screen.getByTestId("data-bar-undo"));
    expect(screen.getByTestId("live-row-count").textContent).toBe("3");
  });
});
