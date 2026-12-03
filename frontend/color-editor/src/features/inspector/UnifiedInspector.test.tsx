// @vitest-environment happy-dom
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { createDefaultUnifiedDocument, type UnifiedColorMode } from "../../model/index.ts";
import {
  createUnifiedEditorStore,
  createUnifiedObject,
  type UnifiedEditorStoreApi,
} from "../../store/index.ts";
import { MOCK_BARCODE_CATALOG } from "./extended/extended-test-fixtures.ts";
import {
  UNIFIED_INSPECTOR_STATES,
  UnifiedInspector,
  type UnifiedInspectorStateKind,
} from "./UnifiedInspector.tsx";

afterEach(() => {
  cleanup();
});

function createStore(colorMode: UnifiedColorMode = "full_color"): UnifiedEditorStoreApi {
  const doc = createDefaultUnifiedDocument({
    colorMode,
    widthMm: 80,
    heightMm: 40,
    dpi: 300,
  });
  return createUnifiedEditorStore(doc);
}

function assertOnlyToggleSwitches(container: HTMLElement): void {
  expect(container.querySelectorAll('input[type="checkbox"]').length).toBe(0);
  const switches = container.querySelectorAll('button[role="switch"]');
  for (const btn of switches) {
    const row = btn.parentElement;
    expect(row).toBeTruthy();
    const children = Array.from(row?.children ?? []);
    expect(children.indexOf(btn)).toBeGreaterThan(0);
  }
}

describe("UnifiedInspector", () => {
  it("accurately routes all 14 inspector states across core, extended, and print quick settings", async () => {
    const store = createStore("full_color");
    const doc = store.getState().document;
    const objects = [
      createUnifiedObject("text", doc, { id: "obj_text", content: "Hello" }),
      createUnifiedObject("datetime", doc, { id: "obj_dt" }),
      createUnifiedObject("image", doc, {
        id: "obj_img",
        asset_id: "img-1",
        natural_width: 400,
        natural_height: 200,
      }),
      createUnifiedObject("shape", doc, { id: "obj_shape" }),
      createUnifiedObject("line", doc, { id: "obj_line" }),
      createUnifiedObject("barcode", doc, { id: "obj_bc", symbology: "CODE_128", content: "1234" }),
      createUnifiedObject("symbol", doc, { id: "obj_sym", symbol_id: "arrow-right" }),
      createUnifiedObject("sticker", doc, { id: "obj_stk", sticker_id: "nature-leaf" }),
      createUnifiedObject("frame", doc, { id: "obj_frm", frame_id: "rounded" }),
    ];
    for (const obj of objects) {
      expect(store.getState().addObject(obj).ok).toBe(true);
    }
    expect(store.getState().addTable({ id: "tbl_1", rows: 2, columns: 2 }).ok).toBe(true);
    expect(store.getState().createGroup(["obj_text", "obj_shape"], { name: "Group A" }).ok).toBe(
      true,
    );
    const groupId = store.getState().document.groups[0]?.id;
    expect(groupId).toBeTruthy();
    if (!groupId) return;
    store.getState().clearSelection();

    const { container, rerender } = render(
      <UnifiedInspector
        store={store}
        barcodeTypes={MOCK_BARCODE_CATALOG}
        dataFields={["sku", "batch"]}
        deviceContext={{ deviceName: "VC-500W", supplySummary: "50 mm 彩色卷" }}
      />,
    );

    const visitedStates = new Set<UnifiedInspectorStateKind>();

    const checkState = async (
      expectedState: UnifiedInspectorStateKind,
      expectedPanelTestId: string,
    ) => {
      const root = screen.getByTestId("unified-inspector");
      expect(root.getAttribute("data-inspector-target")).toBe(expectedState);
      expect(await screen.findByTestId(expectedPanelTestId)).toBeTruthy();
      assertOnlyToggleSwitches(container);
      visitedStates.add(expectedState);
    };

    // 1. Page
    await checkState("page", "unified-inspector-page");

    // 2-6. Core single-object panels
    act(() => store.getState().selectObject("obj_text"));
    await checkState("text", "unified-inspector-text");

    act(() => store.getState().selectObject("obj_dt"));
    await checkState("datetime", "unified-inspector-datetime");

    act(() => store.getState().selectObject("obj_img"));
    await checkState("image", "unified-inspector-image");

    act(() => store.getState().selectObject("obj_shape"));
    await checkState("shape", "unified-inspector-shape");

    act(() => store.getState().selectObject("obj_line"));
    await checkState("line", "unified-inspector-line");

    // 7-13. Extended panels
    act(() => store.getState().selectObject("obj_bc"));
    await checkState("barcode", "inspector-extended-barcode");

    act(() => store.getState().selectObject("obj_sym"));
    await checkState("symbol", "inspector-extended-symbol");

    act(() => store.getState().selectObject("obj_stk"));
    await checkState("sticker", "inspector-extended-sticker");

    act(() => store.getState().selectObject("obj_frm"));
    await checkState("frame", "inspector-extended-frame");

    act(() => store.getState().selectTable("tbl_1"));
    await checkState("table", "inspector-extended-table");

    act(() => store.getState().selectGroup(groupId));
    await checkState("group", "inspector-extended-group");

    act(() => store.getState().setSelectedIds(["obj_bc", "obj_sym"]));
    await checkState("multi", "inspector-extended-multi");

    // 14. Print quick settings state
    rerender(
      <UnifiedInspector
        store={store}
        overrideMode="print"
        barcodeTypes={MOCK_BARCODE_CATALOG}
        deviceContext={{ deviceName: "VC-500W", supplySummary: "50 mm 彩色卷" }}
      />,
    );
    await checkState("print", "inspector-unified-print");

    expect(visitedStates.size).toBe(UNIFIED_INSPECTOR_STATES.length);
    for (const state of UNIFIED_INSPECTOR_STATES) {
      expect(visitedStates.has(state)).toBe(true);
    }
  });

  it("shares unit toggles between core page inspector and extended panels", async () => {
    const store = createStore("bicolor_black_red");
    const frame = createUnifiedObject("frame", store.getState().document, {
      id: "frm_u",
      frame_id: "rounded",
      x_mm: 25.4,
      y_mm: 0,
      width_mm: 25.4,
      height_mm: 12.7,
    });
    store.getState().addObject(frame);
    store.getState().clearSelection();

    render(<UnifiedInspector store={store} />);
    expect(screen.getByTestId("unified-inspector-page")).toBeTruthy();

    // Switch page length unit from mm to in
    fireEvent.click(screen.getByTestId("unified-page-unit-in"));

    // Select extended frame object -> X field should display in inches (25.4 mm == 1 in)
    act(() => store.getState().selectObject("frm_u"));
    const xInput = (await screen.findByTestId("ext-pos-x")) as HTMLInputElement;
    expect(Number(xInput.value)).toBeCloseTo(1, 2);
  });

  it("gates print quick settings by color mode and supports custom renderPrintPanel slot", () => {
    const onOpenPrintDialog = vi.fn();
    const onExitPrintMode = vi.fn();
    const fullStore = createStore("full_color");

    const { container, rerender } = render(
      <UnifiedInspector
        store={fullStore}
        overrideMode="print"
        printSummary={{
          deviceName: "VC-500W",
          supplySummary: "50 mm 全彩",
          pageCount: 3,
          copies: 2,
        }}
        onExitPrintMode={onExitPrintMode}
        onOpenPrintDialog={onOpenPrintDialog}
      />,
    );

    assertOnlyToggleSwitches(container);
    expect(screen.getByTestId("unified-print-color-tune")).toBeTruthy();
    expect(screen.getByTestId("unified-print-cut-half")).toBeTruthy();

    fireEvent.click(screen.getByTestId("unified-print-mirror"));
    expect(fullStore.getState().document.mirror_output).toBe(true);

    fireEvent.click(screen.getByTestId("unified-print-cut-half"));
    expect(fullStore.getState().document.print_prefs.cut_mode).toBe("half");

    fireEvent.click(screen.getByTestId("unified-print-mode-color"));
    expect(fullStore.getState().document.print_prefs.mode).toBe("color");

    fireEvent.click(screen.getByTestId("unified-print-open-dialog"));
    expect(onOpenPrintDialog).toHaveBeenCalledTimes(1);

    fireEvent.click(screen.getByTestId("unified-print-back"));
    expect(onExitPrintMode).toHaveBeenCalledTimes(1);

    // Bicolor mode hides half-cut and full-color tuning
    const biStore = createStore("bicolor_black_red");
    rerender(<UnifiedInspector store={biStore} overrideMode="print" />);
    expect(screen.queryByTestId("unified-print-cut-half")).toBeNull();
    expect(screen.queryByTestId("unified-print-color-tune")).toBeNull();

    // Custom print slot override
    rerender(
      <UnifiedInspector
        store={biStore}
        overrideMode="print"
        renderPrintPanel={() => <div data-testid="custom-print-slot">custom</div>}
      />,
    );
    expect(screen.getByTestId("custom-print-slot")).toBeTruthy();
  });
});
