// @vitest-environment happy-dom
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import {
  createDefaultUnifiedDocument,
  type UnifiedBarcodeObject,
  type UnifiedColorMode,
} from "../../../model/index.ts";
import {
  createUnifiedEditorStore,
  createUnifiedObject,
  type UnifiedEditorStoreApi,
} from "../../../store/index.ts";
import { MOCK_BARCODE_CATALOG } from "./extended-test-fixtures.ts";
import { type ExtendedInspectorEnv, UnifiedExtendedInspector } from "./index.ts";

afterEach(() => {
  cleanup();
});

function createStore(colorMode: UnifiedColorMode = "monochrome"): UnifiedEditorStoreApi {
  const doc = createDefaultUnifiedDocument({
    colorMode,
    widthMm: 80,
    heightMm: 40,
    dpi: 300,
  });
  return createUnifiedEditorStore(doc);
}

const ENV: ExtendedInspectorEnv = {
  barcodeTypes: MOCK_BARCODE_CATALOG,
  unit: "mm",
  dataContext: {
    fields: ["SKU", "LOT"],
    row: { SKU: "A01", LOT: "L9" },
  },
};

describe("P-06: orthogonal position lock and content lock in extended barcode inspector", () => {
  it("allows editing barcode content, field insert, partial sequence, and edit_locked when position-locked", async () => {
    const store = createStore("full_color");
    const bc = createUnifiedObject("barcode", store.getState().document, {
      id: "bc_lock",
      symbology: "CODE_128",
      content: "SN-0010",
      locked: true,
      edit_locked: false,
    });
    store.getState().addObject(bc);
    store.getState().selectObject("bc_lock");

    render(<UnifiedExtendedInspector store={store} {...ENV} />);
    // Panels load on demand: wait for the first control before querying.
    await screen.findByTestId("ext-barcode-content");
    const getBc = () =>
      store.getState().document.objects.find((o) => o.id === "bc_lock") as UnifiedBarcodeObject;

    // Position locked, content unlocked: content + field insert remain enabled
    const contentEl = screen.getByTestId("ext-barcode-content") as HTMLTextAreaElement;
    const fieldSelect = screen.getByTestId("ext-barcode-insert-field") as HTMLSelectElement;
    expect(contentEl.disabled).toBe(false);
    expect(fieldSelect.disabled).toBe(false);
    // Symbology, size mode, and transform remain disabled
    expect((screen.getByTestId("ext-barcode-symbology") as HTMLSelectElement).disabled).toBe(true);
    expect((screen.getByTestId("ext-barcode-size-mode-mm") as HTMLButtonElement).disabled).toBe(
      true,
    );
    expect((screen.getByTestId("ext-pos-x") as HTMLInputElement).disabled).toBe(true);

    // Edit content while position-locked succeeds
    fireEvent.change(contentEl, { target: { value: "SN-0099" } });
    expect(getBc().content).toBe("SN-0099");

    // Partial sequence on digits works while position-locked
    contentEl.setSelectionRange(3, 7);
    fireEvent.select(contentEl);
    const seqBtn = screen.getByTestId("ext-barcode-partial-seq-btn") as HTMLButtonElement;
    expect(seqBtn.disabled).toBe(false);
    fireEvent.click(seqBtn);
    expect(getBc().partial_sequence?.enabled).toBe(true);
    const clearSeqBtn = screen.getByTestId("ext-barcode-partial-seq-clear") as HTMLButtonElement;
    expect(clearSeqBtn.disabled).toBe(false);
    fireEvent.click(clearSeqBtn);
    expect(getBc().partial_sequence).toBeNull();

    // Toggle edit_locked while locked=true
    const metaToggle = screen.getByTestId("ext-common-meta").querySelector("button[aria-expanded]");
    fireEvent.click(metaToggle as HTMLElement);
    const editLockSwitch = screen.getByTestId("ext-obj-edit-locked") as HTMLButtonElement;
    expect(editLockSwitch.disabled).toBe(false);
    fireEvent.click(editLockSwitch);
    expect(getBc().edit_locked).toBe(true);

    // Unlock position with edit_locked=true -> content locked, symbology/transform unlocked
    act(() => {
      store.getState().setObjectsLocked(["bc_lock"], false);
    });
    expect((screen.getByTestId("ext-barcode-content") as HTMLTextAreaElement).disabled).toBe(true);
    expect((screen.getByTestId("ext-barcode-insert-field") as HTMLSelectElement).disabled).toBe(
      true,
    );
    expect((screen.getByTestId("ext-barcode-symbology") as HTMLSelectElement).disabled).toBe(false);
    expect((screen.getByTestId("ext-pos-x") as HTMLInputElement).disabled).toBe(false);
  });
});

describe("P-13: group inspector rotation resets across groups and syncs on ±90° buttons", () => {
  it("syncs rotation input on ±90° clicks and resets cleanly when switching between groups", async () => {
    const store = createStore("full_color");
    const doc = store.getState().document;
    for (const id of ["g1_a", "g1_b", "g2_a", "g2_b"]) {
      store.getState().addObject(
        createUnifiedObject("text", doc, {
          id,
          x_mm: 10,
          y_mm: 10,
          width_mm: 15,
          height_mm: 8,
          rotation_deg: 0,
        }),
      );
    }
    const g1Res = store.getState().createGroup(["g1_a", "g1_b"], { name: "Group 1" });
    const g2Res = store.getState().createGroup(["g2_a", "g2_b"], { name: "Group 2" });
    expect(g1Res.ok && g2Res.ok).toBe(true);
    if (!g1Res.ok || !g2Res.ok) return;
    const g1Id = g1Res.value.id;
    const g2Id = g2Res.value.id;

    store.getState().selectGroup(g1Id);
    render(<UnifiedExtendedInspector store={store} {...ENV} />);
    // Panels load on demand: wait for the first control before querying.
    await screen.findByTestId("ext-group-rotation");

    const rotInput = () => screen.getByTestId("ext-group-rotation") as HTMLInputElement;
    expect(rotInput().value).toBe("0");

    // Enter 45 on group 1
    fireEvent.focus(rotInput());
    fireEvent.change(rotInput(), { target: { value: "45" } });
    fireEvent.blur(rotInput());
    expect(store.getState().document.objects.find((o) => o.id === "g1_a")?.rotation_deg).toBe(45);
    expect(rotInput().value).toBe("45");

    // Click +90° -> rotation input must update to 135
    fireEvent.click(screen.getByTestId("ext-group-rotate-right"));
    expect(store.getState().document.objects.find((o) => o.id === "g1_a")?.rotation_deg).toBe(135);
    expect(rotInput().value).toBe("135");

    // Click -90° -> rotation input must update back to 45
    fireEvent.click(screen.getByTestId("ext-group-rotate-left"));
    expect(store.getState().document.objects.find((o) => o.id === "g1_a")?.rotation_deg).toBe(45);
    expect(rotInput().value).toBe("45");

    // Switch to group 2 -> rotation input must reset to 0, and typing 45 must rotate group 2 by 45°
    act(() => {
      store.getState().selectGroup(g2Id);
    });
    expect(rotInput().value).toBe("0");

    fireEvent.focus(rotInput());
    fireEvent.change(rotInput(), { target: { value: "45" } });
    fireEvent.blur(rotInput());
    expect(store.getState().document.objects.find((o) => o.id === "g2_a")?.rotation_deg).toBe(45);
    expect(store.getState().document.objects.find((o) => o.id === "g2_b")?.rotation_deg).toBe(45);
  });
});

describe("P-15: table cell datetime format input can be cleared and rewritten", () => {
  it("allows clearing and rewriting dt_format inside TableCellEditor", async () => {
    const store = createStore("monochrome");
    store.getState().addTable({ id: "tbl_dt", rows: 1, columns: 1 });
    store.getState().selectTable("tbl_dt", { row: 0, col: 0 });
    render(<UnifiedExtendedInspector store={store} {...ENV} />);
    // Panels load on demand: wait for the first control before querying.
    await screen.findByTestId("ext-table-cell-kind-datetime");

    fireEvent.click(screen.getByTestId("ext-table-cell-kind-datetime"));
    const input = () => screen.getByTestId("ext-table-cell-dt-format") as HTMLInputElement;
    expect(input().value).toBe("YYYY-MM-DD");

    fireEvent.focus(input());
    fireEvent.change(input(), { target: { value: "" } });
    expect(input().value).toBe("");

    fireEvent.change(input(), { target: { value: "MM/DD" } });
    expect(store.getState().document.table_groups[0]?.cells[0]?.datetime?.dt_format).toBe("MM/DD");
    expect(input().value).toBe("MM/DD");

    fireEvent.change(input(), { target: { value: "" } });
    fireEvent.blur(input());
    expect(input().value).toBe("MM/DD");
  });
});

describe("P-23: single-object fit-to-print-area in extended inspectors", () => {
  it("fits a barcode to the safe print area and supports onFitToPrintArea override", async () => {
    const store = createStore("monochrome");
    store.getState().updateCanvas({
      width_mm: 50,
      height_mm: 20,
      margins_mm: { top: 2, right: 2, bottom: 2, left: 2 },
    });
    const res = store.getState().createAndAddObject("barcode", {
      id: "bc_fit",
      x_mm: 5,
      y_mm: 5,
      width_mm: 18,
      height_mm: 8,
    });
    expect(res.ok).toBe(true);
    store.getState().selectObject("bc_fit");

    const { rerender } = render(<UnifiedExtendedInspector store={store} {...ENV} />);
    // Panels load on demand: wait for the first control before querying.
    await screen.findByTestId("ext-fit-print-area");
    fireEvent.click(screen.getByTestId("ext-fit-print-area"));
    const bc = store.getState().document.objects.find((o) => o.id === "bc_fit");
    expect(bc?.x_mm).toBeGreaterThanOrEqual(2);
    expect(bc?.y_mm).toBeGreaterThanOrEqual(2);
    expect(bc?.width_mm).toBeLessThanOrEqual(46);
    expect(bc?.height_mm).toBeLessThanOrEqual(16);
    expect((bc?.x_mm ?? 0) + (bc?.width_mm ?? 0) / 2).toBeCloseTo(25, 2);
    expect((bc?.y_mm ?? 0) + (bc?.height_mm ?? 0) / 2).toBeCloseTo(10, 2);
    expect(bc?.width_mm).toBeGreaterThan(36);
    expect(bc?.height_mm).toBeGreaterThan(14);

    const onFit = vi.fn();
    rerender(<UnifiedExtendedInspector store={store} {...ENV} onFitToPrintArea={onFit} />);
    fireEvent.click(screen.getByTestId("ext-fit-print-area"));
    expect(onFit).toHaveBeenCalledWith("bc_fit");
  });
});
