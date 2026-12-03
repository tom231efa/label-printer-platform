import { describe, expect, it, vi } from "vitest";
import {
  createDefaultUnifiedDocument,
  type UnifiedDateTimeObject,
  type UnifiedLineObject,
  type UnifiedShapeObject,
  type UnifiedTextObject,
  validateUnifiedDocument,
} from "../model/index.ts";
import {
  createUnifiedEditorStore,
  createUnifiedObject,
  selectUnifiedIsDirty,
  type UnifiedNewObjectDefaultsRequest,
} from "./index.ts";

describe("store unified new-object defaults hook", () => {
  it("applies injected resolver defaults for text, datetime, shape, and line with explicit > user > built-in precedence", () => {
    const calls: UnifiedNewObjectDefaultsRequest[] = [];
    const resolver = vi.fn((req: UnifiedNewObjectDefaultsRequest) => {
      calls.push(req);
      if (req.type === "text") {
        return {
          font_family: "serif",
          font_size_mm: 8,
          bold: true,
          align: "center",
          color: "#1155CC",
          // Defensive: non-style fields returned by a faulty resolver must be stripped
          content: "MUST_IGNORE",
          x_mm: 99,
          width_mm: 99,
          id: "bad_id",
        };
      }
      if (req.type === "datetime") {
        return {
          font_family: "monospace",
          font_size_mm: 6,
          dt_format: "YYYY/MM/DD",
          dt_update_mode: "manual",
          dt_fixed_value: "MUST_IGNORE",
          dt_offset_field: "MUST_IGNORE",
        };
      }
      if (req.type === "shape") {
        return {
          stroke_color: "#224488",
          stroke_width_mm: 0.8,
          line_style: "dash",
          ...(req.shapeKind === "rect" ? { radius_mm: 3 } : {}),
        };
      }
      return {
        stroke_color: "#224488",
        stroke_width_mm: 0.9,
        start_cap: "circle",
        end_cap: "arrow_filled",
      };
    });

    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "full_color" }),
      { newObjectDefaultsResolver: resolver },
    );

    // Setting/replacing resolver must not mark document dirty or touch undo stack
    expect(selectUnifiedIsDirty(store.getState())).toBe(false);
    expect(store.getState().past).toHaveLength(0);

    // Text: user defaults apply, non-style keys ignored, explicit overrides & undefined-filtering work
    const t1 = store.getState().createAndAddObject("text", {
      content: "Custom",
      font_size_mm: undefined,
      align: "right",
    });
    expect(t1.ok).toBe(true);
    if (!t1.ok) return;
    const textObj = t1.value as UnifiedTextObject;
    expect(textObj.content).toBe("Custom");
    expect(textObj.font_family).toBe("serif");
    expect(textObj.font_size_mm).toBe(8);
    expect(textObj.bold).toBe(true);
    expect(textObj.align).toBe("right");
    expect(textObj.color).toBe("#1155CC");
    expect(textObj.x_mm).not.toBe(99);
    expect(textObj.id).not.toBe("bad_id");

    // DateTime
    const d1 = store.getState().createAndAddObject("datetime");
    expect(d1.ok).toBe(true);
    if (!d1.ok) return;
    const dtObj = d1.value as UnifiedDateTimeObject;
    expect(dtObj.font_family).toBe("monospace");
    expect(dtObj.font_size_mm).toBe(6);
    expect(dtObj.dt_format).toBe("YYYY/MM/DD");
    expect(dtObj.dt_fixed_value).toBe("");
    expect(dtObj.dt_offset_field).toBe("");

    // Shape: default shape_kind resolves as "rect" so radius_mm applies; explicit radius overrides it
    const sRect = store.getState().createAndAddObject("shape");
    expect(sRect.ok).toBe(true);
    if (!sRect.ok) return;
    expect((sRect.value as UnifiedShapeObject).radius_mm).toBe(3);
    expect((sRect.value as UnifiedShapeObject).stroke_width_mm).toBe(0.8);

    const sRound = store
      .getState()
      .createAndAddObject("shape", { shape_kind: "rect", radius_mm: 1.5 });
    expect(sRound.ok).toBe(true);
    if (!sRound.ok) return;
    expect((sRound.value as UnifiedShapeObject).radius_mm).toBe(1.5);
    expect((sRound.value as UnifiedShapeObject).stroke_width_mm).toBe(0.8);

    // Line: plain inherits caps; explicit caps override while keeping stroke defaults
    const lPlain = store.getState().createAndAddObject("line");
    expect(lPlain.ok).toBe(true);
    if (!lPlain.ok) return;
    expect((lPlain.value as UnifiedLineObject).start_cap).toBe("circle");
    expect((lPlain.value as UnifiedLineObject).end_cap).toBe("arrow_filled");
    expect((lPlain.value as UnifiedLineObject).stroke_width_mm).toBe(0.9);

    const lExplicit = store
      .getState()
      .createAndAddObject("line", { start_cap: "none", end_cap: "none" });
    expect(lExplicit.ok).toBe(true);
    if (!lExplicit.ok) return;
    expect((lExplicit.value as UnifiedLineObject).start_cap).toBe("none");
    expect((lExplicit.value as UnifiedLineObject).end_cap).toBe("none");
    expect((lExplicit.value as UnifiedLineObject).stroke_width_mm).toBe(0.9);

    // Non-defaultable types do not invoke resolver
    const beforeCalls = calls.length;
    const bc = store.getState().createAndAddObject("barcode", { content: "12345" });
    expect(bc.ok).toBe(true);
    expect(calls.length).toBe(beforeCalls);

    // Explicit opt-out skips resolver
    const optOut = store
      .getState()
      .createAndAddObject("text", undefined, { applyUserDefaults: false });
    expect(optOut.ok).toBe(true);
    if (!optOut.ok) return;
    expect(optOut.value.font_family).toBe("system-ui");
    expect(optOut.value.font_size_mm).toBe(4);
    expect(optOut.value.bold).toBe(false);

    expect(validateUnifiedDocument(store.getState().document).valid).toBe(true);
  });

  it("never overrides styled objects on addObject, paste, duplicate, snippet insert, loadDocument, undo/redo, or table creation/rebuild", () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "full_color" }),
    );
    store.getState().setNewObjectDefaultsResolver((req) => {
      if (req.type === "text") {
        return { font_size_mm: 12, bold: true, color: "#D62828", font_family: "serif" };
      }
      if (req.type === "shape") {
        return { stroke_width_mm: 2, stroke_color: "#D62828" };
      }
      return {};
    });

    // 1. addObject keeps exact incoming style (used by LayoutWizard & Snippets)
    const manualText = createUnifiedObject("text", store.getState().document, {
      content: "Styled",
      font_size_mm: 3,
      bold: false,
      color: "#000000",
      font_family: "system-ui",
    });
    const added = store.getState().addObject(manualText, { select: true });
    expect(added.ok).toBe(true);
    if (!added.ok) return;
    expect((added.value as UnifiedTextObject).font_size_mm).toBe(3);
    expect((added.value as UnifiedTextObject).bold).toBe(false);

    // 2. duplicateObjects & copy/paste keep original style
    const dup = store.getState().duplicateObjects([added.value.id]);
    expect(dup.ok).toBe(true);
    if (!dup.ok) return;
    expect((dup.value[0] as UnifiedTextObject).font_size_mm).toBe(3);
    expect((dup.value[0] as UnifiedTextObject).bold).toBe(false);

    store.getState().copyObjects([added.value.id]);
    const pasted = store.getState().pasteObjects();
    expect(pasted.ok).toBe(true);
    if (!pasted.ok) return;
    expect((pasted.value[0] as UnifiedTextObject).font_size_mm).toBe(3);
    expect((pasted.value[0] as UnifiedTextObject).bold).toBe(false);

    // 3. insertSnippet keeps snippet style
    const snip = store.getState().insertSnippet({ objects: [manualText] });
    expect(snip.ok).toBe(true);
    if (!snip.ok) return;
    expect((snip.value.objects[0] as UnifiedTextObject).font_size_mm).toBe(3);
    expect((snip.value.objects[0] as UnifiedTextObject).bold).toBe(false);

    // 4. addTable & updateTableCell keep table spec styles (not overridden by user defaults)
    const tbl = store.getState().addTable({ rows: 2, columns: 2, font_size_mm: 2.5 });
    expect(tbl.ok).toBe(true);
    if (!tbl.ok) return;
    const cellRes = store
      .getState()
      .updateTableCell(tbl.value.id, { row: 0, col: 0 }, { text: "CellA" });
    expect(cellRes.ok).toBe(true);
    const cellText = store
      .getState()
      .document.objects.find(
        (o): o is UnifiedTextObject => o.table_group === tbl.value.id && o.type === "text",
      );
    expect(cellText?.font_size_mm).toBe(2.5);
    expect(cellText?.bold).toBe(false);
    expect(cellText?.color).toBe("#000000");

    // 5. Undo/Redo preserves exact historical state
    store.getState().undo();
    store.getState().redo();
    const afterRedo = store
      .getState()
      .document.objects.find((o): o is UnifiedTextObject => o.id === added.value.id);
    expect(afterRedo?.font_size_mm).toBe(3);

    // 6. loadDocument & newDocument keep resolver attached without mutating loaded objects
    const snapshot = JSON.parse(JSON.stringify(store.getState().document));
    expect(store.getState().loadDocument(snapshot).ok).toBe(true);
    const reloaded = store
      .getState()
      .document.objects.find((o): o is UnifiedTextObject => o.id === added.value.id);
    expect(reloaded?.font_size_mm).toBe(3);
    expect(store.getState().newObjectDefaultsResolver).not.toBeNull();

    expect(store.getState().newDocument({ colorMode: "full_color" }).ok).toBe(true);
    expect(store.getState().newObjectDefaultsResolver).not.toBeNull();
    const freshAfterNew = store.getState().createAndAddObject("text");
    expect(freshAfterNew.ok).toBe(true);
    if (!freshAfterNew.ok) return;
    expect(freshAfterNew.value.font_size_mm).toBe(12);
    expect(freshAfterNew.value.bold).toBe(true);
  });

  it("falls back safely to built-in defaults if the injected resolver throws", () => {
    const store = createUnifiedEditorStore(createDefaultUnifiedDocument(), {
      newObjectDefaultsResolver: () => {
        throw new Error("storage failure");
      },
    });
    const res = store.getState().createAndAddObject("text", { content: "Safe" });
    expect(res.ok).toBe(true);
    if (!res.ok) return;
    expect(res.value.content).toBe("Safe");
    expect(res.value.font_family).toBe("system-ui");
    expect(res.value.font_size_mm).toBe(4);
  });
});
