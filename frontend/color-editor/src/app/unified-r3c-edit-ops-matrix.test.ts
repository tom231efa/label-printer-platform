// @vitest-environment happy-dom
import { afterEach, describe, expect, it, vi } from "vitest";
import { createSnippetFromSelection, placeUnifiedSnippet } from "../assets/unified-catalog.ts";
import {
  expandMarqueeSelectionInScope,
  getGroupBoundingBoxMm,
} from "../canvas/guides/group-editing.ts";
import { computeUnifiedBoxSnap } from "../canvas/guides/unified-snapping.ts";
import {
  buildRotateAroundBoundsUpdates,
  computeObjectsBounds,
} from "../features/inspector/index.ts";
import { computeStepScaleUpdates } from "../features/ribbon/index.ts";
import {
  createDefaultUnifiedDocument,
  isAutoFitActive,
  type UnifiedColorMode,
  type UnifiedObject,
} from "../model/index.ts";
import {
  clearBarcodeBitmapMetrics,
  computeRotatedBoxBoundsMm,
  createUnifiedEditorStore,
  type EffectiveObjectLayout,
  getAllBarcodeBitmapMetrics,
  registerBarcodeBitmapMetrics,
  resolveEffectiveDocumentLayout,
  type UnifiedEditorStoreApi,
} from "../store/index.ts";
import { alignToAreaOrTape } from "./unified-canvas-geometry-actions.ts";

const ALL_MODES: readonly UnifiedColorMode[] = ["monochrome", "bicolor_black_red", "full_color"];
type SubjectKind = "autofit_text" | "free_size_text" | "dynamic_barcode" | "datetime" | "shape";
const ALL_SUBJECTS: readonly SubjectKind[] = [
  "autofit_text",
  "free_size_text",
  "dynamic_barcode",
  "datetime",
  "shape",
];

interface RecordFixture {
  readonly label: "short" | "long";
  readonly row: Record<string, string>;
  readonly index: number;
  readonly now: Date;
  readonly barcodeWidthPx: number;
  readonly barcodeHeightPx: number;
}

const SHORT_RECORD: RecordFixture = {
  label: "short",
  row: { v: "I", code: "A1", off: "0" },
  index: 0,
  now: new Date("2026-06-15T08:00:00Z"),
  barcodeWidthPx: 84,
  barcodeHeightPx: 36,
};

const LONG_RECORD: RecordFixture = {
  label: "long",
  row: { v: "W".repeat(12), code: "LONG-CODE-128-999999", off: "10" },
  index: 1,
  now: new Date("2026-06-15T08:00:00Z"),
  barcodeWidthPx: 260,
  barcodeHeightPx: 36,
};

function installDeterministicCanvas() {
  const originalCreateElement = document.createElement.bind(document);
  const parseFontPx = (fontStr: string): number => {
    const m = fontStr.match(/(\d+(?:\.\d+)?)px/);
    return m ? Number(m[1]) : 16;
  };
  const spy = vi.spyOn(document, "createElement").mockImplementation(((tagName: string) => {
    const el = originalCreateElement(tagName);
    if (tagName.toLowerCase() === "canvas") {
      const canvas = el as HTMLCanvasElement;
      let currentFont = "400 16px sans-serif";
      const fakeCtx = {
        get font() {
          return currentFont;
        },
        set font(v: string) {
          currentFont = v;
        },
        textAlign: "left",
        textBaseline: "alphabetic",
        measureText: (text: string) => {
          const px = parseFontPx(currentFont);
          let width = 0;
          for (const ch of text) {
            if (ch === "W" || ch === "M") width += px * 0.95;
            else if (ch === "I" || ch === "l" || ch === "i") width += px * 0.28;
            else width += ch.charCodeAt(0) > 255 ? px : px * 0.6;
          }
          return {
            width,
            actualBoundingBoxAscent: px * 0.8,
            actualBoundingBoxDescent: px * 0.2,
            actualBoundingBoxLeft: 0,
            actualBoundingBoxRight: width,
          } as TextMetrics;
        },
      };
      Object.defineProperty(canvas, "getContext", {
        configurable: true,
        value: () => fakeCtx,
      });
    }
    return el;
  }) as typeof document.createElement);
  return () => spy.mockRestore();
}

function registerRecordBarcodeMetrics(id: string, rec: RecordFixture): void {
  registerBarcodeBitmapMetrics(id, {
    widthPx: rec.barcodeWidthPx,
    heightPx: rec.barcodeHeightPx,
    effectiveScale: 2,
    effectiveHeightPx: 30,
    headDpi: 300,
    feedDpi: 300,
  });
}

function setupScenario(
  colorMode: UnifiedColorMode,
  kind: SubjectKind,
  rec: RecordFixture,
): { store: UnifiedEditorStoreApi; subjectId: string } {
  clearBarcodeBitmapMetrics();
  const doc = createDefaultUnifiedDocument({
    colorMode,
    widthMm: 90,
    heightMm: 24,
    dpi: 300,
    marginPreset: "small",
    bleedMm: 0,
  });
  const store = createUnifiedEditorStore(doc);
  store.getState().setTextMeasureContext({ row: rec.row, index: rec.index, now: rec.now });
  const subjectId = "subj";
  if (kind === "autofit_text") {
    store.getState().createAndAddObject("text", {
      id: subjectId,
      content: "{{v}}",
      x_mm: 20,
      y_mm: 6,
      font_size_mm: 4,
    });
    store.getState().setObjectsAutoFit([subjectId], true);
  } else if (kind === "free_size_text") {
    store.getState().createAndAddObject("text", {
      id: subjectId,
      content: "{{v}}",
      text_box_mode: "free_size",
      fix_frame_size: false,
      wrap_text: false,
      align: "left",
      valign: "top",
      x_mm: 20,
      y_mm: 6,
      width_mm: 24,
      height_mm: 5,
      font_size_mm: 4,
    });
    store.getState().updateObject(subjectId, {
      x_mm: 20,
      y_mm: 6,
      width_mm: 24,
      height_mm: 5,
      text_box_mode: "free_size",
      fix_frame_size: false,
    });
  } else if (kind === "dynamic_barcode") {
    store.getState().createAndAddObject("barcode", {
      id: subjectId,
      symbology: "CODE_128",
      content: "{{code}}",
      size_mode: "px",
      scale: 2,
      bar_height: 30,
      include_text: false,
      x_mm: 20,
      y_mm: 8,
      width_mm: 7,
      height_mm: 3.1,
    });
    registerRecordBarcodeMetrics(subjectId, rec);
  } else if (kind === "datetime") {
    store.getState().createAndAddObject("datetime", {
      id: subjectId,
      dt_format: "YYYY-MM-DD",
      dt_update_mode: "at_print",
      dt_offset_field: "off",
      dt_offset_field_unit: "days",
      text_box_mode: "free_size",
      fix_frame_size: false,
      x_mm: 20,
      y_mm: 6,
      width_mm: 24,
      height_mm: 5,
      font_size_mm: 3.5,
    });
  } else {
    store.getState().createAndAddObject("shape", {
      id: subjectId,
      shape_kind: "rect",
      x_mm: 20,
      y_mm: 6,
      width_mm: 10,
      height_mm: 6,
    });
  }
  return { store, subjectId };
}

function getLayout(store: UnifiedEditorStoreApi, rec: RecordFixture) {
  return resolveEffectiveDocumentLayout(store.getState().document, {
    row: rec.row,
    index: rec.index,
    now: rec.now,
    barcodeMetricsById: getAllBarcodeBitmapMetrics(),
    layoutDpi: store.getState().document.canvas.dpi,
  });
}

function mustEntry(
  store: UnifiedEditorStoreApi,
  rec: RecordFixture,
  id: string,
): { entry: EffectiveObjectLayout; filledX: boolean; filledY: boolean } {
  const layout = getLayout(store, rec);
  const entry = layout.objectsById.get(id);
  if (!entry) throw new Error(`Missing layout entry ${id}`);
  const { left, right, top, bottom } = entry.occupiedBounds;
  return {
    entry,
    filledX: right - left >= layout.safeArea.width_mm - 0.2,
    filledY: bottom - top >= layout.safeArea.height_mm - 0.2,
  };
}

function getEffMap(store: UnifiedEditorStoreApi, rec: RecordFixture): Map<string, UnifiedObject> {
  const map = new Map<string, UnifiedObject>();
  for (const [id, entry] of getLayout(store, rec).objectsById) map.set(id, entry.effectiveObject);
  return map;
}

function getDesign(store: UnifiedEditorStoreApi, id: string): UnifiedObject {
  const found = store.getState().document.objects.find((o) => o.id === id);
  if (!found) throw new Error(`Missing object ${id}`);
  return found;
}

function addRect(
  store: UnifiedEditorStoreApi,
  id: string,
  x: number,
  y: number,
  w: number,
  h: number,
): void {
  store.getState().createAndAddObject("shape", { id, x_mm: x, y_mm: y, width_mm: w, height_mm: h });
}

afterEach(() => {
  clearBarcodeBitmapMetrics();
});

describe("R3c Broad Matrix B: all editing operations x 5 object kinds x short/long record x 3 color modes", () => {
  it("Record-independent design ops (copy/paste, snippet, group/ungroup, flip, nudge, field create) match across short and long records", () => {
    const restore = installDeterministicCanvas();
    try {
      for (const colorMode of ALL_MODES) {
        for (const kind of ALL_SUBJECTS) {
          const tag = `${colorMode}/${kind}`;

          // 1. Copy & Paste (+6, +2 mm)
          const cpS = setupScenario(colorMode, kind, SHORT_RECORD);
          const cpBeforeDesignS = structuredClone(getDesign(cpS.store, cpS.subjectId));
          const cpMetaS = mustEntry(cpS.store, SHORT_RECORD, cpS.subjectId);
          expect(cpS.store.getState().copyObjects([cpS.subjectId]).ok, tag).toBe(true);
          const pastedS = cpS.store.getState().pasteObjects({ dx: 6, dy: 2 });
          expect(pastedS.ok, `${tag} paste short`).toBe(true);
          const pastedIdS = pastedS.ok && pastedS.value[0] ? pastedS.value[0].id : "";
          if (kind === "dynamic_barcode") registerRecordBarcodeMetrics(pastedIdS, SHORT_RECORD);
          const pastedDesignS = structuredClone(getDesign(cpS.store, pastedIdS));
          const pastedEffS = mustEntry(cpS.store, SHORT_RECORD, pastedIdS).entry.effectiveObject;
          if (isAutoFitActive(pastedDesignS) && isAutoFitActive(cpBeforeDesignS)) {
            const aAfter = pastedDesignS.auto_fit_anchor;
            const aBefore = cpBeforeDesignS.auto_fit_anchor;
            expect(aAfter && aBefore, `${tag} anchor exists`).toBeTruthy();
            if (aAfter && aBefore) {
              expect(aAfter.x_mm - aBefore.x_mm, `${tag} paste anchor dx`).toBeCloseTo(6, 2);
              expect(aAfter.y_mm - aBefore.y_mm, `${tag} paste anchor dy`).toBeCloseTo(2, 2);
            }
          }
          if (!cpMetaS.filledX) {
            expect(
              pastedEffS.x_mm - cpMetaS.entry.effectiveObject.x_mm,
              `${tag} paste dx short`,
            ).toBeCloseTo(6, 2);
          }
          if (!cpMetaS.filledY) {
            expect(
              pastedEffS.y_mm - cpMetaS.entry.effectiveObject.y_mm,
              `${tag} paste dy short`,
            ).toBeCloseTo(2, 2);
          }

          const cpL = setupScenario(colorMode, kind, LONG_RECORD);
          const cpMetaL = mustEntry(cpL.store, LONG_RECORD, cpL.subjectId);
          expect(cpL.store.getState().copyObjects([cpL.subjectId]).ok, tag).toBe(true);
          const pastedL = cpL.store.getState().pasteObjects({ dx: 6, dy: 2 });
          expect(pastedL.ok, `${tag} paste long`).toBe(true);
          const pastedIdL = pastedL.ok && pastedL.value[0] ? pastedL.value[0].id : "";
          if (kind === "dynamic_barcode") registerRecordBarcodeMetrics(pastedIdL, LONG_RECORD);
          const pastedDesignL = getDesign(cpL.store, pastedIdL);
          expect({ ...pastedDesignL, id: "X" }, `${tag} paste design parity`).toEqual({
            ...pastedDesignS,
            id: "X",
          });
          const pastedEffL = mustEntry(cpL.store, LONG_RECORD, pastedIdL).entry.effectiveObject;
          if (!cpMetaL.filledX) {
            expect(
              pastedEffL.x_mm - cpMetaL.entry.effectiveObject.x_mm,
              `${tag} paste dx long`,
            ).toBeCloseTo(6, 2);
          }
          if (!cpMetaL.filledY) {
            expect(
              pastedEffL.y_mm - cpMetaL.entry.effectiveObject.y_mm,
              `${tag} paste dy long`,
            ).toBeCloseTo(2, 2);
          }

          // 2. Snippet create & place
          const snS = setupScenario(colorMode, kind, SHORT_RECORD);
          const snipS = createSnippetFromSelection(snS.store.getState().document, [snS.subjectId], {
            newId: () => "snip_fixed",
            now: () => 1700000000000,
          });
          const placedS = placeUnifiedSnippet(snS.store.getState().document, snipS, {
            newId: () => "placed_1",
          });
          const snL = setupScenario(colorMode, kind, LONG_RECORD);
          const snipL = createSnippetFromSelection(snL.store.getState().document, [snL.subjectId], {
            newId: () => "snip_fixed",
            now: () => 1700000000000,
          });
          const placedL = placeUnifiedSnippet(snL.store.getState().document, snipL, {
            newId: () => "placed_1",
          });
          expect(snipL, `${tag} snippet creation parity`).toEqual(snipS);
          expect(placedL, `${tag} snippet placement parity`).toEqual(placedS);

          // 3. Group & Ungroup
          const grpShort = setupScenario(colorMode, kind, SHORT_RECORD);
          const beforeGrpS = structuredClone(getDesign(grpShort.store, grpShort.subjectId));
          expect(grpShort.store.getState().createGroup([grpShort.subjectId]).ok, tag).toBe(true);
          expect(grpShort.store.getState().ungroupSelection().ok, tag).toBe(true);
          expect(getDesign(grpShort.store, grpShort.subjectId), `${tag} group short`).toEqual(
            beforeGrpS,
          );
          const grpLong = setupScenario(colorMode, kind, LONG_RECORD);
          expect(grpLong.store.getState().createGroup([grpLong.subjectId]).ok, tag).toBe(true);
          expect(grpLong.store.getState().ungroupSelection().ok, tag).toBe(true);
          expect(getDesign(grpLong.store, grpLong.subjectId), `${tag} group parity`).toEqual(
            beforeGrpS,
          );

          // 4. Flip X
          const flS = setupScenario(colorMode, kind, SHORT_RECORD);
          const flL = setupScenario(colorMode, kind, LONG_RECORD);
          if (kind === "dynamic_barcode") {
            expect(flS.store.getState().flipObjects([flS.subjectId], "x").ok).toBe(false);
            expect(flL.store.getState().flipObjects([flL.subjectId], "x").ok).toBe(false);
          } else {
            const flBeforeS = mustEntry(flS.store, SHORT_RECORD, flS.subjectId).entry
              .effectiveObject;
            expect(flS.store.getState().flipObjects([flS.subjectId], "x").ok, tag).toBe(true);
            expect(flL.store.getState().flipObjects([flL.subjectId], "x").ok, tag).toBe(true);
            expect(getDesign(flL.store, flL.subjectId), `${tag} flip parity`).toEqual(
              getDesign(flS.store, flS.subjectId),
            );
            const flAfterS = mustEntry(flS.store, SHORT_RECORD, flS.subjectId).entry
              .effectiveObject;
            expect(flAfterS.x_mm + flAfterS.width_mm / 2, `${tag} flip cx`).toBeCloseTo(
              flBeforeS.x_mm + flBeforeS.width_mm / 2,
              2,
            );
          }

          // 5. Keyboard nudge (+2, +1 mm)
          const nuS = setupScenario(colorMode, kind, SHORT_RECORD);
          const nuMetaS = mustEntry(nuS.store, SHORT_RECORD, nuS.subjectId);
          const objNuS = structuredClone(getDesign(nuS.store, nuS.subjectId));
          expect(
            nuS.store
              .getState()
              .updateObjects([
                { id: nuS.subjectId, patch: { x_mm: objNuS.x_mm + 2, y_mm: objNuS.y_mm + 1 } },
              ]).ok,
            tag,
          ).toBe(true);
          const nuAfterS = mustEntry(nuS.store, SHORT_RECORD, nuS.subjectId).entry.effectiveObject;
          const nuAfterDesignS = structuredClone(getDesign(nuS.store, nuS.subjectId));
          if (isAutoFitActive(objNuS) && isAutoFitActive(nuAfterDesignS)) {
            if (!nuMetaS.filledX) {
              expect(
                nuAfterS.x_mm - nuMetaS.entry.effectiveObject.x_mm,
                `${tag} nudge dx`,
              ).toBeCloseTo(2, 2);
            } else {
              expect(nuAfterDesignS.auto_fit_anchor?.x_mm).toBe(objNuS.auto_fit_anchor?.x_mm);
            }
            if (!nuMetaS.filledY) {
              expect(
                nuAfterS.y_mm - nuMetaS.entry.effectiveObject.y_mm,
                `${tag} nudge dy`,
              ).toBeCloseTo(1, 2);
            } else {
              expect(nuAfterDesignS.auto_fit_anchor?.y_mm).toBe(objNuS.auto_fit_anchor?.y_mm);
            }
          } else {
            expect(
              nuAfterS.x_mm - nuMetaS.entry.effectiveObject.x_mm,
              `${tag} nudge dx`,
            ).toBeCloseTo(2, 2);
            expect(
              nuAfterS.y_mm - nuMetaS.entry.effectiveObject.y_mm,
              `${tag} nudge dy`,
            ).toBeCloseTo(1, 2);
          }

          const nuL = setupScenario(colorMode, kind, LONG_RECORD);
          const objNuL = getDesign(nuL.store, nuL.subjectId);
          expect(
            nuL.store
              .getState()
              .updateObjects([
                { id: nuL.subjectId, patch: { x_mm: objNuL.x_mm + 2, y_mm: objNuL.y_mm + 1 } },
              ]).ok,
            tag,
          ).toBe(true);
          if (kind !== "autofit_text") {
            expect(getDesign(nuL.store, nuL.subjectId), `${tag} nudge parity`).toEqual(
              nuAfterDesignS,
            );
          }

          // 6. Field creation (Should-Fix #1)
          if (kind === "free_size_text" || kind === "datetime") {
            const crS = setupScenario(colorMode, kind, SHORT_RECORD);
            const crL = setupScenario(colorMode, kind, LONG_RECORD);
            const opts =
              kind === "datetime"
                ? { id: "new_field", dt_format: "YYYY/MM/DD", dt_offset_field: "off" }
                : { id: "new_field", content: "{{v}}" };
            const objType = kind === "datetime" ? "datetime" : "text";
            const addedS = crS.store.getState().createAndAddObject(objType, opts);
            const addedL = crL.store.getState().createAndAddObject(objType, opts);
            expect(addedS.ok && addedL.ok, `${tag} field create`).toBe(true);
            if (addedS.ok && addedL.ok) {
              expect(addedL.value, `${tag} field create parity`).toEqual(addedS.value);
            }
          }
        }
      }
    } finally {
      restore();
    }
  });

  it("Effective-box-driven ops (align, tape-align, distribute, equalize W/H, rotate, recenter, snap, marquee, step-scale) match visible semantics", () => {
    const restore = installDeterministicCanvas();
    try {
      for (const colorMode of ALL_MODES) {
        for (const kind of ALL_SUBJECTS) {
          for (const rec of [SHORT_RECORD, LONG_RECORD]) {
            const tag = `${colorMode}/${kind}/${rec.label}`;

            // 1. Align right to safe_area [1..89]
            const al = setupScenario(colorMode, kind, rec);
            const alBefore = structuredClone(getDesign(al.store, al.subjectId));
            expect(al.store.getState().alignObjects([al.subjectId], "right", "safe_area").ok).toBe(
              true,
            );
            const alAfter = getDesign(al.store, al.subjectId);
            expect(alAfter.width_mm, `${tag} align w`).toBe(alBefore.width_mm);
            expect(alAfter.height_mm, `${tag} align h`).toBe(alBefore.height_mm);
            expect(
              mustEntry(al.store, rec, al.subjectId).entry.occupiedBounds.right,
              `${tag} align right`,
            ).toBeCloseTo(89, 1);

            // 2. Align to tape start
            expect(alignToAreaOrTape(al.store, "align-tape-start", [al.subjectId]).ok).toBe(true);
            expect(
              mustEntry(al.store, rec, al.subjectId).entry.occupiedBounds.left,
              `${tag} align tape start`,
            ).toBeCloseTo(1, 1);

            // 3. Distribute horizontally between [2..6] and [74..78] (gap midpoint = 40mm)
            const dist = setupScenario(colorMode, kind, rec);
            addRect(dist.store, "a_left", 2, 4, 4, 4);
            addRect(dist.store, "a_right", 74, 4, 4, 4);
            expect(
              dist.store
                .getState()
                .distributeObjects(["a_left", dist.subjectId, "a_right"], "horizontal").ok,
              `${tag} distribute`,
            ).toBe(true);
            const dMeta = mustEntry(dist.store, rec, dist.subjectId);
            const expectedCenter = dMeta.filledX ? 45 : 40;
            expect(
              (dMeta.entry.occupiedBounds.left + dMeta.entry.occupiedBounds.right) / 2,
              `${tag} distribute center`,
            ).toBeCloseTo(expectedCenter, 1);

            // 4. Equalize W/H (subject as ref & subject as target)
            const eq = setupScenario(colorMode, kind, rec);
            addRect(eq.store, "eq_tgt", 4, 14, 12, 4);
            const refEff = mustEntry(eq.store, rec, eq.subjectId).entry.effectiveObject;
            expect(
              eq.store.getState().equalizeObjectSizes([eq.subjectId, "eq_tgt"], "both").ok,
              tag,
            ).toBe(true);
            const eqTgt = getDesign(eq.store, "eq_tgt");
            expect(eqTgt.width_mm, `${tag} equalize W`).toBeCloseTo(refEff.width_mm, 2);
            expect(eqTgt.height_mm, `${tag} equalize H`).toBeCloseTo(refEff.height_mm, 2);

            const eqRev = setupScenario(colorMode, kind, rec);
            addRect(eqRev.store, "eq_ref", 4, 14, 16, 6);
            eqRev.store.getState().reorderObjects(["eq_ref"], "back");
            const revBeforeEff = mustEntry(eqRev.store, rec, eqRev.subjectId).entry.effectiveObject;
            expect(
              eqRev.store.getState().equalizeObjectSizes(["eq_ref", eqRev.subjectId], "width").ok,
              `${tag} equalize target`,
            ).toBe(true);
            const revAfter = getDesign(eqRev.store, eqRev.subjectId);
            if (
              kind === "autofit_text" &&
              revAfter.type === "text" &&
              revBeforeEff.type === "text"
            ) {
              expect(revAfter.auto_fit, `${tag} equalize disables autofit`).toBe(false);
              expect(revAfter.font_size_mm, `${tag} equalize bakes font`).toBeCloseTo(
                revBeforeEff.font_size_mm,
                2,
              );
              expect(revAfter.width_mm, `${tag} equalize target w`).toBeCloseTo(16, 2);
            } else if (kind !== "dynamic_barcode") {
              expect(revAfter.width_mm, `${tag} equalize target w`).toBeCloseTo(16, 2);
            }

            // 5. Rotate +90 deg & group rotate-around-bounds helper
            const rot = setupScenario(colorMode, kind, rec);
            const rotBefore = structuredClone(getDesign(rot.store, rot.subjectId));
            const rotBeforeEff = mustEntry(rot.store, rec, rot.subjectId).entry.effectiveObject;
            const beforeCx = rotBeforeEff.x_mm + rotBeforeEff.width_mm / 2;
            const beforeCy = rotBeforeEff.y_mm + rotBeforeEff.height_mm / 2;
            expect(rot.store.getState().rotateObjects([rot.subjectId], 90).ok, tag).toBe(true);
            const rotAfter = getDesign(rot.store, rot.subjectId);
            expect(rotAfter.width_mm, `${tag} rotate w`).toBe(rotBefore.width_mm);
            expect(rotAfter.height_mm, `${tag} rotate h`).toBe(rotBefore.height_mm);
            const rotAfterMeta = mustEntry(rot.store, rec, rot.subjectId);
            const rotAfterEff = rotAfterMeta.entry.effectiveObject;
            const afterCx = rotAfterEff.x_mm + rotAfterEff.width_mm / 2;
            const afterCy = rotAfterEff.y_mm + rotAfterEff.height_mm / 2;
            if (isAutoFitActive(rotBefore) && isAutoFitActive(rotAfter)) {
              expect(rotAfter.auto_fit_anchor, `${tag} rotate anchor`).toEqual(
                rotBefore.auto_fit_anchor,
              );
            } else if (kind === "dynamic_barcode") {
              const rotSpanY =
                rotAfterMeta.entry.occupiedBounds.bottom - rotAfterMeta.entry.occupiedBounds.top;
              const expectedCy =
                rotSpanY <= 24
                  ? Math.max(rotSpanY / 2, Math.min(24 - rotSpanY / 2, beforeCy))
                  : beforeCy;
              expect(afterCx, `${tag} rotate cx`).toBeCloseTo(beforeCx, 1);
              expect(afterCy, `${tag} rotate cy`).toBeCloseTo(expectedCy, 1);
            } else {
              expect(afterCx, `${tag} rotate cx`).toBeCloseTo(beforeCx, 1);
              expect(afterCy, `${tag} rotate cy`).toBeCloseTo(beforeCy, 1);
            }

            const effMapBefore = getEffMap(rot.store, rec);
            const grpBounds = computeObjectsBounds([rotAfter], effMapBefore);
            expect(grpBounds).not.toBeNull();
            if (grpBounds) {
              expect(
                buildRotateAroundBoundsUpdates([rotAfter], grpBounds, -90, effMapBefore),
              ).toHaveLength(1);
            }

            // 6. Recenter on tape narrowing (24mm -> 10.16mm)
            const rc = setupScenario(colorMode, kind, rec);
            const rcBefore = structuredClone(getDesign(rc.store, rc.subjectId));
            expect(
              rc.store
                .getState()
                .applyDevicePaperSync(
                  { height_mm: 10.16, margins_mm: { top: 1, right: 1, bottom: 1, left: 1 } },
                  { recenterCrossAxis: true },
                ).ok,
              `${tag} recenter`,
            ).toBe(true);
            expect(getDesign(rc.store, rc.subjectId).width_mm).toBe(rcBefore.width_mm);
            const rcBounds = mustEntry(rc.store, rec, rc.subjectId).entry.occupiedBounds;
            if (rcBounds.bottom - rcBounds.top <= 8.21) {
              expect(rcBounds.top, `${tag} recenter top`).toBeGreaterThanOrEqual(0.9);
              expect(rcBounds.bottom, `${tag} recenter bottom`).toBeLessThanOrEqual(9.26);
            }

            // 7. Snapping, Marquee, Group bounds, Step-scale
            const sm = setupScenario(colorMode, kind, rec);
            const effMap = getEffMap(sm.store, rec);
            const subjEff = effMap.get(sm.subjectId);
            expect(subjEff).toBeDefined();
            if (subjEff) {
              const subjBox = computeRotatedBoxBoundsMm(subjEff);
              expect(
                expandMarqueeSelectionInScope(
                  sm.store.getState().document,
                  {
                    xMm: subjBox.left - 0.2,
                    yMm: subjBox.top - 0.2,
                    widthMm: subjBox.right - subjBox.left + 0.4,
                    heightMm: subjBox.bottom - subjBox.top + 0.4,
                  },
                  null,
                  effMap,
                ),
                `${tag} marquee`,
              ).toEqual([sm.subjectId]);

              const snapRes = computeUnifiedBoxSnap(
                { xMm: subjBox.right + 0.1, yMm: 14, widthMm: 5, heightMm: 4 },
                {
                  canvasWidthMm: 90,
                  canvasHeightMm: 24,
                  marginBox: { xMm: 1, yMm: 1, widthMm: 88, heightMm: 22 },
                  customGuides: [],
                  otherBoxes: [
                    {
                      xMm: subjBox.left,
                      yMm: subjBox.top,
                      widthMm: subjBox.right - subjBox.left,
                      heightMm: subjBox.bottom - subjBox.top,
                    },
                  ],
                  gridStepMm: 1,
                  snapToGrid: false,
                  thresholdMm: 0.5,
                },
              );
              expect(snapRes.snappedXMm, `${tag} snap`).toBeCloseTo(subjBox.right, 2);

              const grpRes = sm.store.getState().createGroup([sm.subjectId]);
              expect(grpRes.ok).toBe(true);
              if (grpRes.ok) {
                const gb = getGroupBoundingBoxMm(
                  sm.store.getState().document,
                  grpRes.value.id,
                  effMap,
                );
                expect(gb?.widthMm, `${tag} group bounds W`).toBeCloseTo(
                  subjBox.right - subjBox.left,
                  2,
                );
              }
            }

            const ss = setupScenario(colorMode, kind, rec);
            const ssUpdates = computeStepScaleUpdates(
              ss.store.getState(),
              ss.store.getState().document.objects,
              1.1,
            );
            expect(ssUpdates.length, `${tag} step-scale`).toBe(1);
            if (isAutoFitActive(getDesign(ss.store, ss.subjectId))) {
              expect(ssUpdates[0]?.patch.width_mm, `${tag} autofit no bake`).toBeUndefined();
            }
          }
        }
      }
    } finally {
      restore();
    }
  });

  it("Short-vs-long design comparison: differences in align/rotate match exact effective-box deltas", () => {
    const restore = installDeterministicCanvas();
    try {
      for (const colorMode of ALL_MODES) {
        for (const kind of ALL_SUBJECTS) {
          const tag = `${colorMode}/${kind}`;

          const alS = setupScenario(colorMode, kind, SHORT_RECORD);
          const beforeS = mustEntry(alS.store, SHORT_RECORD, alS.subjectId).entry;
          alS.store.getState().alignObjects([alS.subjectId], "right", "safe_area");
          const dS = structuredClone(getDesign(alS.store, alS.subjectId));

          const alL = setupScenario(colorMode, kind, LONG_RECORD);
          const beforeL = mustEntry(alL.store, LONG_RECORD, alL.subjectId).entry;
          alL.store.getState().alignObjects([alL.subjectId], "right", "safe_area");
          const dL = structuredClone(getDesign(alL.store, alL.subjectId));

          if (kind === "shape") {
            expect(dL, `${tag} shape align identical`).toEqual(dS);
          } else if (kind === "autofit_text") {
            const effCxS = beforeS.effectiveObject.x_mm + beforeS.effectiveObject.width_mm / 2;
            const effCxL = beforeL.effectiveObject.x_mm + beforeL.effectiveObject.width_mm / 2;
            const expectedDiff =
              effCxL +
              (89 - beforeL.occupiedBounds.right) -
              (effCxS + (89 - beforeS.occupiedBounds.right));
            expect(dL.x_mm - dS.x_mm, `${tag} align dx`).toBeCloseTo(expectedDiff, 1);
          } else {
            const expectedDiff =
              89 - beforeL.occupiedBounds.right - (89 - beforeS.occupiedBounds.right);
            expect(dL.x_mm - dS.x_mm, `${tag} align dx`).toBeCloseTo(expectedDiff, 1);
          }

          const rS = setupScenario(colorMode, kind, SHORT_RECORD);
          const rEffS = mustEntry(rS.store, SHORT_RECORD, rS.subjectId).entry.effectiveObject;
          rS.store.getState().rotateObjects([rS.subjectId], 90);
          const rdS = structuredClone(getDesign(rS.store, rS.subjectId));

          const rL = setupScenario(colorMode, kind, LONG_RECORD);
          const rEffL = mustEntry(rL.store, LONG_RECORD, rL.subjectId).entry.effectiveObject;
          rL.store.getState().rotateObjects([rL.subjectId], 90);
          const rdL = structuredClone(getDesign(rL.store, rL.subjectId));

          if (kind === "autofit_text" || kind === "dynamic_barcode" || kind === "shape") {
            expect(rdL, `${tag} rotate design identical`).toEqual(rdS);
          } else {
            const cxDiff = rEffL.x_mm + rEffL.width_mm / 2 - (rEffS.x_mm + rEffS.width_mm / 2);
            expect(rdL.x_mm - rdS.x_mm, `${tag} rotate dx`).toBeCloseTo(cxDiff, 1);
          }
        }
      }
    } finally {
      restore();
    }
  });
});
