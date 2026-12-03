// @vitest-environment happy-dom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { useState } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import {
  createDefaultUnifiedDocument,
  type UnifiedBarcodeObject,
  type UnifiedColorMode,
  type UnifiedDateTimeObject,
  type UnifiedTextObject,
} from "../../model/index.ts";
import {
  createUnifiedEditorStore,
  createUnifiedObject,
  type UnifiedEditorStoreApi,
} from "../../store/index.ts";
import { type BarcodeTextSelection, SequenceDialog, type SequenceDialogTab } from "./index.ts";

afterEach(() => {
  cleanup();
});

function createStoreForMode(colorMode: UnifiedColorMode): UnifiedEditorStoreApi {
  const doc = createDefaultUnifiedDocument({ colorMode });
  return createUnifiedEditorStore(doc);
}

/** Asserts every boolean toggle in the rendered dialog uses ToggleSwitch (label left, switch right). */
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

function ControllerHarness({
  store,
  existingFields = [],
  previewRow = {},
  referenceNow,
  onNotice,
  onError,
}: {
  readonly store: UnifiedEditorStoreApi;
  readonly existingFields?: readonly string[];
  readonly previewRow?: Readonly<Record<string, string>>;
  readonly referenceNow?: Date;
  readonly onNotice?: (msg: string) => void;
  readonly onError?: (msg: string) => void;
}) {
  const [modalState, setModalState] = useState<{
    readonly open: boolean;
    readonly initialTab: SequenceDialogTab;
    readonly barcodeTargetId: string | null;
    readonly barcodeSelection: BarcodeTextSelection | null;
    readonly dateTimeTargetId: string | null;
  }>({
    open: false,
    initialTab: "sequence",
    barcodeTargetId: null,
    barcodeSelection: null,
    dateTimeTargetId: null,
  });
  return (
    <div>
      <button
        type="button"
        data-testid="open-ribbon-sequence"
        onClick={() =>
          setModalState({
            open: true,
            initialTab: "sequence",
            barcodeTargetId: null,
            barcodeSelection: null,
            dateTimeTargetId: null,
          })
        }
      >
        Ribbon
      </button>
      <button
        type="button"
        data-testid="open-barcode-with-sel"
        onClick={() =>
          setModalState({
            open: true,
            initialTab: "barcode",
            barcodeTargetId: "bc_1",
            barcodeSelection: { start: 3, end: 7 },
            dateTimeTargetId: null,
          })
        }
      >
        BarcodeSel
      </button>
      <button
        type="button"
        data-testid="open-barcode-no-sel"
        onClick={() =>
          setModalState({
            open: true,
            initialTab: "barcode",
            barcodeTargetId: "bc_1",
            barcodeSelection: null,
            dateTimeTargetId: null,
          })
        }
      >
        BarcodeAuto
      </button>
      <button
        type="button"
        data-testid="open-date-offset"
        onClick={() =>
          setModalState({
            open: true,
            initialTab: "dateOffset",
            barcodeTargetId: null,
            barcodeSelection: null,
            dateTimeTargetId: "dt_1",
          })
        }
      >
        DateOffset
      </button>
      <SequenceDialog
        open={modalState.open}
        onClose={() => setModalState((prev) => ({ ...prev, open: false }))}
        store={store}
        initialTab={modalState.initialTab}
        barcodeTargetId={modalState.barcodeTargetId}
        barcodeSelection={modalState.barcodeSelection}
        dateTimeTargetId={modalState.dateTimeTargetId}
        existingFields={existingFields}
        previewRow={previewRow}
        referenceNow={referenceNow}
        onNotice={onNotice}
        onError={onError}
      />
    </div>
  );
}

describe("SequenceDialog — general sequence, multi-segment and color modes", () => {
  it("opens from ribbon entry across monochrome, bicolor_black_red and full_color modes with ToggleSwitch only", () => {
    for (const mode of ["monochrome", "bicolor_black_red", "full_color"] as const) {
      const store = createStoreForMode(mode);
      const { container } = render(<ControllerHarness store={store} />);
      fireEvent.click(screen.getByTestId("open-ribbon-sequence"));
      const dialog = screen.getByTestId("sequence-dialog");
      expect(dialog.getAttribute("data-color-mode")).toBe(mode);
      expect(dialog.getAttribute("data-active-tab")).toBe("sequence");
      assertOnlyToggleSwitches(container);
      cleanup();
    }
  });

  it("configures numeric zero-fill, thousand separator, format placeholder, limits, reset flags, and commits atomically", () => {
    const store = createStoreForMode("full_color");
    const onNotice = vi.fn();
    const { container } = render(
      <SequenceDialog open onClose={vi.fn()} store={store} onNotice={onNotice} />,
    );

    // Enable sequence, set start=1000, step=500, digits=6, zero_fill=true, thousand_sep=true, prefix="SN-"
    fireEvent.click(screen.getByTestId("seq-enabled"));
    fireEvent.change(screen.getByTestId("seq-start"), { target: { value: "1000" } });
    fireEvent.change(screen.getByTestId("seq-step"), { target: { value: "500" } });
    fireEvent.change(screen.getByTestId("seq-digits"), { target: { value: "6" } });
    fireEvent.click(screen.getByTestId("seq-thousand-sep"));
    fireEvent.change(screen.getByTestId("seq-prefix"), { target: { value: "SN-" } });
    fireEvent.click(screen.getByTestId("seq-reset-after-print"));
    fireEvent.click(screen.getByTestId("seq-reset-per-record"));

    assertOnlyToggleSwitches(container);
    expect(screen.getByTestId("seq-preview-item-0").textContent).toBe("SN-001,000");
    expect(screen.getByTestId("seq-preview-item-1").textContent).toBe("SN-001,500");

    // Disable zero_fill -> strips leading zeros while preserving thousand separator.
    fireEvent.click(screen.getByTestId("seq-zero-fill"));
    expect(screen.getByTestId("seq-preview-item-0").textContent).toBe("SN-1,000");

    // Apply format placeholder "$#,###"
    fireEvent.change(screen.getByTestId("seq-format"), { target: { value: "$#,###" } });
    expect(screen.getByTestId("seq-preview-item-0").textContent).toBe("SN-$1,000");

    fireEvent.click(screen.getByTestId("sequence-dialog-apply"));
    const committed = store.getState().document.sequence;
    expect(committed.enabled).toBe(true);
    expect(committed.start).toBe(1000);
    expect(committed.step).toBe(500);
    expect(committed.digits).toBe(6);
    expect(committed.zero_fill).toBe(false);
    expect(committed.thousand_sep).toBe(true);
    expect(committed.format).toBe("$#,###");
    expect(committed.prefix).toBe("SN-");
    expect(committed.reset_after_print).toBe(false);
    expect(committed.reset_per_record).toBe(true);
    expect(onNotice).toHaveBeenCalledTimes(1);

    // Single undo restores initial disabled sequence.
    expect(store.getState().undo().ok).toBe(true);
    expect(store.getState().document.sequence.enabled).toBe(false);
  });

  it("supports octal, hex, alphabetic, substring and 4-segment mixed rules with validation and progress reset", () => {
    const store = createStoreForMode("monochrome");
    store
      .getState()
      .updateSequence({ enabled: true, continue_offset: 3, reset_after_print: false });
    const onClose = vi.fn();
    const { container } = render(
      <SequenceDialog open onClose={onClose} store={store} existingFields={["编号"]} />,
    );

    // Existing continue_offset=3 shows progress row and shifts preview to 004.
    expect(screen.getByTestId("seq-progress-row")).toBeTruthy();
    expect(screen.getByTestId("seq-preview-item-0").textContent).toBe("004");
    fireEvent.click(screen.getByTestId("seq-reset-progress"));
    expect(screen.getByTestId("seq-preview-item-0").textContent).toBe("001");

    // Field collision blocks apply button.
    fireEvent.change(screen.getByTestId("seq-field"), { target: { value: "编号" } });
    expect(screen.getByTestId("seq-field-collision")).toBeTruthy();
    expect((screen.getByTestId("sequence-dialog-apply") as HTMLButtonElement).disabled).toBe(true);
    fireEvent.change(screen.getByTestId("seq-field"), { target: { value: "序号" } });
    expect((screen.getByTestId("sequence-dialog-apply") as HTMLButtonElement).disabled).toBe(false);

    // Octal mode + invalid octal error
    fireEvent.click(screen.getByTestId("seq-mode-octal"));
    fireEvent.change(screen.getByTestId("seq-start-text"), { target: { value: "06" } });
    fireEvent.change(screen.getByTestId("seq-digits"), { target: { value: "2" } });
    fireEvent.change(screen.getByTestId("seq-limit"), { target: { value: "11" } });
    expect(
      [0, 1, 2, 3, 4].map((i) => screen.getByTestId(`seq-preview-item-${i}`).textContent),
    ).toEqual(["06", "07", "10", "11", "06"]);

    fireEvent.change(screen.getByTestId("seq-start-text"), { target: { value: "08" } });
    expect(screen.getByTestId("seq-preview-error")).toBeTruthy();
    expect((screen.getByTestId("sequence-dialog-apply") as HTMLButtonElement).disabled).toBe(true);

    // Hex mode
    fireEvent.click(screen.getByTestId("seq-mode-hex"));
    fireEvent.change(screen.getByTestId("seq-start-text"), { target: { value: "0E" } });
    fireEvent.change(screen.getByTestId("seq-limit"), { target: { value: "11" } });
    expect(
      [0, 1, 2, 3].map((i) => screen.getByTestId(`seq-preview-item-${i}`).textContent),
    ).toEqual(["0E", "0F", "10", "11"]);

    // Alphabetic mode
    fireEvent.click(screen.getByTestId("seq-mode-alphabetic"));
    fireEvent.change(screen.getByTestId("seq-alpha-start"), { target: { value: "A" } });
    fireEvent.change(screen.getByTestId("seq-limit"), { target: { value: "C" } });
    expect(
      [0, 1, 2, 3].map((i) => screen.getByTestId(`seq-preview-item-${i}`).textContent),
    ).toEqual(["A", "B", "C", "A"]);

    // Substring mode with textarea drag selection
    fireEvent.click(screen.getByTestId("seq-mode-substring"));
    fireEvent.change(screen.getByTestId("seq-limit"), { target: { value: "" } });
    const subArea = screen.getByTestId("seq-sub-template") as HTMLTextAreaElement;
    fireEvent.change(subArea, { target: { value: "P-01-X" } });
    subArea.setSelectionRange(2, 4);
    fireEvent.select(subArea);
    expect(screen.getByTestId("seq-sub-selected-token").textContent).toBe("01");
    expect(screen.getByTestId("seq-preview-item-0").textContent).toBe("P-01-X");
    expect(screen.getByTestId("seq-preview-item-1").textContent).toBe("P-02-X");

    // Multi-segment mode: build R + Alpha(repeat=2) + Newline + Numeric(digits=2, limit=2)
    fireEvent.click(screen.getByTestId("seq-mode-segments"));
    assertOnlyToggleSwitches(container);
    fireEvent.change(screen.getByTestId("seq-seg-0-text"), { target: { value: "R" } });
    fireEvent.change(screen.getByTestId("seq-seg-1-kind"), { target: { value: "alphabetic" } });
    fireEvent.change(screen.getByTestId("seq-seg-1-repeat"), { target: { value: "2" } });
    fireEvent.click(screen.getByTestId("seq-seg-add"));
    fireEvent.change(screen.getByTestId("seq-seg-2-kind"), { target: { value: "newline" } });
    fireEvent.click(screen.getByTestId("seq-seg-add"));
    fireEvent.change(screen.getByTestId("seq-seg-3-digits"), { target: { value: "2" } });
    fireEvent.change(screen.getByTestId("seq-seg-3-limit"), { target: { value: "2" } });
    expect((screen.getByTestId("seq-seg-add") as HTMLButtonElement).disabled).toBe(true);

    expect(
      [0, 1, 2, 3].map((i) => screen.getByTestId(`seq-preview-item-${i}`).textContent),
    ).toEqual(["RA↵01", "RA↵02", "RB↵01", "RB↵02"]);

    fireEvent.click(screen.getByTestId("sequence-dialog-apply"));
    expect(store.getState().document.sequence.mode).toBe("segments");
    expect(store.getState().document.sequence.segments).toHaveLength(4);
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it("inserts sequence placeholder into store and discards changes on Escape", () => {
    const store = createStoreForMode("bicolor_black_red");
    const onClose = vi.fn();
    render(<SequenceDialog open onClose={onClose} store={store} />);

    fireEvent.change(screen.getByTestId("seq-field"), { target: { value: "箱号" } });
    fireEvent.click(screen.getByTestId("seq-insert-field"));

    expect(store.getState().document.sequence.enabled).toBe(true);
    expect(store.getState().document.sequence.field).toBe("箱号");
    const createdText = store.getState().document.objects[0] as UnifiedTextObject;
    expect(createdText.type).toBe("text");
    expect(createdText.content).toBe("{{箱号}}");

    // Edit prefix then press Escape -> discards prefix without mutating store.
    fireEvent.change(screen.getByTestId("seq-prefix"), { target: { value: "UNSAVED-" } });
    fireEvent.keyDown(window, { key: "Escape" });
    expect(onClose).toHaveBeenCalledTimes(1);
    expect(store.getState().document.sequence.prefix).toBe("");
  });

  it("reorders and deletes segments, switches segment radix to hex/octal, supports keyboard tabs and batch fill", () => {
    const store = createStoreForMode("monochrome");
    const onBatchFillColumn = vi.fn();
    render(
      <SequenceDialog open onClose={vi.fn()} store={store} onBatchFillColumn={onBatchFillColumn} />,
    );

    // Keyboard tab navigation: sequence -> ArrowRight -> barcode -> End -> dateOffset -> Home -> sequence
    const seqTab = screen.getByTestId("sequence-tab-sequence");
    fireEvent.keyDown(seqTab, { key: "ArrowRight" });
    expect(screen.getByTestId("sequence-dialog").getAttribute("data-active-tab")).toBe("barcode");
    fireEvent.keyDown(screen.getByTestId("sequence-tab-barcode"), { key: "End" });
    expect(screen.getByTestId("sequence-dialog").getAttribute("data-active-tab")).toBe(
      "dateOffset",
    );
    fireEvent.keyDown(screen.getByTestId("sequence-tab-dateOffset"), { key: "Home" });
    expect(screen.getByTestId("sequence-dialog").getAttribute("data-active-tab")).toBe("sequence");

    // Segments: enable preview, reorder [string "A-", numeric 001] -> [numeric hex 0E, string "A-"]
    fireEvent.click(screen.getByTestId("seq-enabled"));
    fireEvent.click(screen.getByTestId("seq-mode-segments"));
    fireEvent.change(screen.getByTestId("seq-seg-1-radix"), { target: { value: "16" } });
    fireEvent.change(screen.getByTestId("seq-seg-1-start-text"), { target: { value: "0E" } });
    fireEvent.change(screen.getByTestId("seq-seg-1-digits"), { target: { value: "2" } });
    fireEvent.click(screen.getByTestId("seq-seg-1-up"));
    expect(screen.getByTestId("seq-preview-item-0").textContent).toBe("0EA-");
    expect(screen.getByTestId("seq-preview-item-1").textContent).toBe("0FA-");
    expect(screen.getByTestId("seq-preview-item-2").textContent).toBe("10A-");

    // Delete second segment -> leaves 1 segment and disables delete button
    fireEvent.click(screen.getByTestId("seq-seg-1-delete"));
    expect(screen.getByTestId("seq-seg-count").textContent).toContain("1 / 4");
    expect((screen.getByTestId("seq-seg-0-delete") as HTMLButtonElement).disabled).toBe(true);
    expect(screen.getByTestId("seq-preview-item-0").textContent).toBe("0E");

    // Batch fill callback receives normalized sequence
    fireEvent.click(screen.getByTestId("seq-batch-fill"));
    expect(onBatchFillColumn).toHaveBeenCalledTimes(1);
    expect(onBatchFillColumn.mock.calls[0]?.[0].mode).toBe("segments");
  });

  it("V-29: omits unrelated color mode badge in header and hides preview chips while sequence switch is off", () => {
    const store = createStoreForMode("full_color");
    render(<SequenceDialog open onClose={vi.fn()} store={store} />);

    // No irrelevant color mode badge next to title
    expect(screen.queryByTestId("sequence-dialog-color-mode")).toBeNull();

    // When disabled, preview list is hidden and status clearly says "已关闭" (no contradictory hint)
    expect(screen.queryByTestId("seq-preview-list")).toBeNull();
    expect(screen.getByTestId("seq-disabled-hint").textContent).toBe("已关闭");

    // Enabling sequence shows live preview chips and hides disabled hint
    fireEvent.click(screen.getByTestId("seq-enabled"));
    expect(screen.queryByTestId("seq-disabled-hint")).toBeNull();
    expect(screen.getByTestId("seq-preview-list")).toBeTruthy();
    expect(screen.getByTestId("seq-preview-item-0").textContent).toBe("001");
  });

  it("V-11: moves focus into SequenceDialog on open, traps Tab, and restores focus on Esc", () => {
    const store = createStoreForMode("monochrome");
    const trigger = document.createElement("button");
    trigger.textContent = "open-seq";
    document.body.appendChild(trigger);
    trigger.focus();

    const onClose = vi.fn();
    const { rerender } = render(
      <SequenceDialog open onClose={onClose} store={store} returnFocusTo={trigger} />,
    );
    const dialog = screen.getByTestId("sequence-dialog");
    expect(dialog.contains(document.activeElement)).toBe(true);

    fireEvent.keyDown(window, { key: "Escape" });
    expect(onClose).toHaveBeenCalledTimes(1);
    rerender(
      <SequenceDialog open={false} onClose={onClose} store={store} returnFocusTo={trigger} />,
    );
    expect(document.activeElement).toBe(trigger);
    trigger.remove();
  });
});

describe("SequenceDialog — barcode partial sequence entry (ExtendedInspectorEnv)", () => {
  it("opens on barcode tab with passed selection, applies atomically with linked text sync, and undoes in one step", () => {
    const store = createStoreForMode("monochrome");
    const bc = createUnifiedObject("barcode", store.getState().document, {
      id: "bc_1",
      name: "资产条码",
      content: "SN-0099-A",
      link_id: "lk_1",
    });
    const caption = createUnifiedObject("text", store.getState().document, {
      id: "txt_1",
      content: "SN-0099-A",
      link_id: "lk_1",
    });
    store.getState().addObject(bc);
    store.getState().addObject(caption);

    const onNotice = vi.fn();
    const { container } = render(<ControllerHarness store={store} onNotice={onNotice} />);

    fireEvent.click(screen.getByTestId("open-barcode-with-sel"));
    expect(screen.getByTestId("sequence-dialog").getAttribute("data-active-tab")).toBe("barcode");
    assertOnlyToggleSwitches(container);

    expect(screen.getByTestId("bc-seq-selected-digits").textContent).toBe("0099");
    expect(
      [0, 1, 2].map((i) => screen.getByTestId(`bc-seq-preview-item-${i}`).textContent),
    ).toEqual(["SN-0099-A", "SN-0100-A", "SN-0101-A"]);

    fireEvent.click(screen.getByTestId("sequence-dialog-apply"));

    const bcAfter = store
      .getState()
      .document.objects.find((o) => o.id === "bc_1") as UnifiedBarcodeObject;
    const txtAfter = store
      .getState()
      .document.objects.find((o) => o.id === "txt_1") as UnifiedTextObject;
    expect(bcAfter.content).toBe("{{打印序号}}");
    expect(bcAfter.partial_sequence).toEqual({
      enabled: true,
      start: 3,
      length: 4,
      field: "打印序号",
    });
    expect(txtAfter.content).toBe("{{打印序号}}");
    expect(store.getState().document.sequence.enabled).toBe(true);
    expect(store.getState().document.sequence.mode).toBe("substring");
    expect(onNotice).toHaveBeenCalledTimes(1);

    // Single undo reverts sequence, barcode text, partial_sequence, and linked text atomically.
    expect(store.getState().undo().ok).toBe(true);
    const bcUndone = store
      .getState()
      .document.objects.find((o) => o.id === "bc_1") as UnifiedBarcodeObject;
    const txtUndone = store
      .getState()
      .document.objects.find((o) => o.id === "txt_1") as UnifiedTextObject;
    expect(bcUndone.content).toBe("SN-0099-A");
    expect(bcUndone.partial_sequence).toBeNull();
    expect(txtUndone.content).toBe("SN-0099-A");
    expect(store.getState().document.sequence.enabled).toBe(false);
  });

  it("auto-detects digit chips without initial selection, preserves existing placeholders, and supports table-cell barcode targets", () => {
    const store = createStoreForMode("full_color");
    const bc = createUnifiedObject("barcode", store.getState().document, {
      id: "bc_1",
      content: "{{批次}}-2026-001",
    });
    store.getState().addObject(bc);
    const tblRes = store.getState().addTable({ rows: 1, columns: 2 });
    expect(tblRes.ok).toBe(true);
    if (!tblRes.ok) return;
    const tableId = tblRes.value.id;
    store.getState().updateTableCell(
      tableId,
      { row: 0, col: 1 },
      {
        kind: "barcode",
        text: "BOX-010",
        barcode: {
          symbology: "CODE_128",
          size_mode: "px",
          scale: 2,
          bar_height: 30,
          include_text: true,
          options: {},
        },
      },
    );

    // 1. Standalone barcode with existing placeholder & field collision avoidance
    const { unmount } = render(
      <ControllerHarness store={store} existingFields={["批次", "打印序号"]} />,
    );
    fireEvent.click(screen.getByTestId("open-barcode-no-sel"));
    // Auto-selects trailing digit span "001"
    expect(screen.getByTestId("bc-seq-selected-digits").textContent).toBe("001");
    expect(screen.getByTestId("bc-seq-bound-text").textContent).toContain(
      "{{批次}}-2026-{{打印序号1}}",
    );
    // Clicking the earlier digit chip switches slice to "2026"
    const firstChip = screen.getByTestId("bc-seq-span-7-11");
    fireEvent.click(firstChip);
    expect(screen.getByTestId("bc-seq-selected-digits").textContent).toBe("2026");
    unmount();

    // 2. Table-cell barcode target (`${tableId}:0:1`) passed from TableCellEditor
    const onClose = vi.fn();
    render(
      <SequenceDialog
        open
        onClose={onClose}
        store={store}
        initialTab="barcode"
        barcodeTargetId={`${tableId}:0:1`}
        barcodeSelection={{ start: 4, end: 7 }}
      />,
    );
    expect(screen.getByTestId("bc-seq-selected-digits").textContent).toBe("010");
    fireEvent.change(screen.getByTestId("bc-seq-step"), { target: { value: "5" } });
    expect(
      [0, 1, 2].map((i) => screen.getByTestId(`bc-seq-preview-item-${i}`).textContent),
    ).toEqual(["BOX-010", "BOX-015", "BOX-020"]);

    fireEvent.click(screen.getByTestId("sequence-dialog-apply"));
    const updatedTable = store.getState().document.table_groups.find((tb) => tb.id === tableId);
    const updatedCell = updatedTable?.cells.find((c) => c.row === 0 && c.col === 1);
    expect(updatedCell?.text).toBe("{{打印序号}}");
    expect(store.getState().document.sequence.step).toBe(5);
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it("stays on barcode tab when inserting a barcode from empty state", () => {
    const store = createStoreForMode("monochrome");
    render(<SequenceDialog open onClose={vi.fn()} store={store} initialTab="sequence" />);
    fireEvent.click(screen.getByTestId("sequence-tab-barcode"));
    expect(screen.getByTestId("bc-seq-empty")).toBeTruthy();

    fireEvent.click(screen.getByTestId("bc-seq-insert-barcode"));
    expect(screen.getByTestId("sequence-dialog").getAttribute("data-active-tab")).toBe("barcode");
    expect(screen.getByTestId("bc-seq-content")).toBeTruthy();
  });

  it("re-edits bound barcode template, clears partial binding, and blocks apply when locked", () => {
    const store = createStoreForMode("monochrome");
    const bc = createUnifiedObject("barcode", store.getState().document, {
      id: "bc_bound",
      content: "{{打印序号}}",
      partial_sequence: { enabled: true, start: 3, length: 4, field: "打印序号" },
    });
    store.getState().addObject(bc);
    store.getState().updateSequence({
      enabled: true,
      field: "打印序号",
      mode: "substring",
      substring_template: "SN-0050-X",
      substring_start: 3,
      substring_length: 4,
      substring_kind: "numeric",
    });

    const onNotice = vi.fn();
    const { unmount } = render(
      <SequenceDialog
        open
        onClose={vi.fn()}
        store={store}
        initialTab="barcode"
        barcodeTargetId="bc_bound"
        onNotice={onNotice}
      />,
    );
    expect(screen.getByTestId("bc-seq-active-binding").textContent).toContain("SN-0050-X");
    expect(screen.getByTestId("bc-seq-selected-digits").textContent).toBe("0050");

    fireEvent.click(screen.getByTestId("bc-seq-clear-binding"));
    expect(
      (store.getState().document.objects[0] as UnifiedBarcodeObject).partial_sequence,
    ).toBeNull();
    unmount();

    // Locking the barcode blocks apply and renders warning banner
    store.getState().setObjectsLocked(["bc_bound"], true);
    render(
      <SequenceDialog
        open
        onClose={vi.fn()}
        store={store}
        initialTab="barcode"
        barcodeTargetId="bc_bound"
      />,
    );
    expect(screen.getByTestId("bc-seq-locked-banner")).toBeTruthy();
    expect((screen.getByTestId("sequence-dialog-apply") as HTMLButtonElement).disabled).toBe(true);
  });
});

describe("SequenceDialog — date offset tab", () => {
  it("supports empty-state datetime insertion and resetting calendar offsets", () => {
    const store = createStoreForMode("monochrome");
    const refClock = new Date(2026, 4, 10, 8, 0, 0);
    render(
      <SequenceDialog
        open
        onClose={vi.fn()}
        store={store}
        initialTab="dateOffset"
        referenceNow={refClock}
      />,
    );
    expect(screen.getByTestId("dt-offset-empty")).toBeTruthy();
    fireEvent.click(screen.getByTestId("dt-offset-insert"));
    expect(screen.getByTestId("sequence-dialog").getAttribute("data-active-tab")).toBe(
      "dateOffset",
    );
    expect(screen.getByTestId("dt-offset-preview-value").textContent).toBe("2026-05-10");

    fireEvent.change(screen.getByTestId("dt-offset-unit-days"), { target: { value: "7" } });
    expect(screen.getByTestId("dt-offset-preview-value").textContent).toBe("2026-05-17");
    fireEvent.click(screen.getByTestId("dt-offset-reset"));
    expect(screen.getByTestId("dt-offset-preview-value").textContent).toBe("2026-05-10");
  });
  it("configures calendar offsets, field offset, update mode and half-width digits via shared-mono/editor-datetime", () => {
    const store = createStoreForMode("full_color");
    const dt = createUnifiedObject("datetime", store.getState().document, {
      id: "dt_1",
      name: "到期日",
      dt_format: "YYYY-MM-DD",
      dt_update_mode: "at_print",
    });
    store.getState().addObject(dt);

    const refClock = new Date(2026, 0, 15, 10, 30, 0);
    const { container } = render(
      <ControllerHarness
        store={store}
        existingFields={["保质天数"]}
        previewRow={{ 保质天数: "10" }}
        referenceNow={refClock}
      />,
    );

    fireEvent.click(screen.getByTestId("open-date-offset"));
    expect(screen.getByTestId("sequence-dialog").getAttribute("data-active-tab")).toBe(
      "dateOffset",
    );
    assertOnlyToggleSwitches(container);

    expect(screen.getByTestId("dt-offset-preview-value").textContent).toBe("2026-01-15");

    // Add +1 month + 5 days -> 2026-02-20
    fireEvent.change(screen.getByTestId("dt-offset-unit-months"), { target: { value: "1" } });
    fireEvent.change(screen.getByTestId("dt-offset-unit-days"), { target: { value: "5" } });
    expect(screen.getByTestId("dt-offset-preview-value").textContent).toBe("2026-02-20");

    // Bind field offset 保质天数 (+10 days -> 2026-03-02) then switch sign to -1 (2026-02-10)
    fireEvent.change(screen.getByTestId("dt-offset-field"), { target: { value: "保质天数" } });
    expect(screen.getByTestId("dt-offset-preview-value").textContent).toBe("2026-03-02");
    fireEvent.change(screen.getByTestId("dt-offset-field-sign"), { target: { value: "-1" } });
    expect(screen.getByTestId("dt-offset-preview-value").textContent).toBe("2026-02-10");

    // Toggle half-width off -> full-width digits
    fireEvent.click(screen.getByTestId("dt-offset-half-width"));
    expect(screen.getByTestId("dt-offset-preview-value").textContent).toBe("２０２６-０２-１０");

    // Apply and verify store mutation
    fireEvent.click(screen.getByTestId("sequence-dialog-apply"));
    const updated = store
      .getState()
      .document.objects.find((o) => o.id === "dt_1") as UnifiedDateTimeObject;
    expect(updated.dt_offset.months).toBe(1);
    expect(updated.dt_offset.days).toBe(5);
    expect(updated.dt_offset_field).toBe("保质天数");
    expect(updated.dt_offset_field_sign).toBe(-1);
    expect(updated.dt_half_width).toBe(false);
  });
});
