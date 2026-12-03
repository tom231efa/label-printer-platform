// @vitest-environment happy-dom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import {
  createDefaultUnifiedDocument,
  UNIFIED_COLOR_MODES,
  validateUnifiedDocument,
} from "../../model/index.ts";
import { createUnifiedEditorStore } from "../../store/index.ts";
import { TableWizardDialog } from "./TableWizardDialog.tsx";
import {
  applyTableDraftBorderPreset,
  commitTableDraftToStore,
  createDefaultCellPayloadForKind,
  createNewTableDraft,
  mergeTableDraftCells,
  resizeTableDraftGrid,
  splitTableDraftCells,
} from "./table-wizard-engine.ts";

afterEach(cleanup);

const TINY_PNG_DATA_URL =
  "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";

describe("table-wizard-engine", () => {
  it("merges and splits cells through the Set<string> adapter for web/editor-layouts.js", () => {
    const doc = createDefaultUnifiedDocument({ colorMode: "monochrome" });
    const draft = createNewTableDraft(doc, { rows: 3, columns: 3 });

    // Merge 2x2 rectangle (0:0, 0:1, 1:0, 1:1)
    const { draft: merged, mergedCell } = mergeTableDraftCells(
      draft,
      new Set(["0:0", "0:1", "1:0", "1:1"]),
    );
    expect(mergedCell.row).toBe(0);
    expect(mergedCell.col).toBe(0);
    expect(mergedCell.rowspan).toBe(2);
    expect(mergedCell.colspan).toBe(2);
    expect(merged.cells).toHaveLength(6);

    // Non-rectangular L-shape merge must fail cleanly.
    expect(() => mergeTableDraftCells(draft, new Set(["0:0", "0:1", "1:0"]))).toThrow();

    // Split restores all 9 1x1 cells.
    const split = splitTableDraftCells(merged, new Set(["0:0"]));
    expect(split.cells).toHaveLength(9);
    expect(split.cells.every((c) => c.rowspan === 1 && c.colspan === 1)).toBe(true);
  });

  for (const colorMode of UNIFIED_COLOR_MODES) {
    it(`commits a rich multi-kind table with borders, merges, and locks in one undoable tx (${colorMode})`, () => {
      const store = createUnifiedEditorStore(createDefaultUnifiedDocument({ colorMode }));
      let draft = createNewTableDraft(store.getState().document, { rows: 2, columns: 3 });
      draft = applyTableDraftBorderPreset(draft, "outer_thick", colorMode);
      draft = mergeTableDraftCells(draft, new Set(["0:0", "0:1"])).draft;

      draft = {
        ...draft,
        lock_table_size: true,
        cells: draft.cells.map((cell) => {
          if (cell.row === 0 && cell.col === 0) {
            return { ...cell, kind: "text", text: "表头" };
          }
          if (cell.row === 0 && cell.col === 2) {
            return createDefaultCellPayloadForKind(cell, "barcode");
          }
          if (cell.row === 1 && cell.col === 0) {
            const imgCell = createDefaultCellPayloadForKind(cell, "image");
            if (!imgCell.image) return imgCell;
            return {
              ...imgCell,
              image: {
                ...imgCell.image,
                inline_source: TINY_PNG_DATA_URL,
              },
            };
          }
          if (cell.row === 1 && cell.col === 1) {
            return createDefaultCellPayloadForKind(cell, "datetime");
          }
          return cell;
        }),
      };

      const committed = commitTableDraftToStore(store, draft);
      const validation = validateUnifiedDocument(store.getState().document);
      expect(validation.valid, JSON.stringify(validation.issues)).toBe(true);
      expect(committed.rows).toBe(2);
      expect(committed.columns).toBe(3);
      expect(committed.lock_table_size).toBe(true);
      expect(committed.borders?.outer?.width_mm).toBe(0.5);
      expect(committed.cells.some((c) => c.colspan === 2 && c.text === "表头")).toBe(true);
      expect(committed.cells.some((c) => c.kind === "barcode")).toBe(true);
      expect(committed.cells.some((c) => c.kind === "image")).toBe(true);
      expect(committed.cells.some((c) => c.kind === "datetime")).toBe(true);

      // Undo removes the table in a single step.
      expect(store.getState().past).toHaveLength(1);
      store.getState().undo();
      expect(store.getState().document.table_groups).toHaveLength(0);
      expect(store.getState().document.objects).toHaveLength(0);
    });
  }

  it("enforces lock_cell_size & dual lock when resizing grid", () => {
    const doc = createDefaultUnifiedDocument({ colorMode: "monochrome" });
    const base = createNewTableDraft(doc, { rows: 2, columns: 2 });
    const cellLocked = { ...base, lock_cell_size: true };
    const grown = resizeTableDraftGrid(cellLocked, 2, 4);
    expect(grown.width_mm).toBeCloseTo(base.width_mm * 2, 1);

    const bothLocked = { ...base, lock_table_size: true, lock_cell_size: true };
    expect(() => resizeTableDraftGrid(bothLocked, 3, 2)).toThrow();
  });
});

describe("TableWizardDialog", () => {
  it("uses ToggleSwitch for all switches, merges cells, edits cell content, and commits to store", () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "bicolor_black_red" }),
    );
    const onClose = vi.fn();
    const onApplied = vi.fn();

    const { container } = render(
      <TableWizardDialog
        open
        store={store}
        mode="create"
        onClose={onClose}
        onApplied={onApplied}
      />,
    );

    // Every boolean toggle uses ToggleSwitch, zero raw checkboxes.
    expect(container.querySelectorAll('input[type="checkbox"]')).toHaveLength(0);
    expect(screen.getByTestId("table-wizard-lock-table-size").getAttribute("role")).toBe("switch");
    expect(screen.getByTestId("table-wizard-lock-cell-size").getAttribute("role")).toBe("switch");
    expect(screen.getByTestId("table-wizard-line-color")).toBeTruthy();

    // Select 0:0 and Ctrl-click 0:1, then merge.
    fireEvent.click(screen.getByTestId("table-wizard-cell-0-0"));
    fireEvent.click(screen.getByTestId("table-wizard-cell-0-1"), { ctrlKey: true });
    fireEvent.click(screen.getByTestId("table-wizard-merge"));

    // Type text into merged cell 0:0.
    fireEvent.change(screen.getByTestId("table-wizard-cell-text"), {
      target: { value: "合并标题" },
    });

    // Switch cell 1:0 to barcode and confirm ToggleSwitch for include_text.
    fireEvent.click(screen.getByTestId("table-wizard-cell-1-0"));
    fireEvent.change(screen.getByTestId("table-wizard-cell-kind"), {
      target: { value: "barcode" },
    });
    expect(screen.getByTestId("table-wizard-bc-include-text").getAttribute("role")).toBe("switch");
    expect(container.querySelectorAll('input[type="checkbox"]')).toHaveLength(0);

    // Apply border preset & commit.
    fireEvent.click(screen.getByTestId("table-wizard-preset-outer_solid_inner_dash"));
    fireEvent.click(screen.getByTestId("table-wizard-apply"));

    expect(onApplied).toHaveBeenCalledTimes(1);
    expect(onClose).toHaveBeenCalledTimes(1);
    const created = store.getState().document.table_groups[0];
    expect(created).toBeDefined();
    expect(created?.borders?.inner_h?.style).toBe("dash");
    expect(created?.cells.some((c) => c.colspan === 2 && c.text === "合并标题")).toBe(true);
    expect(created?.cells.some((c) => c.kind === "barcode")).toBe(true);
  });

  it("hides line color picker in monochrome mode and supports editing an existing table", () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "monochrome" }),
    );
    const addRes = store.getState().addTable({ rows: 2, columns: 2 });
    expect(addRes.ok).toBe(true);

    render(
      <TableWizardDialog
        open
        store={store}
        mode="edit"
        tableId={addRes.ok ? addRes.value.id : null}
        onClose={vi.fn()}
      />,
    );

    expect(screen.queryByTestId("table-wizard-line-color")).toBeNull();
    fireEvent.change(screen.getByTestId("table-wizard-cell-text"), { target: { value: "已修改" } });
    fireEvent.click(screen.getByTestId("table-wizard-apply"));

    expect(store.getState().document.table_groups).toHaveLength(1);
    expect(store.getState().document.table_groups[0]?.cells[0]?.text).toBe("已修改");
  });

  it("V-11: moves focus into TableWizardDialog on open, traps Tab, and restores focus on Esc", () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "monochrome" }),
    );
    const trigger = document.createElement("button");
    trigger.textContent = "open-table";
    document.body.appendChild(trigger);
    trigger.focus();

    const onClose = vi.fn();
    const { rerender } = render(
      <TableWizardDialog open store={store} returnFocusTo={trigger} onClose={onClose} />,
    );
    const dialog = screen.getByTestId("table-wizard-dialog");
    expect(dialog.contains(document.activeElement)).toBe(true);

    fireEvent.keyDown(window, { key: "Escape" });
    expect(onClose).toHaveBeenCalledTimes(1);
    rerender(
      <TableWizardDialog open={false} store={store} returnFocusTo={trigger} onClose={onClose} />,
    );
    expect(document.activeElement).toBe(trigger);
    trigger.remove();
  });

  it("P-14 & V-18: uses unit preference for length inputs and displays 按倍率 for barcode scale mode", () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "monochrome", widthMm: 60, heightMm: 24 }),
    );
    render(<TableWizardDialog open store={store} unit="in" onClose={vi.fn()} />);

    const widthInput = screen.getByTestId("table-wizard-width") as HTMLInputElement;
    // Unit suffix beside width input must be "in", not "mm"
    expect(widthInput.parentElement?.textContent).toContain("in");
    expect(widthInput.parentElement?.textContent).not.toContain("mm");

    // Edit width in inches (2 in -> 50.8 mm)
    fireEvent.focus(widthInput);
    fireEvent.change(widthInput, { target: { value: "2" } });
    fireEvent.blur(widthInput);

    // Switch active cell to barcode and check V-18 ("按倍率") + unitized physical mode ("按英寸")
    fireEvent.change(screen.getByTestId("table-wizard-cell-kind"), {
      target: { value: "barcode" },
    });
    const sizeModeSelect = screen.getByTestId("table-wizard-bc-size-mode") as HTMLSelectElement;
    const optionTexts = Array.from(sizeModeSelect.options).map((o) => o.textContent);
    expect(optionTexts).toContain("按倍率");
    expect(optionTexts).not.toContain("按点");
    expect(optionTexts).toContain("按英寸");

    fireEvent.change(sizeModeSelect, { target: { value: "mm" } });
    const narrowBar = screen.getByTestId("table-wizard-bc-narrow-bar") as HTMLInputElement;
    expect(narrowBar.parentElement?.textContent).toContain("in");
    expect(narrowBar.parentElement?.textContent).not.toContain("mm");

    fireEvent.click(screen.getByTestId("table-wizard-apply"));
    expect(store.getState().document.table_groups[0]?.width_mm).toBeCloseTo(50.8, 1);
  });
});
