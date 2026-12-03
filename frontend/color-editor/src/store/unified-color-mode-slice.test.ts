import { describe, expect, it } from "vitest";
import {
  BICOLOR_RED,
  createDefaultUnifiedDocument,
  createDefaultUnifiedTextDeco,
  validateUnifiedDocument,
} from "../model/index.ts";
import {
  createUnifiedEditorStore,
  selectUnifiedBackground,
  selectUnifiedColorCapabilityMismatch,
  selectUnifiedColorMode,
  selectUnifiedDocument,
  selectUnifiedGroups,
  selectUnifiedHistoryDepth,
  selectUnifiedObjects,
  selectUnifiedPageFrame,
  selectUnifiedPendingColorDowngrade,
  selectUnifiedSelectedIds,
} from "./unified-store.ts";

function createRichFullColorStore() {
  const store = createUnifiedEditorStore(createDefaultUnifiedDocument({ colorMode: "full_color" }));
  store.getState().setBackground({
    kind: "pattern",
    pattern_id: "dots-01",
    primary_color: "#2266CC",
    secondary_color: "#FFFFFF",
    scale: 1,
    rotation_deg: 0,
  });
  store.getState().setPageFrame({
    frame_id: "frame-01",
    primary_color: "#2266CC",
    secondary_color: "#F39C12",
    inset_mm: 1,
    stroke_scale: 1,
  });
  store.getState().createAndAddObject("text", {
    id: "txt_black",
    content: "Black Title",
    color: "#000000",
    opacity: 1,
  });
  store.getState().createAndAddObject("text", {
    id: "txt_blue",
    content: "Blue Subtitle",
    color: "#1E88E5",
    opacity: 0.75,
    color_deco: {
      ...createDefaultUnifiedTextDeco(),
      style: "shadow_outline",
      stroke_color: "#E53935",
      shadow_color: "#1E88E5",
    },
  });
  store.getState().createAndAddObject("sticker", {
    id: "stk_1",
    sticker_id: "symbols-heart",
    palette_overrides: { body: "#E53935", accent: "#2266CC" },
  });
  store.getState().createAndAddObject("shape", {
    id: "shp_color",
    fill_color: "#2E7D32",
    stroke_color: "#1565C0",
    stroke_width_mm: 0.4,
  });
  store.getState().addTable({ id: "tbl_color", rows: 1, columns: 2, line_color: "#2E7D32" });
  store.getState().createGroup(["txt_blue", "stk_1"], { id: "grp_color", name: "彩色组" });
  store.getState().selectGroup("grp_color");
  return store;
}

describe("unified color mode slice", () => {
  it("silently upgrades monochrome -> bicolor -> full_color in a single undo step each", () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "monochrome" }),
    );
    store.getState().createAndAddObject("text", { id: "t1", content: "Mono" });
    const depth0 = selectUnifiedHistoryDepth(store.getState()).past;

    // Same mode is a no-op
    const same = store.getState().requestColorModeChange("monochrome");
    expect(same.ok && same.value.status === "unchanged").toBe(true);
    expect(selectUnifiedHistoryDepth(store.getState()).past).toBe(depth0);

    // Monochrome -> bicolor_black_red upgrades silently
    const up1 = store.getState().requestColorModeChange("bicolor_black_red");
    expect(up1.ok && up1.value.status === "applied").toBe(true);
    expect(selectUnifiedColorMode(store.getState())).toBe("bicolor_black_red");
    expect(selectUnifiedPendingColorDowngrade(store.getState())).toBeNull();
    expect(selectUnifiedHistoryDepth(store.getState()).past).toBe(depth0 + 1);

    // Bicolor -> full_color upgrades silently
    const up2 = store.getState().requestColorModeChange("full_color");
    expect(up2.ok && up2.value.status === "applied").toBe(true);
    expect(selectUnifiedColorMode(store.getState())).toBe("full_color");
    expect(selectUnifiedHistoryDepth(store.getState()).past).toBe(depth0 + 2);

    // Single undo steps back cleanly
    expect(store.getState().undo().ok).toBe(true);
    expect(selectUnifiedColorMode(store.getState())).toBe("bicolor_black_red");
    expect(store.getState().undo().ok).toBe(true);
    expect(selectUnifiedColorMode(store.getState())).toBe("monochrome");
  });

  it("short-circuits zero-impact downgrade without prompting and undoes in one step", () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "full_color" }),
    );
    store.getState().createAndAddObject("text", { id: "plain", content: "Pure Black" });
    const depthBefore = selectUnifiedHistoryDepth(store.getState()).past;

    const req = store.getState().requestColorModeChange("monochrome");
    expect(req.ok && req.value.status === "applied").toBe(true);
    expect(selectUnifiedColorMode(store.getState())).toBe("monochrome");
    expect(selectUnifiedPendingColorDowngrade(store.getState())).toBeNull();
    expect(selectUnifiedHistoryDepth(store.getState()).past).toBe(depthBefore + 1);

    expect(store.getState().undo().ok).toBe(true);
    expect(selectUnifiedColorMode(store.getState())).toBe("full_color");
  });

  it("downgrades full_color -> monochrome via convert in 1 atomic undo step", () => {
    const store = createRichFullColorStore();
    const beforeSnapshot = JSON.stringify(selectUnifiedDocument(store.getState()));
    const depthBefore = selectUnifiedHistoryDepth(store.getState()).past;

    const req = store.getState().requestColorModeChange("monochrome");
    expect(req.ok && req.value.status === "confirmation_required").toBe(true);
    const pending = selectUnifiedPendingColorDowngrade(store.getState());
    expect(pending?.targetMode).toBe("monochrome");
    expect((pending?.impact.totalAffected ?? 0) >= 6).toBe(true);
    // Document and history untouched until user confirms
    expect(selectUnifiedColorMode(store.getState())).toBe("full_color");
    expect(selectUnifiedHistoryDepth(store.getState()).past).toBe(depthBefore);

    const confirmed = store.getState().confirmColorModeDowngrade("convert");
    expect(confirmed.ok).toBe(true);
    expect(selectUnifiedColorMode(store.getState())).toBe("monochrome");
    expect(selectUnifiedPendingColorDowngrade(store.getState())).toBeNull();
    expect(selectUnifiedHistoryDepth(store.getState()).past).toBe(depthBefore + 1);
    expect(selectUnifiedBackground(store.getState())).toEqual({ kind: "color", color: "#FFFFFF" });
    expect(validateUnifiedDocument(selectUnifiedDocument(store.getState())).valid).toBe(true);

    // ONE single undo restores the entire original full_color document verbatim
    expect(store.getState().undo().ok).toBe(true);
    expect(selectUnifiedColorMode(store.getState())).toBe("full_color");
    expect(JSON.stringify(selectUnifiedDocument(store.getState()))).toBe(beforeSnapshot);
    expect(selectUnifiedHistoryDepth(store.getState()).past).toBe(depthBefore);

    // ONE redo re-applies exact monochrome converted state
    expect(store.getState().redo().ok).toBe(true);
    expect(selectUnifiedColorMode(store.getState())).toBe("monochrome");
    expect(validateUnifiedDocument(selectUnifiedDocument(store.getState())).valid).toBe(true);
  });

  it("downgrades full_color -> monochrome via remove in 1 undo step, pruning empty groups and selection", () => {
    const store = createRichFullColorStore();
    const beforeSnapshot = JSON.stringify(selectUnifiedDocument(store.getState()));
    const depthBefore = selectUnifiedHistoryDepth(store.getState()).past;

    expect(store.getState().requestColorModeChange("monochrome").ok).toBe(true);
    const confirmed = store.getState().confirmColorModeDowngrade("remove");
    expect(confirmed.ok).toBe(true);
    if (confirmed.ok) {
      expect(confirmed.value.removedObjectIds).toEqual(
        expect.arrayContaining(["txt_blue", "stk_1", "shp_color"]),
      );
      expect(confirmed.value.prunedGroupIds).toContain("grp_color");
    }

    expect(selectUnifiedColorMode(store.getState())).toBe("monochrome");
    expect(selectUnifiedBackground(store.getState())).toEqual({ kind: "color", color: "#FFFFFF" });
    expect(selectUnifiedPageFrame(store.getState())).toBeNull();
    // Pure black text & table preserved; colored group pruned; deleted IDs removed from selection
    expect(selectUnifiedObjects(store.getState()).some((o) => o.id === "txt_black")).toBe(true);
    expect(selectUnifiedObjects(store.getState()).some((o) => o.id === "stk_1")).toBe(false);
    expect(selectUnifiedDocument(store.getState()).table_groups).toHaveLength(1);
    expect(selectUnifiedGroups(store.getState())).toEqual([]);
    expect(selectUnifiedSelectedIds(store.getState())).toEqual([]);
    expect(selectUnifiedHistoryDepth(store.getState()).past).toBe(depthBefore + 1);
    expect(validateUnifiedDocument(selectUnifiedDocument(store.getState())).valid).toBe(true);

    // ONE single undo restores all deleted colored objects, pruned groups, background & frame
    expect(store.getState().undo().ok).toBe(true);
    expect(JSON.stringify(selectUnifiedDocument(store.getState()))).toBe(beforeSnapshot);
  });

  it("covers full_color -> bicolor_black_red and bicolor_black_red -> monochrome downgrades", () => {
    const store = createRichFullColorStore();
    const fullSnapshot = JSON.stringify(selectUnifiedDocument(store.getState()));

    // full_color -> bicolor_black_red (convert)
    expect(store.getState().requestColorModeChange("bicolor_black_red").ok).toBe(true);
    expect(store.getState().confirmColorModeDowngrade("convert").ok).toBe(true);
    expect(selectUnifiedColorMode(store.getState())).toBe("bicolor_black_red");
    expect(validateUnifiedDocument(selectUnifiedDocument(store.getState())).valid).toBe(true);

    // Add a red text element in bicolor mode, then downgrade bicolor -> monochrome
    store.getState().createAndAddObject("text", {
      id: "txt_red",
      content: "Red Alert",
      color: BICOLOR_RED,
    });
    const bicolorSnapshot = JSON.stringify(selectUnifiedDocument(store.getState()));

    const reqMono = store.getState().requestColorModeChange("monochrome");
    expect(reqMono.ok && reqMono.value.status === "confirmation_required").toBe(true);
    expect(store.getState().confirmColorModeDowngrade("remove").ok).toBe(true);
    expect(selectUnifiedColorMode(store.getState())).toBe("monochrome");
    expect(selectUnifiedObjects(store.getState()).some((o) => o.id === "txt_red")).toBe(false);
    expect(validateUnifiedDocument(selectUnifiedDocument(store.getState())).valid).toBe(true);

    // Undo back to bicolor (restores txt_red)
    expect(store.getState().undo().ok).toBe(true);
    expect(JSON.stringify(selectUnifiedDocument(store.getState()))).toBe(bicolorSnapshot);

    // Undo txt_red add, then undo full_color -> bicolor downgrade
    expect(store.getState().undo().ok).toBe(true);
    expect(store.getState().undo().ok).toBe(true);
    expect(JSON.stringify(selectUnifiedDocument(store.getState()))).toBe(fullSnapshot);

    // Also verify full_color -> bicolor_black_red (remove) and bicolor_black_red -> monochrome (convert)
    expect(store.getState().requestColorModeChange("bicolor_black_red").ok).toBe(true);
    const removeBicolor = store.getState().confirmColorModeDowngrade("remove");
    expect(removeBicolor.ok).toBe(true);
    expect(selectUnifiedColorMode(store.getState())).toBe("bicolor_black_red");
    expect(validateUnifiedDocument(selectUnifiedDocument(store.getState())).valid).toBe(true);
    expect(store.getState().undo().ok).toBe(true);
    expect(JSON.stringify(selectUnifiedDocument(store.getState()))).toBe(fullSnapshot);

    expect(store.getState().applyColorModeChange("bicolor_black_red", "convert").ok).toBe(true);
    store.getState().createAndAddObject("text", {
      id: "txt_red_conv",
      content: "Convert Me",
      color: BICOLOR_RED,
    });
    const preConv = JSON.stringify(selectUnifiedDocument(store.getState()));
    expect(store.getState().requestColorModeChange("monochrome").ok).toBe(true);
    expect(store.getState().confirmColorModeDowngrade("convert").ok).toBe(true);
    expect(selectUnifiedColorMode(store.getState())).toBe("monochrome");
    expect(validateUnifiedDocument(selectUnifiedDocument(store.getState())).valid).toBe(true);
    expect(store.getState().undo().ok).toBe(true);
    expect(JSON.stringify(selectUnifiedDocument(store.getState()))).toBe(preConv);
  });

  it("records capability mismatch when device-triggered downgrade is cancelled and works inside outer transactions", () => {
    const store = createRichFullColorStore();
    const depthBefore = selectUnifiedHistoryDepth(store.getState()).past;

    // Manual cancel keeps mode unchanged with no capability mismatch
    expect(store.getState().requestColorModeChange("monochrome", { trigger: "manual" }).ok).toBe(
      true,
    );
    store.getState().cancelColorModeDowngrade();
    expect(selectUnifiedColorMode(store.getState())).toBe("full_color");
    expect(selectUnifiedColorCapabilityMismatch(store.getState())).toBeNull();
    expect(selectUnifiedHistoryDepth(store.getState()).past).toBe(depthBefore);

    // Device change cancel keeps original color_mode and records mismatch notice
    expect(
      store.getState().requestColorModeChange("monochrome", {
        trigger: "device_change",
        deviceId: "printer-1",
        deviceName: "Mono Printer",
      }).ok,
    ).toBe(true);
    store.getState().cancelColorModeDowngrade();
    expect(selectUnifiedColorMode(store.getState())).toBe("full_color");
    expect(selectUnifiedColorCapabilityMismatch(store.getState())).toEqual({
      documentMode: "full_color",
      deviceMaxMode: "monochrome",
      deviceId: "printer-1",
      deviceName: "Mono Printer",
    });
    store.getState().clearColorCapabilityMismatch();
    expect(selectUnifiedColorCapabilityMismatch(store.getState())).toBeNull();

    // Confirming when no downgrade is pending fails cleanly
    const noPending = store.getState().confirmColorModeDowngrade("convert");
    expect(noPending.ok).toBe(false);
    if (!noPending.ok) expect(noPending.code).toBe("NO_PENDING_COLOR_DOWNGRADE");

    // Direct applyColorModeChange works inside an outer transaction as a single combined undo step
    expect(store.getState().beginTransaction("batch_switch").ok).toBe(true);
    expect(store.getState().updateCanvas({ width_mm: 90 }).ok).toBe(true);
    expect(store.getState().applyColorModeChange("monochrome", "convert").ok).toBe(true);
    expect(store.getState().commitTransaction().ok).toBe(true);
    expect(selectUnifiedHistoryDepth(store.getState()).past).toBe(depthBefore + 1);
    expect(store.getState().undo().ok).toBe(true);
    expect(selectUnifiedColorMode(store.getState())).toBe("full_color");
    expect(selectUnifiedDocument(store.getState()).canvas.width_mm).toBe(85);
  });

  it("supports print trigger and silent dismissal of pending downgrade without recording mismatch", () => {
    const store = createRichFullColorStore();

    // Print trigger cancel does not record capability mismatch
    const printReq = store.getState().requestColorModeChange("monochrome", {
      trigger: "print",
      deviceId: "pt-1",
      deviceName: "PT-P950NW",
    });
    expect(printReq.ok && printReq.value.status === "confirmation_required").toBe(true);
    expect(selectUnifiedPendingColorDowngrade(store.getState())?.trigger).toBe("print");
    store.getState().cancelColorModeDowngrade();
    expect(selectUnifiedPendingColorDowngrade(store.getState())).toBeNull();
    expect(selectUnifiedColorCapabilityMismatch(store.getState())).toBeNull();

    // Device trigger dismissed silently (e.g. leaving editor route) clears pending without mismatch
    expect(
      store.getState().requestColorModeChange("monochrome", {
        trigger: "device_change",
        deviceId: "pt-1",
        deviceName: "PT-P950NW",
      }).ok,
    ).toBe(true);
    store.getState().dismissPendingColorDowngrade();
    expect(selectUnifiedPendingColorDowngrade(store.getState())).toBeNull();
    expect(selectUnifiedColorCapabilityMismatch(store.getState())).toBeNull();
    expect(selectUnifiedColorMode(store.getState())).toBe("full_color");
  });
});
