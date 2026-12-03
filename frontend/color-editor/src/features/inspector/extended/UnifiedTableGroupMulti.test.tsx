// @vitest-environment happy-dom
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import {
  createDefaultUnifiedDocument,
  type UnifiedColorMode,
  type UnifiedTableGroup,
  type UnifiedTextObject,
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

function createStoreWithMode(colorMode: UnifiedColorMode): UnifiedEditorStoreApi {
  const doc = createDefaultUnifiedDocument();
  doc.color_mode = colorMode;
  doc.canvas.width_mm = 80;
  doc.canvas.height_mm = 40;
  doc.canvas.dpi = 300;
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

const SAMPLE_ENV: ExtendedInspectorEnv = {
  barcodeTypes: MOCK_BARCODE_CATALOG,
  unit: "mm",
  symbolLibrary: null,
  dataContext: {
    fields: ["sku", "batch_days"],
    row: { sku: "SKU-001", batch_days: "3" },
    now: new Date(2026, 4, 15, 10, 30, 0),
  },
};

describe("UnifiedTableInspector", () => {
  it("supports row/col resize, lock guards, 6 border presets with single undo, regional borders, and color gating", async () => {
    const store = createStoreWithMode("bicolor_black_red");
    const added = store.getState().addTable({
      id: "tbl_1",
      rows: 2,
      columns: 2,
      width_mm: 50,
      height_mm: 20,
    });
    expect(added.ok).toBe(true);
    store.getState().selectTable("tbl_1");

    const { container } = render(<UnifiedExtendedInspector store={store} {...SAMPLE_ENV} />);
    expect(await screen.findByTestId("inspector-extended-table")).toBeTruthy();
    assertOnlyToggleSwitches(container);

    // Add row & add col
    fireEvent.click(screen.getByTestId("ext-table-row-inc"));
    fireEvent.click(screen.getByTestId("ext-table-col-inc"));
    let tbl = store.getState().document.table_groups[0] as UnifiedTableGroup;
    expect(tbl.rows).toBe(3);
    expect(tbl.columns).toBe(3);

    // Locking both table size and cell size disables row/col steppers (prevents throw)
    fireEvent.click(screen.getByTestId("ext-table-lock-size"));
    fireEvent.click(screen.getByTestId("ext-table-lock-cell-size"));
    expect((screen.getByTestId("ext-table-row-inc") as HTMLButtonElement).disabled).toBe(true);
    expect((screen.getByTestId("ext-table-col-inc") as HTMLButtonElement).disabled).toBe(true);
    fireEvent.click(screen.getByTestId("ext-table-lock-cell-size"));
    fireEvent.click(screen.getByTestId("ext-table-lock-size"));

    // All 6 border presets render; applying outer_solid_inner_dash commits as 1 undo step
    const beforePast = store.getState().past.length;
    fireEvent.click(screen.getByTestId("ext-table-preset-outer_solid_inner_dash"));
    tbl = store.getState().document.table_groups[0] as UnifiedTableGroup;
    expect(tbl.borders?.outer?.style).toBe("solid");
    expect(tbl.borders?.outer?.width_mm).toBe(0.3);
    expect(tbl.borders?.inner_h?.style).toBe("dash");
    expect(tbl.borders?.inner_h?.width_mm).toBe(0.2);
    expect(tbl.borders?.inner_v?.style).toBe("dash");
    expect(tbl.borders?.inner_v?.width_mm).toBe(0.2);
    expect(tbl.line_style).toBe("solid");
    expect(tbl.line_width_mm).toBe(0.3);
    expect(store.getState().past.length).toBe(beforePast + 1);

    act(() => {
      store.getState().undo();
    });
    expect(store.getState().document.table_groups[0]?.borders?.inner_h?.style).not.toBe("dash");

    // Regional border style & bicolor color (3 swatches)
    fireEvent.change(screen.getByTestId("ext-table-border-outer-style"), {
      target: { value: "dot" },
    });
    const outerColor = screen.getByTestId("ext-table-border-outer-color");
    expect(outerColor.querySelectorAll("button").length).toBe(3);
    const outerRed = outerColor.querySelector('button[data-swatch="#D62828"]');
    expect(outerRed).toBeTruthy();
    if (outerRed) fireEvent.click(outerRed);
    tbl = store.getState().document.table_groups[0] as UnifiedTableGroup;
    expect(tbl.borders?.outer?.style).toBe("dot");
    expect(tbl.borders?.outer?.color).toBe("#D62828");

    // Monochrome hides all border color pickers
    cleanup();
    const monoStore = createStoreWithMode("monochrome");
    monoStore.getState().addTable({ id: "tbl_m" });
    monoStore.getState().selectTable("tbl_m");
    render(<UnifiedExtendedInspector store={monoStore} {...SAMPLE_ENV} />);
    expect(screen.queryByTestId("ext-table-border-outer-color")).toBeNull();
    expect(screen.queryByTestId("ext-table-uniform-color")).toBeNull();
  });

  it("supports cell merge/split and all 4 cell content editors (text, barcode, image, datetime)", async () => {
    const store = createStoreWithMode("full_color");
    store.getState().addTable({
      id: "tbl_c",
      rows: 2,
      columns: 2,
      width_mm: 60,
      height_mm: 24,
    });
    store.getState().selectTable("tbl_c", { row: 0, col: 0 });

    const onUploadCellImage = vi.fn().mockResolvedValue({ asset_id: "asset_cell_1" });
    const onCropCellImage = vi.fn();
    const { container } = render(
      <UnifiedExtendedInspector
        store={store}
        {...SAMPLE_ENV}
        onUploadCellImage={onUploadCellImage}
        onCropCellImage={onCropCellImage}
      />,
    );

    // Multi-cell Shift+click selection -> Merge -> Split
    fireEvent.click(await screen.findByTestId("ext-table-cell-0-0"));
    fireEvent.click(screen.getByTestId("ext-table-cell-0-1"), { shiftKey: true });
    fireEvent.click(screen.getByTestId("ext-table-merge-btn"));
    let cell00 = store
      .getState()
      .document.table_groups[0]?.cells.find((c) => c.row === 0 && c.col === 0);
    expect(cell00?.colspan).toBe(2);

    fireEvent.click(screen.getByTestId("ext-table-split-btn"));
    cell00 = store
      .getState()
      .document.table_groups[0]?.cells.find((c) => c.row === 0 && c.col === 0);
    expect(cell00?.colspan).toBe(1);

    // 1) Text cell editor + field insert
    fireEvent.change(screen.getByTestId("ext-table-cell-text-input"), {
      target: { value: "名称：" },
    });
    fireEvent.change(screen.getByTestId("ext-table-cell-insert-field"), {
      target: { value: "sku" },
    });
    cell00 = store
      .getState()
      .document.table_groups[0]?.cells.find((c) => c.row === 0 && c.col === 0);
    expect(cell00?.text).toBe("名称：{{sku}}");

    // 2) Barcode cell editor with dynamic catalog option
    fireEvent.click(screen.getByTestId("ext-table-cell-kind-barcode"));
    expect(screen.getByTestId("ext-table-cell-barcode-editor")).toBeTruthy();
    fireEvent.change(screen.getByTestId("ext-cell-bc-symbology"), {
      target: { value: "QR_CODE" },
    });
    fireEvent.change(screen.getByTestId("ext-cell-bc-opt-qr_ec_level"), {
      target: { value: "Q" },
    });
    cell00 = store
      .getState()
      .document.table_groups[0]?.cells.find((c) => c.row === 0 && c.col === 0);
    expect(cell00?.kind).toBe("barcode");
    expect(cell00?.barcode?.symbology).toBe("QR_CODE");
    expect(cell00?.barcode?.options?.qr_ec_level).toBe("Q");

    // 3) Image cell editor (pending image state -> upload -> fit/flip/transparent ToggleSwitches -> clear)
    fireEvent.click(screen.getByTestId("ext-table-cell-kind-image"));
    expect(screen.getByTestId("ext-table-cell-image-editor")).toBeTruthy();
    const fileInput = screen.getByTestId("ext-table-cell-image-file") as HTMLInputElement;
    const mockFile = new File(["png"], "demo.png", { type: "image/png" });
    fireEvent.change(fileInput, { target: { files: [mockFile] } });
    await waitFor(() => {
      const updated = store
        .getState()
        .document.table_groups[0]?.cells.find((c) => c.row === 0 && c.col === 0);
      expect(updated?.kind).toBe("image");
      expect(updated?.image?.asset_id).toBe("asset_cell_1");
    });
    fireEvent.change(screen.getByTestId("ext-table-cell-image-fit"), {
      target: { value: "cover" },
    });
    fireEvent.click(screen.getByTestId("ext-table-cell-image-transparent"));
    fireEvent.click(screen.getByTestId("ext-table-cell-image-flip-x"));
    cell00 = store
      .getState()
      .document.table_groups[0]?.cells.find((c) => c.row === 0 && c.col === 0);
    expect(cell00?.image).toMatchObject({ fit: "cover", transparent_bg: true, flip_x: true });
    assertOnlyToggleSwitches(container);

    fireEvent.click(screen.getByTestId("ext-table-cell-image-crop"));
    expect(onCropCellImage).toHaveBeenCalledTimes(1);
    fireEvent.click(screen.getByTestId("ext-table-cell-image-clear"));
    cell00 = store
      .getState()
      .document.table_groups[0]?.cells.find((c) => c.row === 0 && c.col === 0);
    expect(cell00?.kind).toBe("text");

    // 4) DateTime cell editor
    fireEvent.click(screen.getByTestId("ext-table-cell-kind-datetime"));
    expect(screen.getByTestId("ext-table-cell-datetime-editor")).toBeTruthy();
    expect(screen.getByTestId("ext-table-cell-dt-preview").textContent).toBeTruthy();
    fireEvent.change(screen.getByTestId("ext-table-cell-dt-mode"), {
      target: { value: "manual" },
    });
    fireEvent.click(screen.getByTestId("ext-table-cell-dt-now"));
    const halfWidthSwitch = screen.getByTestId("ext-table-cell-dt-half-width");
    expect(halfWidthSwitch.getAttribute("aria-checked")).toBe("true");
    fireEvent.click(halfWidthSwitch);
    const offsetSection = screen.getByTestId("ext-table-cell-dt-offset-section");
    const toggleBtn = offsetSection.querySelector("button");
    expect(toggleBtn).toBeTruthy();
    if (toggleBtn) fireEvent.click(toggleBtn);
    fireEvent.change(screen.getByTestId("ext-table-cell-dt-offset-field"), {
      target: { value: "batch_days" },
    });
    cell00 = store
      .getState()
      .document.table_groups[0]?.cells.find((c) => c.row === 0 && c.col === 0);
    expect(cell00?.kind).toBe("datetime");
    expect(cell00?.datetime?.dt_update_mode).toBe("manual");
    expect(cell00?.datetime?.dt_half_width).toBe(false);
    expect(cell00?.datetime?.dt_offset_field).toBe("batch_days");
    assertOnlyToggleSwitches(container);

    // Expand "More" section -> toggle visibility/lock -> delete table
    const moreSection = screen.getByTestId("ext-table-more-section");
    const moreToggle = moreSection.querySelector("button");
    expect(moreToggle).toBeTruthy();
    if (moreToggle) fireEvent.click(moreToggle);
    assertOnlyToggleSwitches(container);
    fireEvent.click(screen.getByTestId("ext-table-delete-btn"));
    expect(store.getState().document.table_groups.length).toBe(0);
  });
});

describe("UnifiedGroupMultiInspector & UnifiedExtendedInspector router", () => {
  it("operates single-group actions and hides flip when a barcode is inside the group", async () => {
    const store = createStoreWithMode("full_color");
    const txt = createUnifiedObject("text", store.getState().document, {
      id: "t1",
      x_mm: 10,
      y_mm: 8,
      width_mm: 20,
      height_mm: 8,
    });
    const bc = createUnifiedObject("barcode", store.getState().document, {
      id: "b1",
      x_mm: 10,
      y_mm: 18,
      width_mm: 24,
      height_mm: 12,
    });
    store.getState().addObject(txt);
    store.getState().addObject(bc);
    const created = store.getState().createGroup(["t1", "b1"], { name: "标签组" });
    expect(created.ok).toBe(true);
    const groupId = store.getState().document.groups[0]?.id;
    expect(groupId).toBeTruthy();
    if (!groupId) return;
    store.getState().selectGroup(groupId);

    const { container } = render(<UnifiedExtendedInspector store={store} {...SAMPLE_ENV} />);
    expect(await screen.findByTestId("inspector-extended-group")).toBeTruthy();
    expect(screen.getByTestId("ext-group-member-count").textContent).toContain("2");
    expect(screen.queryByTestId("ext-group-flip-x")).toBeNull();
    assertOnlyToggleSwitches(container);

    // Rename & toggle locked via ToggleSwitch
    const groupNameInput = screen.getByTestId("ext-group-name");
    fireEvent.focus(groupNameInput);
    fireEvent.change(groupNameInput, { target: { value: "条码组" } });
    fireEvent.blur(groupNameInput);
    expect(store.getState().document.groups[0]?.name).toBe("条码组");
    fireEvent.click(screen.getByTestId("ext-group-toggle-locked"));
    expect(store.getState().document.groups[0]?.locked).toBe(true);
    fireEvent.click(screen.getByTestId("ext-group-toggle-locked"));

    // Rotate 90 & enter group edit
    fireEvent.click(screen.getByTestId("ext-group-rotate-right"));
    expect(store.getState().document.objects[0]?.rotation_deg).toBe(90);
    fireEvent.click(screen.getByTestId("ext-group-enter-edit"));
    expect(store.getState().editingGroupId).toBe(groupId);

    // Re-select group & ungroup
    act(() => {
      store.getState().selectGroup(groupId);
    });
    fireEvent.click(screen.getByTestId("ext-group-ungroup"));
    expect(store.getState().document.groups.length).toBe(0);
  });

  it("operates multi-select align, distribute, equal size, fit area, batch ToggleSwitches, and content linking", async () => {
    const store = createStoreWithMode("full_color");
    const t1 = createUnifiedObject("text", store.getState().document, {
      id: "m1",
      content: "A",
      x_mm: 5,
      y_mm: 5,
      width_mm: 15,
      height_mm: 8,
    });
    const t2 = createUnifiedObject("text", store.getState().document, {
      id: "m2",
      content: "B",
      x_mm: 30,
      y_mm: 10,
      width_mm: 20,
      height_mm: 10,
    });
    const t3 = createUnifiedObject("text", store.getState().document, {
      id: "m3",
      content: "C",
      x_mm: 55,
      y_mm: 14,
      width_mm: 12,
      height_mm: 6,
    });
    store.getState().addObject(t1);
    store.getState().addObject(t2);
    store.getState().addObject(t3);
    store.getState().setSelectedIds(["m1", "m2"]);

    const { container } = render(<UnifiedExtendedInspector store={store} {...SAMPLE_ENV} />);
    expect(await screen.findByTestId("inspector-extended-multi")).toBeTruthy();
    expect((screen.getByTestId("ext-multi-dist-h") as HTMLButtonElement).disabled).toBe(true);
    assertOnlyToggleSwitches(container);

    // Select 3 objects -> distribute enabled
    act(() => {
      store.getState().setSelectedIds(["m1", "m2", "m3"]);
    });
    expect((screen.getByTestId("ext-multi-dist-h") as HTMLButtonElement).disabled).toBe(false);

    // Align target + align left + equal width + fit print area
    fireEvent.click(screen.getByTestId("ext-multi-target-canvas"));
    fireEvent.click(screen.getByTestId("ext-multi-align-left"));
    expect(store.getState().document.objects[0]?.x_mm).toBe(0);

    fireEvent.click(screen.getByTestId("ext-multi-equal-w"));
    expect(store.getState().document.objects[1]?.width_mm).toBe(
      store.getState().document.objects[0]?.width_mm,
    );

    fireEvent.click(screen.getByTestId("ext-multi-fit-area"));

    // Content link & unlink
    fireEvent.click(screen.getByTestId("ext-multi-link-btn"));
    const linkId = (store.getState().document.objects[0] as UnifiedTextObject).link_id;
    expect(linkId).toBeTruthy();
    expect((store.getState().document.objects[1] as UnifiedTextObject).link_id).toBe(linkId);
    fireEvent.click(screen.getByTestId("ext-multi-unlink-btn"));
    expect((store.getState().document.objects[0] as UnifiedTextObject).link_id).toBeNull();

    // Batch locked ToggleSwitch
    fireEvent.click(screen.getByTestId("ext-multi-toggle-locked"));
    expect(store.getState().document.objects.every((o) => o.locked)).toBe(true);
    fireEvent.click(screen.getByTestId("ext-multi-toggle-locked"));

    // Group from multi-select
    fireEvent.click(screen.getByTestId("ext-multi-group-btn"));
    expect(store.getState().document.groups.length).toBe(1);
  });

  it("routes all 7 extended targets via selectUnifiedInspectorTarget and returns null for core targets", async () => {
    const store = createStoreWithMode("full_color");
    const doc = store.getState().document;
    const objs = [
      createUnifiedObject("text", doc, { id: "r_txt" }),
      createUnifiedObject("barcode", doc, { id: "r_bc" }),
      createUnifiedObject("symbol", doc, { id: "r_sym" }),
      createUnifiedObject("sticker", doc, { id: "r_stk", sticker_id: "nature-leaf" }),
      createUnifiedObject("frame", doc, { id: "r_frm" }),
    ];
    for (const o of objs) store.getState().addObject(o);
    store.getState().addTable({ id: "r_tbl" });
    store.getState().clearSelection();

    const { container } = render(<UnifiedExtendedInspector store={store} {...SAMPLE_ENV} />);

    // Page target -> null
    expect(container.firstChild).toBeNull();

    // Text (core target) -> null
    act(() => store.getState().selectObject("r_txt"));
    expect(container.firstChild).toBeNull();

    // Barcode / Symbol / Sticker / Frame / Table / Multi / Group
    act(() => store.getState().selectObject("r_bc"));
    expect(await screen.findByTestId("inspector-extended-barcode")).toBeTruthy();

    act(() => store.getState().selectObject("r_sym"));
    expect(await screen.findByTestId("inspector-extended-symbol")).toBeTruthy();

    act(() => store.getState().selectObject("r_stk"));
    expect(await screen.findByTestId("inspector-extended-sticker")).toBeTruthy();

    act(() => store.getState().selectObject("r_frm"));
    expect(await screen.findByTestId("inspector-extended-frame")).toBeTruthy();

    act(() => store.getState().selectTable("r_tbl"));
    expect(await screen.findByTestId("inspector-extended-table")).toBeTruthy();

    act(() => store.getState().setSelectedIds(["r_txt", "r_bc"]));
    expect(await screen.findByTestId("inspector-extended-multi")).toBeTruthy();

    act(() => {
      store.getState().createGroup(["r_txt", "r_bc"]);
      const gid = store.getState().document.groups[0]?.id;
      if (gid) store.getState().selectGroup(gid);
    });
    expect(await screen.findByTestId("inspector-extended-group")).toBeTruthy();
  });
});
