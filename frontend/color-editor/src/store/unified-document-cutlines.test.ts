import { describe, expect, it } from "vitest";
import { createDefaultUnifiedDocument } from "../model/index.ts";
import {
  createUnifiedEditorStore,
  selectUnifiedSelectedCutLine,
  selectUnifiedSelectedCutLineId,
} from "./index.ts";

describe("unified store cut-line CRUD, selection, and undo/redo (F6-1)", () => {
  it("adds, selects, updates, deletes, and undoes/redoes cut lines with mutual object selection exclusion", () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "full_color", widthMm: 85, heightMm: 50 }),
    );

    const textRes = store.getState().createAndAddObject("text", { content: "A" }, { select: true });
    expect(textRes.ok).toBe(true);
    expect(store.getState().selectedIds).toHaveLength(1);

    const addRes = store.getState().addCutLine(
      {
        shape: "rounded_rectangle",
        x_mm: 10,
        y_mm: 8,
        width_mm: 30,
        height_mm: 20,
        corner_radius_mm: 4,
      },
      { select: true },
    );
    expect(addRes.ok).toBe(true);
    if (!addRes.ok) return;

    const cutId = addRes.value.id;
    // Selecting a cut line clears ordinary object selection
    expect(store.getState().selectedIds).toEqual([]);
    expect(selectUnifiedSelectedCutLineId(store.getState())).toBe(cutId);
    expect(selectUnifiedSelectedCutLine(store.getState())?.corner_radius_mm).toBe(4);

    // Move + resize + clamp corner radius inside one transaction
    store.getState().beginTransaction("cutline-transform");
    const updRes = store.getState().updateCutLine(cutId, {
      x_mm: 15,
      y_mm: 12,
      width_mm: 10,
      height_mm: 6,
      corner_radius_mm: 99,
      rotation_deg: 30,
    });
    expect(updRes.ok).toBe(true);
    store.getState().commitTransaction();

    const updated = selectUnifiedSelectedCutLine(store.getState());
    expect(updated?.x_mm).toBe(15);
    expect(updated?.y_mm).toBe(12);
    expect(updated?.width_mm).toBe(10);
    expect(updated?.height_mm).toBe(6);
    expect(updated?.corner_radius_mm).toBe(3); // clamped to min(w, h) / 2
    expect(updated?.rotation_deg).toBe(30);

    // Undo restores previous geometry in one step
    expect(store.getState().undo().ok).toBe(true);
    expect(selectUnifiedSelectedCutLine(store.getState())?.x_mm).toBe(10);
    expect(selectUnifiedSelectedCutLine(store.getState())?.width_mm).toBe(30);

    // Redo reapplies transform
    expect(store.getState().redo().ok).toBe(true);
    expect(selectUnifiedSelectedCutLine(store.getState())?.x_mm).toBe(15);

    // Selecting an ordinary object clears cut-line selection
    if (textRes.ok) {
      store.getState().setSelectedIds([textRes.value.id]);
      expect(selectUnifiedSelectedCutLineId(store.getState())).toBeNull();
    }

    // Re-select and delete cut line; selection prunes cleanly, undo brings it back
    store.getState().selectCutLine(cutId);
    expect(selectUnifiedSelectedCutLineId(store.getState())).toBe(cutId);
    expect(store.getState().removeCutLine(cutId).ok).toBe(true);
    expect(store.getState().document.canvas.cut_lines).toBeUndefined();
    expect(selectUnifiedSelectedCutLineId(store.getState())).toBeNull();

    expect(store.getState().undo().ok).toBe(true);
    expect(store.getState().document.canvas.cut_lines).toHaveLength(1);
  });
});
