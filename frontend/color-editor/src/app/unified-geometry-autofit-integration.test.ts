// @vitest-environment happy-dom
import { describe, expect, it } from "vitest";
import { EMPTY_ASSET_REGISTRY } from "../canvas/asset-registry.ts";
import { exportUnifiedPage, exportUnifiedPages, exportUnifiedPng } from "../canvas/export/index.ts";
import { collectExportBoundsWarnings } from "../canvas/export/unified-bounds-warnings.ts";
import { collectDocumentIssues } from "../features/status-bar/index.ts";
import { t } from "../i18n/index.ts";
import {
  createDefaultUnifiedDocument,
  type UnifiedDocument,
  type UnifiedTextObject,
} from "../model/index.ts";
import type { PrintCapabilities, PrintModeProfile } from "../shared-mono/index.ts";
import {
  computeAutoFitTextLayout,
  computeTextOccupiedBoundsMm,
  computeUnifiedDocumentFingerprint,
  createUnifiedEditorStore,
  evaluateDocumentBoundsIssues,
  resolveEffectiveAutoFitTextObject,
  resolveEffectiveAutoLengthDocument,
  resolveEffectiveDocumentLayout,
  resolveUnifiedSafeAreaBoxMm,
} from "../store/index.ts";
import { EPSON_CAPS_24, EPSON_PROFILE_24 } from "../store/unified-media-boundary-fixtures.ts";
import {
  installDeterministicCanvas2DStub,
  makeColorDeco,
  makeDataView,
  QL_62_BICOLOR_PROFILE,
  QL_62_CAPS,
  switchEpsonTapeWidth,
} from "./unified-geometry-autofit-test-helpers.ts";

describe("Cross-package integration: physical printable area + anchor auto-fit + text effects + unified auto-length", () => {
  it("1. auto-fit and overflow bounds combine unified QL 62 mm physical inset with text stroke and shadow", async () => {
    const restore = installDeterministicCanvas2DStub();
    try {
      // Zero user margins so ONLY the QL 62 mm 696-pin physical inset (1.54 mm cross, 2.96 mm feed) constrains layout.
      const doc = createDefaultUnifiedDocument({
        colorMode: "bicolor_black_red",
        widthMm: 100,
        heightMm: 62,
        dpi: 300,
        marginPreset: "none",
        bleedMm: 0,
      });
      doc.canvas.margins_mm = { top: 0, right: 0, bottom: 0, left: 0 };

      const safeArea = resolveUnifiedSafeAreaBoxMm(doc, QL_62_CAPS, QL_62_BICOLOR_PROFILE);
      expect(safeArea.guide.top).toBeCloseTo(1.536, 3);
      expect(safeArea.guide.bottom).toBeCloseTo(1.536, 3);
      expect(safeArea.guide.left).toBeCloseTo(0, 3);
      expect(safeArea.guide.right).toBeCloseTo(0, 3);

      // QL2 697-pin head yields exact 1.4937 mm cross physical inset via the same unified source.
      const ql2Safe = resolveUnifiedSafeAreaBoxMm(doc, QL_62_CAPS, QL_62_BICOLOR_PROFILE, {
        printablePins: 697,
      });
      expect(ql2Safe.guide.top).toBeCloseTo(1.4937, 3);
      expect(ql2Safe.guide.bottom).toBeCloseTo(1.4937, 3);

      const store = createUnifiedEditorStore(doc);
      store
        .getState()
        .setEditingMediaContext({ capabilities: QL_62_CAPS, profile: QL_62_BICOLOR_PROFILE });

      const plainRes = store.getState().createAndAddObject("text", {
        content: "QL",
        font_size_mm: 10,
        x_mm: 20,
        y_mm: 10,
        color: "#000000",
      });
      const strokedRes = store.getState().createAndAddObject("text", {
        content: "QL",
        font_size_mm: 10,
        x_mm: 20,
        y_mm: 10,
        color: "#000000",
        color_deco: makeColorDeco({ stroke_width_mm: 4 }),
      });
      expect(plainRes.ok && strokedRes.ok).toBe(true);
      if (!plainRes.ok || !strokedRes.ok) return;

      store.getState().setObjectsAutoFit([plainRes.value.id, strokedRes.value.id], true);
      const fittedDoc = store.getState().document;
      const plainObj = fittedDoc.objects.find(
        (o) => o.id === plainRes.value.id,
      ) as UnifiedTextObject;
      const strokedObj = fittedDoc.objects.find(
        (o) => o.id === strokedRes.value.id,
      ) as UnifiedTextObject;

      const noInsetLayout = computeAutoFitTextLayout(plainObj, fittedDoc.canvas, {
        colorMode: "bicolor_black_red",
      });
      const qlPlainLayout = computeAutoFitTextLayout(plainObj, fittedDoc.canvas, {
        colorMode: "bicolor_black_red",
        safeAreaMarginsMm: safeArea.guide,
      });
      const qlStrokedLayout = computeAutoFitTextLayout(strokedObj, fittedDoc.canvas, {
        colorMode: "bicolor_black_red",
        safeAreaMarginsMm: safeArea.guide,
      });
      expect(noInsetLayout && qlPlainLayout && qlStrokedLayout).toBeTruthy();
      if (!noInsetLayout || !qlPlainLayout || !qlStrokedLayout) return;

      // QL physical inset shrinks auto-fit font relative to raw 0-margin paper, and 4 mm stroke shrinks it further.
      expect(qlPlainLayout.font_size_mm).toBeLessThan(noInsetLayout.font_size_mm);
      expect(qlStrokedLayout.font_size_mm).toBeLessThan(qlPlainLayout.font_size_mm);

      const effStroked = resolveEffectiveAutoFitTextObject(strokedObj, fittedDoc.canvas, {
        colorMode: "bicolor_black_red",
        safeAreaMarginsMm: safeArea.guide,
      });
      const occ = computeTextOccupiedBoundsMm(effStroked, 300, "bicolor_black_red");
      expect(occ.top).toBeGreaterThanOrEqual(safeArea.y_mm - 0.05);
      expect(occ.bottom).toBeLessThanOrEqual(safeArea.y_mm + safeArea.height_mm + 0.05);
      expect(occ.left).toBeGreaterThanOrEqual(safeArea.x_mm - 0.05);
      expect(occ.right).toBeLessThanOrEqual(safeArea.x_mm + safeArea.width_mm + 0.05);

      // Status bar, bounds evaluator, and export warnings all stay clean for auto-fit stroked text.
      const qlTarget = { capabilities: QL_62_CAPS, profile: QL_62_BICOLOR_PROFILE };
      const cleanEval = evaluateDocumentBoundsIssues(fittedDoc, undefined, qlTarget);
      expect(cleanEval.paperOverflowIds.size).toBe(0);
      expect(cleanEval.marginOverflowIds.size).toBe(0);
      expect(collectExportBoundsWarnings(fittedDoc, qlTarget)).toEqual([]);

      // Now add a manual text whose box sits safely inside [1.54..60.46], but whose 3 mm stroke crosses y=1.54!
      const spillRes = store.getState().createAndAddObject("text", {
        content: "EDGE",
        font_size_mm: 5,
        x_mm: 10,
        y_mm: 2.0,
        color: "#000000",
        color_deco: makeColorDeco({ stroke_width_mm: 3 }),
      });
      expect(spillRes.ok).toBe(true);
      if (!spillRes.ok) return;

      const spillDoc = store.getState().document;
      const spillEval = evaluateDocumentBoundsIssues(spillDoc, undefined, qlTarget);
      expect(spillEval.marginOverflowIds.has(spillRes.value.id)).toBe(true);

      const statusIssues = collectDocumentIssues(spillDoc, qlTarget);
      expect(
        statusIssues.some(
          (it) => it.code === "margin_overflow" && it.targetObjectId === spillRes.value.id,
        ),
      ).toBe(true);

      const exportWarns = collectExportBoundsWarnings(spillDoc, qlTarget);
      expect(exportWarns).toContain(t("issues.doc.marginOverflow"));

      const pngRes = await exportUnifiedPng(spillDoc, {
        targetSpec: { ...qlTarget, includeBleed: false, draft: false },
        services: { assets: EMPTY_ASSET_REGISTRY },
      });
      expect(pngRes.warnings).toContain(t("issues.doc.marginOverflow"));

      // Full-color shadow spill also triggers overflow via the same unified pipeline.
      const shadowDoc = createDefaultUnifiedDocument({
        colorMode: "full_color",
        widthMm: 60,
        heightMm: 20,
        dpi: 300,
        marginPreset: "small",
        bleedMm: 0,
      });
      const shadowStore = createUnifiedEditorStore(shadowDoc);
      const shadowRes = shadowStore.getState().createAndAddObject("text", {
        content: "SH",
        font_size_mm: 6,
        x_mm: 10,
        y_mm: 10,
        color: "#000000",
        color_deco: makeColorDeco({
          style: "shadow",
          stroke_color: "#000000",
          shadow_offset_y_mm: 5,
          shadow_blur_mm: 1,
          shadow_opacity: 0.9,
        }),
      });
      expect(shadowRes.ok).toBe(true);
      if (!shadowRes.ok) return;
      const fcDoc = shadowStore.getState().document;
      expect(evaluateDocumentBoundsIssues(fcDoc).paperOverflowIds.has(shadowRes.value.id)).toBe(
        true,
      );
      expect(collectExportBoundsWarnings(fcDoc)).toContain(t("issues.doc.paperOverflow"));
    } finally {
      restore();
    }
  });

  it("2. tape-width switch with stroked/shadowed auto-fit text preserves anchor model, 1-step undo/redo, and printable containment", () => {
    const restore = installDeterministicCanvas2DStub();
    try {
      const base = createDefaultUnifiedDocument({
        colorMode: "monochrome",
        widthMm: 60,
        heightMm: 20.32,
        dpi: 360,
      });
      base.canvas.margins_mm = { top: 1, right: 1, bottom: 1, left: 1 };
      base.canvas.margin_uniform = true;
      base.canvas.margin_preset = "small";

      const store = createUnifiedEditorStore(base);
      store.getState().setEditingMediaContext({
        capabilities: EPSON_CAPS_24,
        profile: EPSON_PROFILE_24,
      });
      store.getState().setTextMeasureContext({ row: { col: "AB" }, index: 0 });

      // Cross-filling styled auto-fit text (mono outline + shadow)
      const styledRes = store.getState().createAndAddObject("text", {
        content: "{{col}}",
        font_size_mm: 5,
        x_mm: 24,
        y_mm: 5,
        mono_effect: "outline",
        outline_width_mm: 1.5,
        mono_shadow: true,
        mono_shadow_x_mm: 0.6,
        mono_shadow_y_mm: 1.8,
      });
      // X-filling (cross-movable) auto-fit text placed near bottom of 24 mm tape
      const longRes = store.getState().createAndAddObject("text", {
        content: "LONG-PRODUCT-CODE-2026-0001",
        font_size_mm: 3,
        x_mm: 10,
        y_mm: 14,
      });
      // Regular small shape placed near bottom of 24 mm tape
      const shapeRes = store.getState().createAndAddObject("shape", {
        x_mm: 3,
        y_mm: 15,
        width_mm: 4,
        height_mm: 3,
        shape_kind: "rect",
      });
      expect(styledRes.ok && longRes.ok && shapeRes.ok).toBe(true);
      if (!styledRes.ok || !longRes.ok || !shapeRes.ok) return;

      store.getState().setObjectsAutoFit([styledRes.value.id, longRes.value.id], true);
      const beforeDoc = store.getState().document;
      const beforePast = store.getState().past.length;
      const beforeStyled = beforeDoc.objects.find(
        (o) => o.id === styledRes.value.id,
      ) as UnifiedTextObject;
      const beforeLong = beforeDoc.objects.find(
        (o) => o.id === longRes.value.id,
      ) as UnifiedTextObject;
      const beforeShape = beforeDoc.objects.find((o) => o.id === shapeRes.value.id);
      if (!beforeShape) throw new Error("missing shape");

      const beforeStyledSnapshot = {
        font_size_mm: beforeStyled.font_size_mm,
        x_mm: beforeStyled.x_mm,
        y_mm: beforeStyled.y_mm,
        width_mm: beforeStyled.width_mm,
        height_mm: beforeStyled.height_mm,
        anchor: { ...beforeStyled.auto_fit_anchor },
      };
      const beforeLongSnapshot = {
        font_size_mm: beforeLong.font_size_mm,
        width_mm: beforeLong.width_mm,
        height_mm: beforeLong.height_mm,
        anchor: { ...beforeLong.auto_fit_anchor },
      };

      // Switch 24 mm -> 12 mm (printable height 10.16 mm, safe Y [1.0, 9.16], center 5.08)
      const switched = switchEpsonTapeWidth(store, 12);
      expect(switched.res.ok).toBe(true);
      expect(store.getState().past.length).toBe(beforePast + 1);

      const doc12 = store.getState().document;
      const styled12 = doc12.objects.find((o) => o.id === styledRes.value.id) as UnifiedTextObject;
      const long12 = doc12.objects.find((o) => o.id === longRes.value.id) as UnifiedTextObject;
      const shape12 = doc12.objects.find((o) => o.id === shapeRes.value.id);
      expect(shape12).toBeDefined();
      if (!shape12) return;

      // Anchor model: computed font size and box are NOT written back onto stored auto-fit objects
      expect(styled12.font_size_mm).toBe(beforeStyledSnapshot.font_size_mm);
      expect(styled12.width_mm).toBe(beforeStyledSnapshot.width_mm);
      expect(styled12.height_mm).toBe(beforeStyledSnapshot.height_mm);
      expect(styled12.x_mm).toBe(beforeStyledSnapshot.x_mm);
      expect(styled12.y_mm).toBe(beforeStyledSnapshot.y_mm);
      expect(long12.font_size_mm).toBe(beforeLongSnapshot.font_size_mm);
      expect(long12.width_mm).toBe(beforeLongSnapshot.width_mm);
      expect(long12.height_mm).toBe(beforeLongSnapshot.height_mm);

      // Anchors are updated cleanly: feed X preserved, cross Y strictly inside [1.0, 9.16]
      expect(styled12.auto_fit_anchor?.x_mm).toBe(beforeStyledSnapshot.anchor.x_mm);
      expect(styled12.auto_fit_anchor?.y_mm).toBeCloseTo(5.08, 2);
      expect(long12.auto_fit_anchor?.x_mm).toBe(beforeLongSnapshot.anchor.x_mm);
      expect(long12.auto_fit_anchor?.y_mm).toBeGreaterThanOrEqual(1 - 0.05);
      expect(long12.auto_fit_anchor?.y_mm).toBeLessThanOrEqual(9.16 + 0.05);

      // Regular fitting shape stays strictly inside the new [1.0, 9.16] printable area
      expect(shape12.y_mm).toBeGreaterThanOrEqual(1 - 0.05);
      expect(shape12.y_mm + shape12.height_mm).toBeLessThanOrEqual(9.16 + 0.05);

      // Effective rendered bounds (including outline & shadow) fit with 0 overflow issues
      const effStyled12 = resolveEffectiveAutoFitTextObject(styled12, doc12.canvas, {
        row: { col: "AB" },
        index: 0,
        colorMode: "monochrome",
      });
      const styledOcc12 = computeTextOccupiedBoundsMm(effStyled12, doc12.canvas.dpi, "monochrome", {
        row: { col: "AB" },
        index: 0,
      });
      expect(styledOcc12.top).toBeGreaterThanOrEqual(1 - 0.05);
      expect(styledOcc12.bottom).toBeLessThanOrEqual(9.16 + 0.05);

      const eval12 = evaluateDocumentBoundsIssues(
        doc12,
        { row: { col: "AB" }, index: 0 },
        { capabilities: switched.capabilities, profile: switched.profile },
      );
      expect(eval12.paperOverflowIds.size).toBe(0);
      expect(eval12.marginOverflowIds.size).toBe(0);

      // 1-step Undo restores exact pre-switch canvas, anchors, and shape position
      expect(store.getState().undo().ok).toBe(true);
      const undone = store.getState().document;
      expect(undone.canvas.height_mm).toBeCloseTo(20.32, 2);
      expect(
        (undone.objects.find((o) => o.id === styledRes.value.id) as UnifiedTextObject)
          .auto_fit_anchor,
      ).toEqual(beforeStyledSnapshot.anchor);
      expect(
        (undone.objects.find((o) => o.id === longRes.value.id) as UnifiedTextObject)
          .auto_fit_anchor,
      ).toEqual(beforeLongSnapshot.anchor);
      expect(undone.objects.find((o) => o.id === shapeRes.value.id)?.y_mm).toBeCloseTo(
        beforeShape.y_mm,
        3,
      );

      // 1-step Redo reproduces exact 12 mm canvas, anchors, and shape position
      expect(store.getState().redo().ok).toBe(true);
      const redone = store.getState().document;
      expect(redone.canvas.height_mm).toBeCloseTo(10.16, 2);
      expect(
        (redone.objects.find((o) => o.id === styledRes.value.id) as UnifiedTextObject)
          .auto_fit_anchor,
      ).toEqual(styled12.auto_fit_anchor);
      expect(
        (redone.objects.find((o) => o.id === longRes.value.id) as UnifiedTextObject)
          .auto_fit_anchor,
      ).toEqual(long12.auto_fit_anchor);
      expect(redone.objects.find((o) => o.id === shapeRes.value.id)?.y_mm).toBeCloseTo(
        shape12.y_mm,
        3,
      );
    } finally {
      restore();
    }
  });

  it("3. auto-length label with auto-fit text never mutates doc on record browse and matches canvas, single-page, and batch export lengths", async () => {
    const restore = installDeterministicCanvas2DStub();
    try {
      const rows = [
        { sku: "A1" },
        { sku: "SKU-2026-WAREHOUSE-LONGER-ITEM" },
        { sku: "B-42" },
      ] as const;
      const dataView = makeDataView(rows);
      const now = new Date("2026-06-15T10:00:00Z");

      const cases: Array<{
        readonly label: string;
        readonly colorMode: UnifiedDocument["color_mode"];
        readonly heightMm: number;
        readonly dpi: number;
        readonly capabilities: PrintCapabilities | null;
        readonly profile: PrintModeProfile | null;
      }> = [
        {
          label: "monochrome-epson-24mm",
          colorMode: "monochrome",
          heightMm: 20.32,
          dpi: 360,
          capabilities: EPSON_CAPS_24,
          profile: EPSON_PROFILE_24,
        },
        {
          label: "bicolor-ql-62mm",
          colorMode: "bicolor_black_red",
          heightMm: 62,
          dpi: 300,
          capabilities: QL_62_CAPS,
          profile: QL_62_BICOLOR_PROFILE,
        },
      ];

      for (const tc of cases) {
        const base = createDefaultUnifiedDocument({
          colorMode: tc.colorMode,
          widthMm: 50,
          heightMm: tc.heightMm,
          dpi: tc.dpi,
          bleedMm: 0,
        });
        base.canvas.length_mode = "auto";
        base.canvas.margins_mm =
          tc.colorMode === "bicolor_black_red"
            ? { top: 1.54, right: 2.96, bottom: 1.54, left: 2.96 }
            : { top: 1, right: 2, bottom: 1, left: 2 };

        const store = createUnifiedEditorStore(base);
        store.getState().setEditingMediaContext({
          capabilities: tc.capabilities,
          profile: tc.profile,
        });
        store.getState().setTextMeasureContext({ row: rows[0], index: 0, now });

        const added = store.getState().createAndAddObject("text", {
          content: "{{sku}}",
          font_size_mm: 6,
          x_mm: 5,
          y_mm: 4,
          ...(tc.colorMode === "bicolor_black_red"
            ? { color_deco: makeColorDeco({ stroke_width_mm: 1 }) }
            : { mono_effect: "outline" as const, outline_width_mm: 0.6 }),
        });
        expect(added.ok, tc.label).toBe(true);
        if (!added.ok) return;

        store.getState().setObjectsAutoFit([added.value.id], true);
        store.getState().markSaved();

        const baselineDocJson = JSON.stringify(store.getState().document);
        const baselineRev = store.getState().revision;
        const baselinePast = store.getState().past.length;
        const baselineFp = store.getState().savedFingerprint;

        // Shuffle browsing across records (read-only context switch; effective layout varies per record)
        const browsedLengths = new Map<number, number>();
        for (const idx of [1, 2, 0, 1, 2, 0]) {
          store.getState().setTextMeasureContext({ row: rows[idx], index: idx, now });
          const effLayout = resolveEffectiveDocumentLayout(store.getState().document, {
            capabilities: tc.capabilities,
            profile: tc.profile,
            row: rows[idx],
            index: idx,
            now,
          });
          browsedLengths.set(idx, effLayout.effectiveDocument.canvas.width_mm);
        }
        expect(
          browsedLengths.get(2) ?? 0,
          `${tc.label}: effective auto-length adapts per record`,
        ).toBeGreaterThan(browsedLengths.get(0) ?? 0);

        // Browsing records MUST NOT mutate document, revision, dirty state, or history
        const doc = store.getState().document;
        expect(JSON.stringify(doc), `${tc.label}: doc mutated`).toBe(baselineDocJson);
        expect(store.getState().revision, `${tc.label}: revision changed`).toBe(baselineRev);
        expect(store.getState().past.length, `${tc.label}: history polluted`).toBe(baselinePast);
        expect(computeUnifiedDocumentFingerprint(doc), `${tc.label}: dirty`).toBe(baselineFp);

        const targetSpec = {
          capabilities: tc.capabilities,
          profile: tc.profile,
          includeBleed: false,
          rasterizeMonochrome: false,
          draft: false,
        };
        const batch = await exportUnifiedPages(doc, { dataView, now }, targetSpec, {
          assets: EMPTY_ASSET_REGISTRY,
        });
        expect(batch.pages).toHaveLength(rows.length);

        const lengths: number[] = [];
        for (let idx = 0; idx < rows.length; idx += 1) {
          const row = rows[idx];
          const canvasDoc = resolveEffectiveAutoLengthDocument(doc, {
            capabilities: tc.capabilities,
            profile: tc.profile,
            row,
            index: idx,
            now,
          });
          const singlePage = await exportUnifiedPage(
            doc,
            targetSpec,
            { row, index: idx, now },
            { assets: EMPTY_ASSET_REGISTRY },
          );
          const singlePng = await exportUnifiedPng(doc, {
            targetSpec,
            dataContext: { row, index: idx, now },
            services: { assets: EMPTY_ASSET_REGISTRY },
          });
          const batchPage = batch.pages[idx];
          expect(batchPage, `${tc.label} row ${String(idx)}`).toBeDefined();
          if (!batchPage) continue;

          expect(singlePage.widthMm, `${tc.label} row ${String(idx)} singlePage`).toBeCloseTo(
            canvasDoc.canvas.width_mm,
            2,
          );
          expect(singlePng.widthMm, `${tc.label} row ${String(idx)} singlePng`).toBeCloseTo(
            canvasDoc.canvas.width_mm,
            2,
          );
          expect(batchPage.finalLengthMm, `${tc.label} row ${String(idx)} batch`).toBeCloseTo(
            canvasDoc.canvas.width_mm,
            2,
          );
          lengths.push(canvasDoc.canvas.width_mm);
        }

        // Long SKU (row 1) produces a strictly longer auto-length label than short SKU (row 0)
        expect(lengths[1]).toBeGreaterThan(lengths[0] ?? 0);
      }
    } finally {
      restore();
    }
  });

  it("4. browsing records and saving/restoring draft yields identical persisted doc and rendered output for the same record", async () => {
    const restore = installDeterministicCanvas2DStub();
    try {
      const rows = [{ col: "X" }, { col: "W".repeat(16) }, { col: "M".repeat(24) }] as const;
      const dataView = makeDataView(rows);
      const now = new Date("2026-06-15T12:00:00Z");

      const base = createDefaultUnifiedDocument({
        colorMode: "bicolor_black_red",
        widthMm: 80,
        heightMm: 62,
        dpi: 300,
        marginPreset: "none",
        bleedMm: 0,
      });
      base.canvas.margins_mm = { top: 0, right: 0, bottom: 0, left: 0 };

      const store = createUnifiedEditorStore(base);
      store
        .getState()
        .setEditingMediaContext({ capabilities: QL_62_CAPS, profile: QL_62_BICOLOR_PROFILE });
      store.getState().setTextMeasureContext({ row: rows[0], index: 0, now });

      const added = store.getState().createAndAddObject("text", {
        content: "{{col}}",
        font_size_mm: 8,
        x_mm: 48,
        y_mm: 20,
        color: "#000000",
        color_deco: makeColorDeco({ stroke_width_mm: 2 }),
      });
      expect(added.ok).toBe(true);
      if (!added.ok) return;

      store.getState().setObjectsAutoFit([added.value.id], true);
      store.getState().updateObject(added.value.id, { x_mm: 44.5 });
      store.getState().markSaved();

      const targetSpec = {
        capabilities: QL_62_CAPS,
        profile: QL_62_BICOLOR_PROFILE,
        includeBleed: false,
        draft: false,
      };
      const renderRec0 = async (doc: UnifiedDocument) => {
        const single = await exportUnifiedPage(
          doc,
          targetSpec,
          { row: rows[0], index: 0, now },
          { assets: EMPTY_ASSET_REGISTRY },
        );
        const batch = await exportUnifiedPages(doc, { dataView, now }, targetSpec, {
          assets: EMPTY_ASSET_REGISTRY,
        });
        return {
          singlePng: single.pngBase64,
          batchRec0Png: batch.pages[0]?.pngBase64 ?? null,
          batchRec1Png: batch.pages[1]?.pngBase64 ?? null,
        };
      };

      const baselineJson = JSON.stringify(store.getState().document);
      const baselineRender = await renderRec0(store.getState().document);
      expect(baselineRender.singlePng).toBeTruthy();
      expect(baselineRender.singlePng).toBe(baselineRender.batchRec0Png);

      // Shuffle record browsing, then perform 3 draft save/restore cycles into fresh stores
      for (const idx of [1, 2, 0, 2, 1]) {
        store.getState().setTextMeasureContext({ row: rows[idx], index: idx, now });
        const effObj = resolveEffectiveDocumentLayout(store.getState().document, {
          capabilities: QL_62_CAPS,
          profile: QL_62_BICOLOR_PROFILE,
          row: rows[idx],
          index: idx,
          now,
        }).objectsById.get(added.value.id)?.effectiveObject;
        expect(effObj?.type).toBe("text");
      }
      expect(JSON.stringify(store.getState().document)).toBe(baselineJson);

      let savedDraftJson = JSON.stringify(store.getState().document);
      for (let cycle = 0; cycle < 3; cycle += 1) {
        const restoredStore = createUnifiedEditorStore();
        restoredStore
          .getState()
          .setEditingMediaContext({ capabilities: QL_62_CAPS, profile: QL_62_BICOLOR_PROFILE });
        // Restore while viewing a different record (index 2), then browse back to record 0
        restoredStore.getState().setTextMeasureContext({ row: rows[2], index: 2, now });
        const loaded = restoredStore.getState().loadDocument(savedDraftJson);
        expect(loaded.ok, `cycle ${String(cycle)} loadDocument`).toBe(true);
        restoredStore.getState().setTextMeasureContext({ row: rows[0], index: 0, now });

        const restoredDoc = restoredStore.getState().document;
        savedDraftJson = JSON.stringify(restoredDoc);
        expect(savedDraftJson, `cycle ${String(cycle)} persisted doc drifted`).toBe(baselineJson);

        const cycleRender = await renderRec0(restoredDoc);
        expect(cycleRender.singlePng, `cycle ${String(cycle)} single render`).toBe(
          baselineRender.singlePng,
        );
        expect(cycleRender.batchRec0Png, `cycle ${String(cycle)} batch rec0`).toBe(
          baselineRender.batchRec0Png,
        );
        expect(cycleRender.batchRec1Png, `cycle ${String(cycle)} batch rec1`).toBe(
          baselineRender.batchRec1Png,
        );
      }
    } finally {
      restore();
    }
  });
});
