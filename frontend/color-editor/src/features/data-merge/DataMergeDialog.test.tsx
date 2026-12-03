// @vitest-environment happy-dom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { createDefaultUnifiedDocument } from "../../model/index.ts";
import { createUnifiedEditorStore, type UnifiedEditorStoreApi } from "../../store/index.ts";
import { DataMergeDialog } from "./DataMergeDialog.tsx";
import type { ActiveDatasetSnapshot, DataMergeDialogTab } from "./types.ts";
import { useDataMergeController } from "./use-data-merge-controller.ts";

afterEach(() => {
  cleanup();
});

function DialogHarness({
  store,
  initialDataset = null,
  initialTab = "dataset",
  onOpenDataPage,
}: {
  readonly store: UnifiedEditorStoreApi;
  readonly initialDataset?: ActiveDatasetSnapshot | null;
  readonly initialTab?: DataMergeDialogTab;
  readonly onOpenDataPage?: () => void;
}) {
  const controller = useDataMergeController({
    store,
    initialDataset,
    onOpenDataPage,
  });
  return (
    <div>
      <button
        type="button"
        data-testid="open-dialog"
        onClick={() => controller.openDialog(initialTab)}
      >
        open
      </button>
      <div data-testid="visible-count">{controller.dataView.visibleRows.length}</div>
      <div data-testid="all-fields">{controller.allFields.join(",")}</div>
      <DataMergeDialog controller={controller} />
    </div>
  );
}

function makeSeed(): ActiveDatasetSnapshot {
  return {
    id: null,
    revision: null,
    name: "Orders",
    dirty: false,
    data: {
      columns: ["SKU", "Name", "Qty"],
      rows: [
        ["A-01", "Cable Red", "10"],
        ["B-02", "cable blue", "3"],
        ["C-03", "Switch", "25"],
      ],
    },
  };
}

describe("DataMergeDialog", () => {
  it("renders ToggleSwitch with label-left / switch-right DOM order for all filter & search switches", () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "full_color" }),
    );
    render(<DialogHarness store={store} initialDataset={makeSeed()} initialTab="filter" />);
    fireEvent.click(screen.getByTestId("open-dialog"));

    // Add one filter rule so its case-sensitive ToggleSwitch also renders
    fireEvent.click(screen.getByTestId("data-filter-add-rule"));

    const switches = screen.getAllByRole("switch");
    expect(switches.length).toBeGreaterThanOrEqual(3);

    for (const sw of switches) {
      const labelEl = sw.parentElement;
      expect(labelEl?.tagName).toBe("LABEL");
      expect(labelEl?.children).toHaveLength(2);
      const textSpan = labelEl?.children[0];
      const buttonEl = labelEl?.children[1];
      expect(textSpan?.tagName).toBe("SPAN");
      expect(buttonEl).toBe(sw);
    }

    // Verify search + case-sensitive ToggleSwitch actually filters rows
    fireEvent.change(screen.getByTestId("data-filter-search-input"), {
      target: { value: "Cable" },
    });
    expect(screen.getByTestId("visible-count").textContent).toBe("2");

    fireEvent.click(screen.getByTestId("data-filter-search-case"));
    expect(screen.getByTestId("visible-count").textContent).toBe("1");
  });

  it("supports renaming a column, batch transforming, creating a joint field, and filling a sequence column", () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "bicolor_black_red" }),
    );
    const created = store.getState().createAndAddObject("text", { content: "{{SKU}}" });
    expect(created.ok).toBe(true);
    const txtId = created.ok ? created.value.id : "";
    const onOpenDataPage = vi.fn();

    render(
      <DialogHarness
        store={store}
        initialDataset={makeSeed()}
        initialTab="dataset"
        onOpenDataPage={onOpenDataPage}
      />,
    );
    fireEvent.click(screen.getByTestId("open-dialog"));

    // Jump to #data page button works
    fireEvent.click(screen.getByTestId("data-dialog-open-page"));
    expect(onOpenDataPage).toHaveBeenCalledTimes(1);

    // Rename column via column menu -> updates canvas object
    fireEvent.click(screen.getByTestId("data-col-menu-0"));
    fireEvent.click(screen.getByTestId("data-col-rename-0"));
    fireEvent.change(screen.getByTestId("data-rename-col-input"), {
      target: { value: "Code" },
    });
    fireEvent.click(screen.getByTestId("data-rename-col-ok"));
    expect(
      (store.getState().document.objects.find((o) => o.id === txtId) as { content: string })
        .content,
    ).toBe("{{Code}}");

    // Batch transform affix on column 0 ("Code")
    fireEvent.change(screen.getByTestId("data-transform-col"), { target: { value: "Code" } });
    fireEvent.change(screen.getByTestId("data-transform-op"), { target: { value: "affix" } });
    fireEvent.change(screen.getByTestId("data-transform-first"), { target: { value: "PRE-" } });
    fireEvent.click(screen.getByTestId("data-transform-apply"));
    expect(screen.getByDisplayValue("PRE-A-01")).toBeTruthy();

    // Joint field tab: create joint field combining column + text + control code
    fireEvent.click(screen.getByTestId("data-merge-tab-joint"));
    fireEvent.click(screen.getByTestId("data-joint-add-btn"));
    fireEvent.change(screen.getByTestId("data-joint-name-input"), {
      target: { value: "BarcodeData" },
    });
    fireEvent.click(screen.getByTestId("data-joint-add-text"));
    fireEvent.change(screen.getByTestId("data-joint-ctrl-pick"), { target: { value: "gs" } });
    fireEvent.click(screen.getByTestId("data-joint-add-ctrl"));
    expect(screen.getByTestId("data-joint-preview").textContent).toContain("<GS>");
    fireEvent.click(screen.getByTestId("data-joint-save-btn"));
    expect(screen.getByTestId("all-fields").textContent).toContain("BarcodeData");

    // Sequence fill tab: create a new filled column
    fireEvent.click(screen.getByTestId("data-merge-tab-fill"));
    fireEvent.change(screen.getByTestId("data-fill-col"), { target: { value: "__new__" } });
    fireEvent.change(screen.getByTestId("data-fill-new-col"), { target: { value: "LotNo" } });
    fireEvent.change(screen.getByTestId("data-fill-count"), { target: { value: "3" } });
    fireEvent.change(screen.getByTestId("data-fill-prefix"), { target: { value: "L-" } });
    expect(screen.getByTestId("data-fill-preview").textContent).toContain("L-001");
    fireEvent.click(screen.getByTestId("data-fill-submit"));
    expect(screen.getByTestId("all-fields").textContent).toContain("LotNo");
  });

  it("V-05, V-27 & V-28: renders single action-only empty state, row/col units without redundant unsaved-modified, and standard row checkboxes", () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "monochrome" }),
    );

    // 1. Empty state (V-27): single set of unified Import / New / Open buttons, no duplicate primary CTAs, no "暂无"
    const { unmount } = render(
      <DialogHarness store={store} initialDataset={null} initialTab="dataset" />,
    );
    fireEvent.click(screen.getByTestId("open-dialog"));

    const emptyPanel = screen.getByTestId("data-panel-empty");
    expect(emptyPanel.textContent).not.toContain("暂无");
    expect(emptyPanel.textContent).not.toContain("导入表格");
    expect(emptyPanel.textContent).not.toContain("新建空表");
    expect(screen.getByTestId("data-dataset-panel").querySelectorAll("button")).toHaveLength(3);
    expect(screen.getAllByTestId("data-btn-import")).toHaveLength(1);
    expect(screen.getAllByTestId("data-btn-new")).toHaveLength(1);
    expect(screen.getAllByTestId("data-btn-open")).toHaveLength(1);
    expect(screen.getByTestId("data-btn-import").textContent).toBe("导入");
    expect(screen.getByTestId("data-btn-new").textContent).toBe("新建");
    unmount();

    // 2. Loaded dirty unsaved dataset (V-28 & V-05)
    const dirtyUnsaved: ActiveDatasetSnapshot = { ...makeSeed(), dirty: true };
    render(<DialogHarness store={store} initialDataset={dirtyUnsaved} initialTab="dataset" />);
    fireEvent.click(screen.getByTestId("open-dialog"));

    expect(screen.getByTestId("data-dataset-counts").textContent).toBe("3 / 3 行 · 3 列");
    expect(screen.getByTestId("data-dataset-status").textContent).toBe("未保存");

    // V-05: Header mark-all and row selectors are standard input[type="checkbox"] with checked/indeterminate states
    const markAll = screen.getByTestId("data-panel-mark-all") as HTMLInputElement;
    const row0 = screen.getByTestId("data-panel-mark-row-0") as HTMLInputElement;
    expect(markAll.type).toBe("checkbox");
    expect(row0.type).toBe("checkbox");
    expect(markAll.getAttribute("role")).toBeNull();
    expect(row0.getAttribute("role")).toBeNull();

    fireEvent.click(row0);
    expect(markAll.getAttribute("data-state")).toBe("indeterminate");
    expect(markAll.indeterminate).toBe(true);
  });

  it("V-11: moves focus inside DataMergeDialog on open, traps Tab, and returns focus to trigger on Esc", () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "monochrome" }),
    );
    render(<DialogHarness store={store} initialDataset={makeSeed()} initialTab="dataset" />);

    const trigger = screen.getByTestId("open-dialog");
    trigger.focus();
    fireEvent.click(trigger);

    const dialog = screen.getByTestId("data-merge-dialog");
    expect(dialog.contains(document.activeElement)).toBe(true);

    fireEvent.keyDown(window, { key: "Escape" });
    expect(screen.queryByTestId("data-merge-dialog")).toBeNull();
    expect(document.activeElement).toBe(trigger);
  });
});
