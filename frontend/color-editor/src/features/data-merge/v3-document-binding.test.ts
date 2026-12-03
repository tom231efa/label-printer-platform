import { describe, expect, it } from "vitest";
import {
  BICOLOR_BLACK,
  BICOLOR_RED,
  createDefaultUnifiedDocument,
  MONO_BLACK,
  type UnifiedColorMode,
} from "../../model/index.ts";
import { createUnifiedEditorStore, type UnifiedMutationResult } from "../../store/index.ts";
import {
  bindPlaceholderText,
  EMPTY_VIEW_FILTER,
  evaluateDatasetView,
  normalizeEditableDataset,
} from "./mono-data-bridge.ts";
import {
  applyV3AutoMatch,
  buildCanvasDataContext,
  countV3FieldReferences,
  insertFieldPlaceholderInStore,
  resolveV3AutoMatchScope,
  syncV3RenamedColumn,
} from "./v3-document-binding.ts";

const ALL_COLOR_MODES: readonly UnifiedColorMode[] = [
  "monochrome",
  "bicolor_black_red",
  "full_color",
];

function unwrap<T>(res: UnifiedMutationResult<T>): T {
  if (!res.ok) throw new Error(`mutation failed: ${res.code}`);
  return res.value;
}

describe("v3-document-binding across all three color modes", () => {
  it.each(ALL_COLOR_MODES)(
    "builds live canvasDataContext and inserts placeholders without stripping color styling (%s)",
    (colorMode) => {
      const store = createUnifiedEditorStore(createDefaultUnifiedDocument({ colorMode }));
      const accentColor =
        colorMode === "full_color"
          ? "#1e66f5"
          : colorMode === "bicolor_black_red"
            ? BICOLOR_RED
            : MONO_BLACK;

      const textObj = unwrap(
        store.getState().createAndAddObject("text", {
          content: "Item: ",
          color: accentColor,
        }),
      );
      store.getState().selectObject(textObj.id);

      const inserted = insertFieldPlaceholderInStore(store, "SKU");
      expect(inserted.ok).toBe(true);
      expect(inserted.createdNew).toBe(false);

      const updatedText = store.getState().document.objects.find((o) => o.id === textObj.id);
      expect(updatedText?.type).toBe("text");
      if (updatedText?.type === "text") {
        expect(updatedText.content).toBe("Item: {{SKU}}");
        expect(updatedText.color).toBe(accentColor);
      }

      const ds = normalizeEditableDataset({
        columns: ["SKU", "Title"],
        rows: [
          ["CBL-01", "Fiber Patch"],
          ["CBL-02", "Power Cord"],
        ],
      });
      const view = evaluateDatasetView(ds, EMPTY_VIEW_FILTER);

      const ctx0 = buildCanvasDataContext(store.getState().document, view.visibleRows, 0, true);
      const ctx1 = buildCanvasDataContext(store.getState().document, view.visibleRows, 1, true);
      expect(ctx0.totalRecords).toBe(2);
      expect(ctx0.context.row.SKU).toBe("CBL-01");
      expect(ctx1.context.row.SKU).toBe("CBL-02");
      expect(bindPlaceholderText("Item: {{SKU}}", ctx0.context.row, ctx0.context.sequence, 0)).toBe(
        "Item: CBL-01",
      );
      expect(bindPlaceholderText("Item: {{SKU}}", ctx1.context.row, ctx1.context.sequence, 1)).toBe(
        "Item: CBL-02",
      );

      // Nothing selected -> inserts a brand-new text object with {{Title}}.
      store.getState().clearSelection();
      const created = insertFieldPlaceholderInStore(store, "Title");
      expect(created.ok).toBe(true);
      expect(created.createdNew).toBe(true);
      expect(store.getState().document.objects).toHaveLength(2);
      const added = store.getState().document.objects[1];
      expect(added?.type === "text" ? added.content : "").toBe("{{Title}}");
    },
  );

  it("syncs linked peer object when inserting a placeholder into a linked barcode", () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "full_color" }),
    );
    const barcode = unwrap(
      store.getState().createAndAddObject("barcode", {
        content: "BC-",
        link_id: "grp-link-1",
      }),
    );
    const peer = unwrap(
      store.getState().createAndAddObject("text", {
        content: "BC-",
        link_id: "grp-link-1",
      }),
    );
    store.getState().selectObject(barcode.id);

    const res = insertFieldPlaceholderInStore(store, "Code");
    expect(res.ok).toBe(true);
    const nextBarcode = store.getState().document.objects.find((o) => o.id === barcode.id);
    const nextPeer = store.getState().document.objects.find((o) => o.id === peer.id);
    expect(nextBarcode?.type === "barcode" ? nextBarcode.content : "").toBe("BC-{{Code}}");
    expect(nextPeer?.type === "text" ? nextPeer.content : "").toBe("BC-{{Code}}");
  });

  it("applies auto-match in order and name modes, respects selection scope and locks, and undoes in one step", () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "bicolor_black_red" }),
    );
    const t1 = unwrap(
      store.getState().createAndAddObject("text", {
        name: "SKU",
        content: "SKU",
        x_mm: 2,
        y_mm: 2,
        color: BICOLOR_RED,
      }),
    );
    const t2 = unwrap(
      store.getState().createAndAddObject("text", {
        name: "Title",
        content: "Product",
        x_mm: 2,
        y_mm: 10,
        color: BICOLOR_BLACK,
      }),
    );
    const posLocked = unwrap(
      store.getState().createAndAddObject("text", {
        name: "Code",
        content: "FixedPos",
        x_mm: 2,
        y_mm: 18,
        locked: true,
        edit_locked: false,
      }),
    );
    const editLocked = unwrap(
      store.getState().createAndAddObject("text", {
        name: "Locked",
        content: "Keep",
        x_mm: 30,
        y_mm: 18,
        locked: false,
        edit_locked: true,
      }),
    );

    // Scoped multi-selection check
    expect(resolveV3AutoMatchScope(store.getState().document, [t1.id]).scoped).toBe(false);
    expect(resolveV3AutoMatchScope(store.getState().document, [t1.id, t2.id]).scoped).toBe(true);

    // Auto-match by name across all objects: position-locked (edit_locked=false) is updated, edit_locked=true is skipped
    const nameRes = applyV3AutoMatch(store, ["Title", "SKU", "Code", "Locked"], "name");
    expect(nameRes.changed).toBe(true);
    expect(nameRes.matchedCount).toBe(3);
    expect(nameRes.skippedLocked).toBe(1);

    const objsAfter = store.getState().document.objects;
    expect((objsAfter.find((o) => o.id === t1.id) as { content: string }).content).toBe("{{SKU}}");
    expect((objsAfter.find((o) => o.id === t2.id) as { content: string }).content).toBe(
      "{{Title}}",
    );
    expect((objsAfter.find((o) => o.id === posLocked.id) as { content: string }).content).toBe(
      "{{Code}}",
    );
    expect((objsAfter.find((o) => o.id === editLocked.id) as { content: string }).content).toBe(
      "Keep",
    );
    // Bicolor red color preserved
    expect((objsAfter.find((o) => o.id === t1.id) as { color: string }).color).toBe(BICOLOR_RED);

    // Inserting field placeholder into a position-locked (!edit_locked) object appends to it in place
    store.getState().selectObject(posLocked.id);
    const insertLocked = insertFieldPlaceholderInStore(store, "Extra");
    expect(insertLocked.ok).toBe(true);
    expect(insertLocked.createdNew).toBe(false);
    expect(
      (store.getState().document.objects.find((o) => o.id === posLocked.id) as { content: string })
        .content,
    ).toBe("{{Code}}{{Extra}}");
    store.getState().undo();

    // Single undo step restores both objects simultaneously
    store.getState().undo();
    const objsRestored = store.getState().document.objects;
    expect((objsRestored.find((o) => o.id === t1.id) as { content: string }).content).toBe("SKU");
    expect((objsRestored.find((o) => o.id === t2.id) as { content: string }).content).toBe(
      "Product",
    );

    // Order-mode auto-match on scoped selection
    store.getState().setSelectedIds([t1.id, t2.id]);
    const orderRes = applyV3AutoMatch(store, ["FieldA", "FieldB"], "order");
    expect(orderRes.scoped).toBe(true);
    expect(orderRes.matchedCount).toBe(2);
    expect(
      (store.getState().document.objects.find((o) => o.id === t1.id) as { content: string })
        .content,
    ).toBe("{{FieldA}}");
    expect(
      (store.getState().document.objects.find((o) => o.id === t2.id) as { content: string })
        .content,
    ).toBe("{{FieldB}}");
  });

  it("renames column references across text, barcode, datetime offset, and table cells with single-step undo", () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "full_color" }),
    );
    const txt = unwrap(
      store.getState().createAndAddObject("text", { content: "Code: {{OldCol}}" }),
    );
    const bc = unwrap(store.getState().createAndAddObject("barcode", { content: "{{OldCol}}" }));
    const dt = unwrap(
      store.getState().createAndAddObject("datetime", {
        dt_offset_field: "OldCol",
      }),
    );
    const lockedTxt = unwrap(
      store.getState().createAndAddObject("text", {
        content: "{{OldCol}}",
        edit_locked: true,
      }),
    );
    const table = unwrap(store.getState().addTable({ rows: 1, columns: 2, x_mm: 2, y_mm: 20 }));
    store.getState().updateTableCell(table.id, { row: 0, col: 0 }, { text: "{{OldCol}}" });

    expect(countV3FieldReferences(store.getState().document, "OldCol")).toBe(5);

    const syncRes = syncV3RenamedColumn(store, "OldCol", "NewCol");
    expect(syncRes.changed).toBe(true);
    expect(syncRes.updatedObjects).toBeGreaterThanOrEqual(3);
    expect(syncRes.updatedTableCells).toBe(1);
    expect(syncRes.skippedLocked).toBe(1);

    const doc = store.getState().document;
    expect((doc.objects.find((o) => o.id === txt.id) as { content: string }).content).toBe(
      "Code: {{NewCol}}",
    );
    expect((doc.objects.find((o) => o.id === bc.id) as { content: string }).content).toBe(
      "{{NewCol}}",
    );
    expect(
      (doc.objects.find((o) => o.id === dt.id) as { dt_offset_field: string }).dt_offset_field,
    ).toBe("NewCol");
    // edit_locked object untouched
    expect((doc.objects.find((o) => o.id === lockedTxt.id) as { content: string }).content).toBe(
      "{{OldCol}}",
    );
    expect(doc.table_groups[0]?.cells[0]?.text).toBe("{{NewCol}}");

    // One undo reverts text, barcode, datetime, and table cell together
    store.getState().undo();
    const reverted = store.getState().document;
    expect((reverted.objects.find((o) => o.id === txt.id) as { content: string }).content).toBe(
      "Code: {{OldCol}}",
    );
    expect(reverted.table_groups[0]?.cells[0]?.text).toBe("{{OldCol}}");

    // Position-locked table still updates non-edit_locked cell on column rename, while skipping edit_locked cell
    store.getState().updateTableCell(table.id, { row: 0, col: 1 }, { text: "{{OldCol}}" });
    const cell1Obj = store
      .getState()
      .document.objects.find(
        (o) => o.table_group === table.id && o.table_cell?.row === 0 && o.table_cell?.col === 1,
      );
    expect(cell1Obj).toBeTruthy();
    if (cell1Obj) {
      store.getState().updateObject(cell1Obj.id, { edit_locked: true }, { allowLocked: true });
    }
    store.getState().setTableLocked(table.id, true);
    const lockedTableSync = syncV3RenamedColumn(store, "OldCol", "RenamedCol");
    expect(lockedTableSync.changed).toBe(true);
    expect(store.getState().document.table_groups[0]?.cells[0]?.text).toBe("{{RenamedCol}}");
    expect(store.getState().document.table_groups[0]?.cells[1]?.text).toBe("{{OldCol}}");
  });

  it("supports sequence-only preview (100 records) when no dataset is loaded", () => {
    const doc = createDefaultUnifiedDocument({ colorMode: "monochrome" });
    doc.sequence = {
      ...doc.sequence,
      enabled: true,
      field: "seq",
      start: 10,
      step: 5,
      digits: 4,
      zero_fill: true,
    };
    const info = buildCanvasDataContext(doc, [], 2, false);
    expect(info.totalRecords).toBe(100);
    expect(info.clampedRow).toBe(2);
    expect(info.context.index).toBe(2);
    expect(bindPlaceholderText("{{seq}}", info.context.row, info.context.sequence, 2)).toBe("0020");
  });
});
