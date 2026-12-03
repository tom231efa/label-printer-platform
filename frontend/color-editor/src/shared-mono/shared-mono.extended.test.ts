import symbolsArrows from "@mono/symbols-arrows.json";
import templatesArchive from "@mono/templates-archive.json";
import { describe, expect, it } from "vitest";
import { cutModeArt } from "./cut-mode-art.ts";
import { nativePieceGeometry } from "./design-match.ts";
import { canFlipObject, LAYER_DIRECTIONS } from "./editor-arrange.ts";
import {
  applyBarcodePartialSequence,
  inspectBarcodeNumberSelection,
} from "./editor-barcode-sequence.ts";
import { filterTemplates, readTemplatePack } from "./editor-builtin-templates.ts";
import { CSS_PX_PER_MM, editorViewScale, rasterGeometry } from "./editor-canvas.ts";
import { resolveGuideDrop, snapRectToGuides } from "./editor-canvas-guides.ts";
import { evaluateDataView, FILTER_OPERATORS, parseDecimal } from "./editor-data-model.ts";
import { createEmptyDataset } from "./editor-data-ops.ts";
import { buildFontFamilyStack, normalizeFontName } from "./editor-fonts.ts";
import { FRAME_STYLES, framePaths, frameSvg } from "./editor-frames.ts";
import { DEFAULT_BG_TOLERANCE, removeBorderBackground } from "./editor-image-key.ts";
import { defaultTableSpec, tileGeometry } from "./editor-layouts.ts";
import { evaluateMarginEdit, inspectMarginGroups } from "./editor-margins.ts";
import { createObject, newDocument } from "./editor-model.ts";
import { nativeRequest, pageCutStatus } from "./editor-native-print.ts";
import { overlayPalette, parseHexRgb, rgbLuminance } from "./editor-overlay-palette.ts";
import {
  buildEditorHash,
  COLOR_CAPABILITY,
  monoEditorPrinterSupport,
  parseEditorHashParams,
  printerColorCapability,
} from "./editor-routing.ts";
import { buildSymbolLibrary, compileSymbol, searchSymbols, symbolSvg } from "./editor-symbols.ts";
import { applyBorderPreset, resolveTableBorders } from "./editor-table-borders.ts";
import { defaultCellBarcode, defaultCellDateTime } from "./editor-table-cell-content.ts";
import { DEFAULT_TAPE_PREVIEW, resolveTapePreview } from "./editor-tape-preview.ts";
import { labelStyleArt } from "./label-style-art.ts";
import { CABLE_SCENES } from "./label-style-art-cable.ts";
import { LABEL_STROKE, rect as svgRect } from "./label-style-art-parts.ts";
import { RIBBON_DEFAULTS } from "./label-style-params.ts";
import { defaultPrintSettings, normalizePrintSettings } from "./print-configuration.ts";
import { coordinatePrintSettings, cutUiFromSettings } from "./print-coordination.ts";
import { poolPeerReason, schedulingStrategy } from "./print-pool.ts";
import { PRIMARY_VARIANT_ID, profileKey } from "./print-pool-variants.ts";
import { jobCutStatus, printProfile } from "./print-settings.ts";
import { utf8ByteLength } from "./print-settings-ql2.ts";
import { describeLook, supplyArt } from "./supply-art.ts";
import { buildSupplyCatalog, formatWidthMm } from "./supply-select.ts";

describe("shared-mono extended pure modules and assets", () => {
  it("runs margins, arrange, table borders/cells, barcode-sequence, data, and guides", () => {
    const doc = newDocument();
    expect(inspectMarginGroups(doc).margins.left).toBeGreaterThanOrEqual(0);
    expect(evaluateMarginEdit(doc, { axis: "horizontal", valueMm: 2, locked: true }).ok).toBe(true);

    expect(LAYER_DIRECTIONS).toContain("front");
    expect(canFlipObject(createObject("rect", doc))).toBe(true);

    const spec = defaultTableSpec(doc, { rows: 2, columns: 2 });
    expect(applyBorderPreset(spec, "outer_thick").outer.width_mm).toBe(0.5);
    expect(resolveTableBorders(spec).outer.width_mm).toBe(0.5);
    expect(defaultCellBarcode().symbology).toBe("CODE_128");
    expect(defaultCellDateTime().dt_format).toBe("YYYY-MM-DD");

    expect(inspectBarcodeNumberSelection("ABC001", 3, 6)).toMatchObject({
      valid: true,
      digits: "001",
    });
    expect(
      applyBarcodePartialSequence({ text: "ABC001", selectionStart: 3, selectionEnd: 6 }).preview,
    ).toEqual(["ABC001", "ABC002", "ABC003"]);

    expect(FILTER_OPERATORS.length).toBeGreaterThan(0);
    expect(parseDecimal("12.34")).toEqual({ sign: 1, intPart: "12", fracPart: "34" });
    expect(evaluateDataView(createEmptyDataset().data).allRows.length).toBeGreaterThan(0);

    expect(
      snapRectToGuides(
        { x_mm: 10.1, y_mm: 2, width_mm: 5, height_mm: 4 },
        [{ id: "g1", axis: "x", pos_mm: 10 }],
        0.5,
      ).snappedX,
    ).toBe(true);
    expect(resolveGuideDrop([], { axis: "x", posMm: 10, maxMm: 50 }).action).toBe("add");
  });

  it("runs symbols, frames, templates, fonts, image/tape/overlay, print-pool, supply, and routing", () => {
    const symLib = buildSymbolLibrary([symbolsArrows]);
    expect(symLib.all.length).toBeGreaterThan(0);
    expect(searchSymbols(symLib, "箭头").length).toBeGreaterThan(0);
    expect(compileSymbol(symbolsArrows.symbols[0]?.d ?? "").length).toBeGreaterThan(0);
    const firstSymbol = symLib.all[0];
    expect(firstSymbol).toBeDefined();
    if (firstSymbol) expect(symbolSvg(firstSymbol)).toContain("<svg");

    const firstFrame = FRAME_STYLES[0];
    expect(firstFrame).toBeDefined();
    expect(framePaths(firstFrame?.id ?? "single", 100, 40, 2, 0).length).toBeGreaterThan(0);
    expect(frameSvg(firstFrame?.id ?? "single")).toContain("<svg");

    const archiveTemplates = readTemplatePack(templatesArchive);
    expect(filterTemplates(archiveTemplates, { category: "archive" }).length).toBe(
      archiveTemplates.length,
    );

    expect(CSS_PX_PER_MM).toBeCloseTo(3.7795275591, 6);
    expect(rasterGeometry(newDocument()).width).toBeGreaterThan(0);
    expect(editorViewScale(newDocument())).toBeGreaterThan(0);
    expect(tileGeometry(600, 200, 360, { width_mm: 20, height_mm: 12 }).length).toBeGreaterThan(0);

    expect(DEFAULT_BG_TOLERANCE).toBe(36);
    expect(removeBorderBackground(new Uint8ClampedArray(16), 2, 2).data).toHaveLength(16);
    expect(resolveTapePreview({ enabled: false })).toEqual(DEFAULT_TAPE_PREVIEW);
    expect(rgbLuminance(parseHexRgb("#ffffff") ?? [0, 0, 0])).toBeCloseTo(1, 3);
    expect(overlayPalette(DEFAULT_TAPE_PREVIEW).selection).toBeTruthy();
    expect(normalizeFontName("  Noto Sans  ")).toBe("Noto Sans");
    expect(buildFontFamilyStack("Noto Sans")).toContain("Noto Sans");

    expect(RIBBON_DEFAULTS.defaultLengthMm).toBeGreaterThan(0);
    expect(labelStyleArt("cable_wrap")).toContain("<svg");
    expect(Object.keys(CABLE_SCENES)).toContain("cable_wrap");
    expect(LABEL_STROKE).toBeGreaterThan(0);
    expect(svgRect(0, 0, 10, 10)).toContain("<rect");
    expect(cutModeArt("full")).toContain("<svg");
    expect(nativePieceGeometry({ width: 120, height: 64 }, null)).toEqual({
      width: 120,
      height: 64,
      bottomPadding: 0,
    });

    const settings = normalizePrintSettings(defaultPrintSettings());
    expect(coordinatePrintSettings(settings, null, "cut_mode").settings.cut_mode).toBe(
      "each_label",
    );
    expect(cutUiFromSettings(settings).style).toBe("full");
    expect(jobCutStatus(settings)).toBeTruthy();
    expect(
      printProfile(
        {
          native: true,
          adapter: "brother_raster",
          default_settings: { mode: "standard" },
          modes: [
            {
              id: "standard",
              feed_dpi: 180,
              head_dpi: 180,
              printable_height_points: 128,
              min_length_dots: 150,
              max_length_dots: 20000,
            },
          ],
        },
        settings,
      ).feed_dpi,
    ).toBe(180);
    expect(utf8ByteLength("标签")).toBe(6);
    expect(schedulingStrategy("model_and_media")).toBe("model_and_media");
    expect(() => schedulingStrategy("invalid")).toThrow();
    expect(poolPeerReason(null, null)).toBeTruthy();
    expect(profileKey(null)).toBe("");
    expect(PRIMARY_VARIANT_ID).toBe("primary");
    expect(
      nativeRequest({
        printer_id: "p1",
        name: "job",
        pages_base64: ["AA=="],
        copies: 1,
        settings,
        idempotency_key: "idemp-key-0001",
      }).printer_id,
    ).toBe("p1");
    expect(pageCutStatus({})).toBeTruthy();

    const catalog = buildSupplyCatalog();
    expect(Array.isArray(catalog.options)).toBe(true);
    expect(formatWidthMm(12)).toBe("12 mm");
    expect(describeLook({ kind: "tape", widthMm: 12 })).toContain("12 mm");
    expect(supplyArt({ kind: "tape", widthMm: 12 })).toContain("<svg");

    expect(
      printerColorCapability({ id: "p1", color_capability: COLOR_CAPABILITY.MONOCHROME }),
    ).toBe(COLOR_CAPABILITY.MONOCHROME);
    expect(monoEditorPrinterSupport({ id: "p1", adapter: "brother_raster" }).canPrint).toBe(true);
    const hash = buildEditorHash("mono", { printerId: "p1", startNew: true });
    expect(parseEditorHashParams(hash.split("?")[1])).toMatchObject({
      printerId: "p1",
      startNew: true,
    });
  });
});
