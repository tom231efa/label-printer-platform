// @vitest-environment happy-dom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { createDefaultUnifiedDocument, type UnifiedColorMode } from "../../model/index.ts";
import { createUnifiedEditorStore, type UnifiedEditorStoreApi } from "../../store/index.ts";
import { DataPreviewBar } from "./DataPreviewBar.tsx";
import type { ActiveDatasetSnapshot } from "./types.ts";
import { useDataMergeController } from "./use-data-merge-controller.ts";

afterEach(() => {
  cleanup();
});

function PreviewBarHarness({
  store,
  initialDataset = null,
  onOpenDataPage,
}: {
  readonly store: UnifiedEditorStoreApi;
  readonly initialDataset?: ActiveDatasetSnapshot | null;
  readonly onOpenDataPage?: () => void;
}) {
  const controller = useDataMergeController({
    store,
    initialDataset,
    onOpenDataPage,
    defaultDataBarOpen: true,
  });
  return (
    <div>
      <div data-testid="live-row-sku">{controller.canvasDataContext.row.SKU ?? ""}</div>
      <div data-testid="live-row-idx">{controller.canvasDataContext.index}</div>
      <DataPreviewBar controller={controller} />
    </div>
  );
}

describe("DataPreviewBar", () => {
  it("renders minimal action-only empty state (zero placeholder prose) and creates a blank table", async () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "monochrome" }),
    );
    const onOpenDataPage = vi.fn();

    render(<PreviewBarHarness store={store} onOpenDataPage={onOpenDataPage} />);

    const emptyBox = screen.getByTestId("data-bar-empty");
    expect(emptyBox.textContent).not.toContain("暂无");

    fireEvent.click(screen.getByTestId("data-bar-empty-page"));
    expect(onOpenDataPage).toHaveBeenCalledTimes(1);

    fireEvent.click(screen.getByTestId("data-bar-empty-new"));
    expect(await screen.findByTestId("data-bar-sheet")).toBeTruthy();
  });

  it.each<UnifiedColorMode>(["monochrome", "bicolor_black_red", "full_color"])(
    "switches live preview row, inserts field on header click, edits cell inline, and jumps to #data (%s)",
    (colorMode) => {
      const store = createUnifiedEditorStore(createDefaultUnifiedDocument({ colorMode }));
      const created = store.getState().createAndAddObject("text", { content: "SKU: " });
      expect(created.ok).toBe(true);
      const txtId = created.ok ? created.value.id : "";
      store.getState().selectObject(txtId);
      const onOpenDataPage = vi.fn();

      const seed: ActiveDatasetSnapshot = {
        id: "ds-1",
        revision: 1,
        name: "RackLabels",
        dirty: false,
        data: {
          columns: ["SKU", "Rack"],
          rows: [
            ["A-01", "R1"],
            ["B-02", "R2"],
            ["C-03", "R3"],
          ],
          marked: [false, true, false],
        },
      };

      render(
        <PreviewBarHarness store={store} initialDataset={seed} onOpenDataPage={onOpenDataPage} />,
      );

      // Initial row 0 active
      expect(screen.getByTestId("live-row-sku").textContent).toBe("A-01");
      expect(screen.getByTestId("live-row-idx").textContent).toBe("0");

      // Step to next row
      fireEvent.click(screen.getByTestId("data-bar-next-row"));
      expect(screen.getByTestId("live-row-sku").textContent).toBe("B-02");
      expect(screen.getByTestId("live-row-idx").textContent).toBe("1");

      // Click row 2 directly
      fireEvent.click(screen.getByTestId("data-bar-row-2"));
      expect(screen.getByTestId("live-row-sku").textContent).toBe("C-03");

      // Jump via numeric input
      const rowInput = screen.getByTestId("data-bar-row-input") as HTMLInputElement;
      fireEvent.change(rowInput, { target: { value: "1" } });
      fireEvent.keyDown(rowInput, { key: "Enter" });
      expect(screen.getByTestId("live-row-sku").textContent).toBe("A-01");

      // Click column header inserts {{SKU}} into selected text object
      fireEvent.click(screen.getByTestId("data-bar-col-head-SKU"));
      const updated = store.getState().document.objects.find((o) => o.id === txtId);
      expect(updated?.type === "text" ? updated.content : "").toBe("SKU: {{SKU}}");

      // Double-click cell to edit inline and commit with Enter
      fireEvent.doubleClick(screen.getByTestId("data-bar-cell-0-0"));
      const editor = screen.getByTestId("data-bar-cell-editor") as HTMLTextAreaElement;
      fireEvent.change(editor, { target: { value: "A-99" } });
      fireEvent.keyDown(editor, { key: "Enter" });
      expect(screen.getByTestId("live-row-sku").textContent).toBe("A-99");

      // Collapse & expand sheet body
      fireEvent.click(screen.getByTestId("data-bar-toggle-sheet"));
      expect(screen.queryByTestId("data-bar-body")).toBeNull();
      fireEvent.click(screen.getByTestId("data-bar-toggle-sheet"));
      expect(screen.getByTestId("data-bar-body")).toBeTruthy();

      // Open #data page callback
      fireEvent.click(screen.getByTestId("data-bar-open-data-page"));
      expect(onOpenDataPage).toHaveBeenCalledTimes(1);
    },
  );

  it("renders row selection controls as true checkboxes (not switches) with full unchecked, indeterminate, and checked states", () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "monochrome" }),
    );
    const seed: ActiveDatasetSnapshot = {
      id: "ds-mark",
      revision: 1,
      name: "MarkTest",
      dirty: false,
      data: {
        columns: ["SKU"],
        rows: [["A-01"], ["B-02"], ["C-03"]],
        marked: [false, true, false],
      },
    };

    render(<PreviewBarHarness store={store} initialDataset={seed} />);

    const markAll = screen.getByTestId("data-bar-mark-all") as HTMLInputElement;
    const row0 = screen.getByTestId("data-bar-mark-row-0") as HTMLInputElement;
    const row1 = screen.getByTestId("data-bar-mark-row-1") as HTMLInputElement;
    const row2 = screen.getByTestId("data-bar-mark-row-2") as HTMLInputElement;

    // Must be checkboxes, never toggle switches.
    for (const cb of [markAll, row0, row1, row2]) {
      expect(cb.type).toBe("checkbox");
      expect(cb.getAttribute("role")).toBeNull();
    }

    // Initial partial mark -> indeterminate header state.
    expect(markAll.checked).toBe(false);
    expect(markAll.indeterminate).toBe(true);
    expect(markAll.getAttribute("data-state")).toBe("indeterminate");
    expect(row0.checked).toBe(false);
    expect(row1.checked).toBe(true);
    expect(row2.checked).toBe(false);

    // Collapsing and re-expanding must preserve the indeterminate DOM property.
    fireEvent.click(screen.getByTestId("data-bar-toggle-sheet"));
    expect(screen.queryByTestId("data-bar-mark-all")).toBeNull();
    fireEvent.click(screen.getByTestId("data-bar-toggle-sheet"));
    const reopenedAll = screen.getByTestId("data-bar-mark-all") as HTMLInputElement;
    expect(reopenedAll.indeterminate).toBe(true);
    expect(reopenedAll.checked).toBe(false);

    // Clicking select-all from indeterminate marks all visible rows.
    fireEvent.click(reopenedAll);
    expect(reopenedAll.checked).toBe(true);
    expect(reopenedAll.indeterminate).toBe(false);
    expect(reopenedAll.getAttribute("data-state")).toBe("checked");
    expect((screen.getByTestId("data-bar-mark-row-0") as HTMLInputElement).checked).toBe(true);
    expect((screen.getByTestId("data-bar-mark-row-2") as HTMLInputElement).checked).toBe(true);

    // Clicking select-all again clears all marks.
    fireEvent.click(reopenedAll);
    expect(reopenedAll.checked).toBe(false);
    expect(reopenedAll.indeterminate).toBe(false);
    expect(reopenedAll.getAttribute("data-state")).toBe("unchecked");
    expect((screen.getByTestId("data-bar-mark-row-1") as HTMLInputElement).checked).toBe(false);

    // Checking a single row returns select-all to indeterminate without changing active preview row.
    fireEvent.click(screen.getByTestId("data-bar-mark-row-2"));
    expect(reopenedAll.checked).toBe(false);
    expect(reopenedAll.indeterminate).toBe(true);
    expect(reopenedAll.getAttribute("data-state")).toBe("indeterminate");
  });
});
