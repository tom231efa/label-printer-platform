// @vitest-environment happy-dom
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import {
  createDefaultUnifiedDocument,
  type UnifiedBarcodeObject,
  type UnifiedDateTimeObject,
  type UnifiedImageObject,
  type UnifiedLineObject,
  type UnifiedShapeObject,
  type UnifiedTextObject,
} from "../../../model/index.ts";
import { createUnifiedEditorStore } from "../../../store/index.ts";
import {
  UnifiedDateTimeInspector,
  UnifiedImageInspector,
  UnifiedLineInspector,
  UnifiedShapeInspector,
  UnifiedTextInspector,
} from "./index.ts";

afterEach(() => {
  cleanup();
});

describe("P-06: orthogonal position lock (locked) and content lock (edit_locked) in core inspectors", () => {
  it("allows editing text content and toggling edit_locked when only position-locked, and keeps transform editable when only edit_locked", () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "monochrome" }),
    );
    const created = store.getState().createAndAddObject("text", {
      content: "Initial",
      locked: true,
      edit_locked: false,
    });
    expect(created.ok).toBe(true);
    if (!created.ok) return;
    const id = created.value.id;
    const getText = () =>
      store.getState().document.objects.find((o) => o.id === id) as UnifiedTextObject;

    const { rerender } = render(
      <UnifiedTextInspector
        store={store}
        object={getText()}
        colorMode="monochrome"
        dataFields={["SKU"]}
      />,
    );

    // Position locked, content unlocked: content + field insert + edit_locked toggle stay enabled
    const contentEl = screen.getByTestId("unified-text-content") as HTMLTextAreaElement;
    const fieldSelect = screen.getByTestId("unified-text-field-select") as HTMLSelectElement;
    expect(contentEl.disabled).toBe(false);
    expect(fieldSelect.disabled).toBe(false);
    expect((screen.getByTestId("unified-pos-x") as HTMLInputElement).disabled).toBe(true);
    expect((screen.getByTestId("unified-text-font") as HTMLSelectElement).disabled).toBe(true);

    fireEvent.change(contentEl, { target: { value: "Updated While Locked" } });
    expect(getText().content).toBe("Updated While Locked");

    // Expand object meta section and toggle edit_locked while locked=true
    const metaToggle = screen
      .getByTestId("unified-common-meta")
      .querySelector("button[aria-expanded]");
    fireEvent.click(metaToggle as HTMLElement);
    const editLockSwitch = screen.getByTestId("unified-obj-edit-locked") as HTMLButtonElement;
    expect(editLockSwitch.disabled).toBe(false);
    fireEvent.click(editLockSwitch);
    expect(getText().edit_locked).toBe(true);

    // Now unlock position while keeping edit_locked=true: content locked, transform & typography unlocked
    act(() => {
      store.getState().setObjectsLocked([id], false);
    });
    rerender(
      <UnifiedTextInspector
        store={store}
        object={getText()}
        colorMode="monochrome"
        dataFields={["SKU"]}
      />,
    );
    expect((screen.getByTestId("unified-text-content") as HTMLTextAreaElement).disabled).toBe(true);
    expect((screen.getByTestId("unified-text-field-select") as HTMLSelectElement).disabled).toBe(
      true,
    );
    expect((screen.getByTestId("unified-pos-x") as HTMLInputElement).disabled).toBe(false);
    expect((screen.getByTestId("unified-text-font") as HTMLSelectElement).disabled).toBe(false);
    expect((screen.getByTestId("unified-text-bold") as HTMLButtonElement).disabled).toBe(false);
  });

  it("separates datetime content controls (preset/format/fixed value/set now) from position lock", () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "monochrome" }),
    );
    const created = store.getState().createAndAddObject("datetime", {
      dt_format: "YYYY-MM-DD",
      dt_update_mode: "manual",
      dt_fixed_value: "2026-12-01T08:00:00",
      locked: true,
      edit_locked: false,
    });
    expect(created.ok).toBe(true);
    if (!created.ok) return;
    const id = created.value.id;
    const getDt = () =>
      store.getState().document.objects.find((o) => o.id === id) as UnifiedDateTimeObject;

    const refNow = new Date(2026, 11, 1, 12, 0, 0);
    const { rerender } = render(
      <UnifiedDateTimeInspector
        store={store}
        object={getDt()}
        colorMode="monochrome"
        referenceNow={refNow}
      />,
    );

    // Position locked, content unlocked
    expect((screen.getByTestId("unified-dt-preset") as HTMLSelectElement).disabled).toBe(false);
    expect((screen.getByTestId("unified-dt-format") as HTMLInputElement).disabled).toBe(false);
    expect((screen.getByTestId("unified-dt-fixed-value") as HTMLInputElement).disabled).toBe(false);
    expect((screen.getByTestId("unified-dt-set-now") as HTMLButtonElement).disabled).toBe(false);
    // Position-controlled settings stay locked
    expect((screen.getByTestId("unified-dt-update-mode") as HTMLSelectElement).disabled).toBe(true);
    expect((screen.getByTestId("unified-dt-half-width") as HTMLButtonElement).disabled).toBe(true);
    expect((screen.getByTestId("unified-pos-x") as HTMLInputElement).disabled).toBe(true);

    // Actually modify format and fixed timestamp while position-locked
    fireEvent.change(screen.getByTestId("unified-dt-preset"), { target: { value: "YYYY/MM/DD" } });
    expect(getDt().dt_format).toBe("YYYY/MM/DD");
    fireEvent.click(screen.getByTestId("unified-dt-set-now"));
    expect(getDt().dt_fixed_value).toContain("12:00:00");

    // Toggle edit_locked=true while locked=true, then unlock position
    const metaToggle = screen
      .getByTestId("unified-common-meta")
      .querySelector("button[aria-expanded]");
    fireEvent.click(metaToggle as HTMLElement);
    const editLockSwitch = screen.getByTestId("unified-obj-edit-locked") as HTMLButtonElement;
    expect(editLockSwitch.disabled).toBe(false);
    fireEvent.click(editLockSwitch);
    expect(getDt().edit_locked).toBe(true);

    act(() => {
      store.getState().setObjectsLocked([id], false);
    });
    rerender(
      <UnifiedDateTimeInspector
        store={store}
        object={getDt()}
        colorMode="monochrome"
        referenceNow={refNow}
      />,
    );
    expect((screen.getByTestId("unified-dt-preset") as HTMLSelectElement).disabled).toBe(true);
    expect((screen.getByTestId("unified-dt-format") as HTMLInputElement).disabled).toBe(true);
    expect((screen.getByTestId("unified-dt-fixed-value") as HTMLInputElement).disabled).toBe(true);
    expect((screen.getByTestId("unified-dt-set-now") as HTMLButtonElement).disabled).toBe(true);
    // Position & non-content settings remain editable
    expect((screen.getByTestId("unified-dt-update-mode") as HTMLSelectElement).disabled).toBe(
      false,
    );
    expect((screen.getByTestId("unified-dt-half-width") as HTMLButtonElement).disabled).toBe(false);
    expect((screen.getByTestId("unified-pos-x") as HTMLInputElement).disabled).toBe(false);
  });

  it("keeps meta controls enabled and hides edit_locked for image, shape, and line when position-locked", () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "monochrome" }),
    );
    const imgRes = store.getState().createAndAddObject("image", {
      asset_id: "img-lock",
      natural_width: 100,
      natural_height: 100,
      locked: true,
    });
    const shpRes = store.getState().createAndAddObject("shape", { locked: true });
    const lnRes = store.getState().createAndAddObject("line", { locked: true });
    expect(imgRes.ok && shpRes.ok && lnRes.ok).toBe(true);
    if (!imgRes.ok || !shpRes.ok || !lnRes.ok) return;

    const img = store
      .getState()
      .document.objects.find((o) => o.id === imgRes.value.id) as UnifiedImageObject;
    render(<UnifiedImageInspector store={store} object={img} colorMode="monochrome" />);
    expect((screen.getByTestId("unified-pos-x") as HTMLInputElement).disabled).toBe(true);
    fireEvent.click(
      screen
        .getByTestId("unified-common-meta")
        .querySelector("button[aria-expanded]") as HTMLElement,
    );
    expect(screen.queryByTestId("unified-obj-edit-locked")).toBeNull();
    expect((screen.getByTestId("unified-obj-locked") as HTMLButtonElement).disabled).toBe(false);
    cleanup();

    const shp = store
      .getState()
      .document.objects.find((o) => o.id === shpRes.value.id) as UnifiedShapeObject;
    render(<UnifiedShapeInspector store={store} object={shp} colorMode="monochrome" />);
    expect((screen.getByTestId("unified-pos-x") as HTMLInputElement).disabled).toBe(true);
    fireEvent.click(
      screen
        .getByTestId("unified-common-meta")
        .querySelector("button[aria-expanded]") as HTMLElement,
    );
    expect(screen.queryByTestId("unified-obj-edit-locked")).toBeNull();
    cleanup();

    const ln = store
      .getState()
      .document.objects.find((o) => o.id === lnRes.value.id) as UnifiedLineObject;
    render(<UnifiedLineInspector store={store} object={ln} colorMode="monochrome" />);
    expect((screen.getByTestId("unified-pos-x") as HTMLInputElement).disabled).toBe(true);
    fireEvent.click(
      screen
        .getByTestId("unified-common-meta")
        .querySelector("button[aria-expanded]") as HTMLElement,
    );
    expect(screen.queryByTestId("unified-obj-edit-locked")).toBeNull();
  });
});

describe("P-15: datetime custom format input can be cleared and rewritten", () => {
  it("allows clearing the format input, typing a new format, and restoring on empty blur", () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "monochrome" }),
    );
    const created = store.getState().createAndAddObject("datetime", { dt_format: "YYYY-MM-DD" });
    expect(created.ok).toBe(true);
    if (!created.ok) return;
    const id = created.value.id;
    const getDt = () =>
      store.getState().document.objects.find((o) => o.id === id) as UnifiedDateTimeObject;

    const { rerender } = render(
      <UnifiedDateTimeInspector store={store} object={getDt()} colorMode="monochrome" />,
    );

    const input = () => screen.getByTestId("unified-dt-format") as HTMLInputElement;
    expect(input().value).toBe("YYYY-MM-DD");

    // Clear input completely: must reflect empty string while editing
    fireEvent.focus(input());
    fireEvent.change(input(), { target: { value: "" } });
    expect(input().value).toBe("");
    // Store retains valid non-empty value until user types a new format
    expect(getDt().dt_format).toBe("YYYY-MM-DD");

    // Type a new custom format
    fireEvent.change(input(), { target: { value: "YYYY.MM.DD" } });
    rerender(<UnifiedDateTimeInspector store={store} object={getDt()} colorMode="monochrome" />);
    expect(getDt().dt_format).toBe("YYYY.MM.DD");
    expect(input().value).toBe("YYYY.MM.DD");

    // Clear and blur -> rolls back to stored value
    fireEvent.change(input(), { target: { value: "" } });
    expect(input().value).toBe("");
    fireEvent.blur(input());
    expect(input().value).toBe("YYYY.MM.DD");
    expect(getDt().dt_format).toBe("YYYY.MM.DD");

    // Choosing a preset updates the input draft too
    fireEvent.change(screen.getByTestId("unified-dt-preset"), { target: { value: "YYYY/MM/DD" } });
    rerender(<UnifiedDateTimeInspector store={store} object={getDt()} colorMode="monochrome" />);
    expect(input().value).toBe("YYYY/MM/DD");
  });
});

describe("P-21: monochrome text shadow stacks with outline/frame_highlight/faded effects", () => {
  it("provides an independent stacked shadow ToggleSwitch and preserves shadow across non-shadow effects", () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "monochrome" }),
    );
    const created = store.getState().createAndAddObject("text", { content: "Stack" });
    expect(created.ok).toBe(true);
    if (!created.ok) return;
    const id = created.value.id;
    const getText = () =>
      store.getState().document.objects.find((o) => o.id === id) as UnifiedTextObject;

    const { rerender } = render(
      <UnifiedTextInspector store={store} object={getText()} colorMode="monochrome" />,
    );

    // Choose outline effect -> stacked shadow toggle appears and shadow offsets appear when enabled
    fireEvent.change(screen.getByTestId("unified-text-mono-effect"), {
      target: { value: "outline" },
    });
    rerender(<UnifiedTextInspector store={store} object={getText()} colorMode="monochrome" />);

    const stackSwitch = screen.getByTestId("unified-text-mono-stack-shadow") as HTMLButtonElement;
    expect(stackSwitch.getAttribute("role")).toBe("switch");
    expect(stackSwitch.getAttribute("aria-checked")).toBe("false");
    expect(screen.queryByTestId("unified-text-mono-shadow-x")).toBeNull();

    fireEvent.click(stackSwitch);
    expect(getText().mono_effect).toBe("outline");
    expect(getText().mono_shadow).toBe(true);
    rerender(<UnifiedTextInspector store={store} object={getText()} colorMode="monochrome" />);
    expect(screen.getByTestId("unified-text-mono-shadow-x")).toBeTruthy();
    expect(screen.getByTestId("unified-text-mono-shadow-y")).toBeTruthy();

    // Switching outline -> frame_highlight -> faded preserves stacked mono_shadow
    fireEvent.change(screen.getByTestId("unified-text-mono-effect"), {
      target: { value: "frame_highlight" },
    });
    expect(getText().mono_effect).toBe("frame_highlight");
    expect(getText().mono_shadow).toBe(true);

    fireEvent.change(screen.getByTestId("unified-text-mono-effect"), {
      target: { value: "faded" },
    });
    expect(getText().mono_effect).toBe("faded");
    expect(getText().mono_shadow).toBe(true);
    rerender(<UnifiedTextInspector store={store} object={getText()} colorMode="monochrome" />);
    expect(screen.getByTestId("unified-text-mono-shadow-x")).toBeTruthy();

    // Switching to pure shadow hides stacked toggle while keeping shadow offsets visible
    fireEvent.change(screen.getByTestId("unified-text-mono-effect"), {
      target: { value: "shadow" },
    });
    rerender(<UnifiedTextInspector store={store} object={getText()} colorMode="monochrome" />);
    expect(screen.queryByTestId("unified-text-mono-stack-shadow")).toBeNull();
    expect(screen.getByTestId("unified-text-mono-shadow-x")).toBeTruthy();

    // Switching to none clears mono_shadow
    fireEvent.change(screen.getByTestId("unified-text-mono-effect"), {
      target: { value: "none" },
    });
    expect(getText().mono_shadow).toBe(false);
  });
});

const SAMPLE_PNG_A =
  "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=";
const SAMPLE_PNG_B =
  "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";

describe("P-23: restore original image, create linked barcode, and single fit-to-print-area", () => {
  it("restores inline_original image and clears per-image mono settings, or invokes host callback", () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "monochrome" }),
    );
    const created = store.getState().createAndAddObject("image", {
      asset_id: null,
      inline_source: SAMPLE_PNG_A,
      inline_original: SAMPLE_PNG_B,
      image_settings: { threshold: 180 },
    });
    expect(created.ok).toBe(true);
    if (!created.ok) return;
    const id = created.value.id;
    const getImg = () =>
      store.getState().document.objects.find((o) => o.id === id) as UnifiedImageObject;

    const { rerender } = render(
      <UnifiedImageInspector store={store} object={getImg()} colorMode="monochrome" />,
    );

    // Image already has quick-fit safe button so should not duplicate common fit-print-area
    expect(screen.queryByTestId("unified-fit-print-area")).toBeNull();

    const restoreBtn = screen.getByTestId("unified-image-restore-original") as HTMLButtonElement;
    expect(restoreBtn.disabled).toBe(false);
    fireEvent.click(restoreBtn);

    expect(getImg().inline_source).toBe(SAMPLE_PNG_B);
    expect(getImg().asset_id).toBeNull();
    expect(getImg().image_settings).toBeNull();

    // Host callback takes precedence when supplied
    const onRestore = vi.fn();
    store.getState().updateObject(id, { inline_original: null });
    rerender(
      <UnifiedImageInspector
        store={store}
        object={getImg()}
        colorMode="monochrome"
        onRestoreOriginalImage={onRestore}
      />,
    );
    fireEvent.click(screen.getByTestId("unified-image-restore-original"));
    expect(onRestore).toHaveBeenCalledWith(id);
  });

  it("creates a linked barcode from a text object and selects it", () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "monochrome" }),
    );
    const created = store.getState().createAndAddObject("text", { content: "SKU-9001" });
    expect(created.ok).toBe(true);
    if (!created.ok) return;
    const textId = created.value.id;
    const getText = () =>
      store.getState().document.objects.find((o) => o.id === textId) as UnifiedTextObject;

    const onNotice = vi.fn();
    render(
      <UnifiedTextInspector
        store={store}
        object={getText()}
        colorMode="monochrome"
        onNotice={onNotice}
      />,
    );

    fireEvent.click(screen.getByTestId("unified-text-create-barcode"));

    const barcodes = store
      .getState()
      .document.objects.filter((o): o is UnifiedBarcodeObject => o.type === "barcode");
    expect(barcodes).toHaveLength(1);
    const bc = barcodes[0];
    expect(bc?.content).toBe("SKU-9001");
    expect(bc?.link_id).toBeTruthy();
    expect(getText().link_id).toBe(bc?.link_id);
    expect(store.getState().selectedIds).toEqual([bc?.id]);
    expect(onNotice).toHaveBeenCalledTimes(1);
  });

  it("fits a single text or shape object to the safe print area and respects lock/table size lock", () => {
    const doc = createDefaultUnifiedDocument({ colorMode: "monochrome" });
    doc.canvas.width_mm = 60;
    doc.canvas.height_mm = 24;
    doc.canvas.margins_mm = { top: 2, right: 3, bottom: 2, left: 3 };
    const store = createUnifiedEditorStore(doc);

    const createdText = store.getState().createAndAddObject("text", {
      content: "FitMe",
      x_mm: 5,
      y_mm: 5,
      width_mm: 15,
      height_mm: 6,
      font_size_mm: 2,
    });
    expect(createdText.ok).toBe(true);
    if (!createdText.ok) return;
    const textId = createdText.value.id;
    const getText = () =>
      store.getState().document.objects.find((o) => o.id === textId) as UnifiedTextObject;

    const { rerender } = render(
      <UnifiedTextInspector store={store} object={getText()} colorMode="monochrome" />,
    );

    fireEvent.click(screen.getByTestId("unified-fit-print-area"));
    expect(getText().x_mm).toBe(3);
    expect(getText().y_mm).toBe(2);
    expect(getText().width_mm).toBe(54);
    expect(getText().height_mm).toBe(20);
    expect(getText().font_size_mm).toBeGreaterThan(2);

    // Locked object disables fit-print-area and create-linked-barcode
    store.getState().setObjectsLocked([textId], true);
    rerender(<UnifiedTextInspector store={store} object={getText()} colorMode="monochrome" />);
    expect((screen.getByTestId("unified-fit-print-area") as HTMLButtonElement).disabled).toBe(true);
    expect((screen.getByTestId("unified-text-create-barcode") as HTMLButtonElement).disabled).toBe(
      true,
    );

    // Shape fits to safe print area
    const shapeRes = store.getState().createAndAddObject("shape", {
      x_mm: 4,
      y_mm: 4,
      width_mm: 10,
      height_mm: 8,
    });
    expect(shapeRes.ok).toBe(true);
    if (!shapeRes.ok) return;
    const shapeId = shapeRes.value.id;
    const getShape = () =>
      store.getState().document.objects.find((o) => o.id === shapeId) as UnifiedShapeObject;

    rerender(<UnifiedShapeInspector store={store} object={getShape()} colorMode="monochrome" />);
    fireEvent.click(screen.getByTestId("unified-fit-print-area"));
    expect(getShape().x_mm).toBe(3);
    expect(getShape().y_mm).toBe(2);
    expect(getShape().width_mm).toBe(54);
    expect(getShape().height_mm).toBe(20);

    // Table with lock_table_size disables fit-print-area for its cell object
    const tblRes = store.getState().addTable({ id: "tbl_lock", rows: 1, columns: 1 });
    expect(tblRes.ok).toBe(true);
    store.getState().updateTable("tbl_lock", { lock_table_size: true });
    const cellRes = store.getState().createAndAddObject("text", {
      content: "Cell",
      table_group: "tbl_lock",
    });
    expect(cellRes.ok).toBe(true);
    if (!cellRes.ok) return;
    const cellObj = store
      .getState()
      .document.objects.find((o): o is UnifiedTextObject => o.id === cellRes.value.id);
    expect(cellObj).toBeTruthy();
    if (!cellObj) return;
    rerender(<UnifiedTextInspector store={store} object={cellObj} colorMode="monochrome" />);
    expect((screen.getByTestId("unified-fit-print-area") as HTMLButtonElement).disabled).toBe(true);
  });
});
