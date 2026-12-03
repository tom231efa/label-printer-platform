import fs from "node:fs";
import path from "node:path";
import { pathToFileURL } from "node:url";
import { describe, expect, it } from "vitest";
import {
  barcodeApiPayload,
  barcodeRenderMultiplier,
  quantizeBarcodeMetrics,
  validateBarcodeObject,
  visibleBarcodeFields,
} from "./editor-barcode.ts";
import { createEmptyDataset, insertRow } from "./editor-data-ops.ts";
import {
  applyDateOffset,
  formatDateTime,
  resolveDateTimeText,
  toFullWidthDigits,
} from "./editor-datetime.ts";
import { defaultTableSpec, generateTableObjects } from "./editor-layouts.ts";
import { cableLayout, findWirePreset, parseBlockRatios } from "./editor-layouts-cable.ts";
import { bindText, createObject, newDocument, validateDocument } from "./editor-model.ts";
import {
  buildPrintPlan,
  continuationCutFirstGroup,
  expandOutputOrder,
  parseRecordCopies,
} from "./editor-output-range.ts";
import {
  contentBox,
  MM_PER_INCH,
  mmToUnit,
  prepareOutputDocument,
  setOrientation,
  splitMargins,
  unitToMm,
} from "./editor-page.ts";
import {
  advanceSequence,
  expandSequence,
  previewSequence,
  selectionFromOffsets,
  sequenceDefaults,
  sequenceValue,
  validateSequence,
} from "./editor-sequence.ts";
import {
  arcGeometry,
  endpointGeometry,
  fillPatternTile,
  lineDashSegments,
  polygonVertices,
} from "./editor-shapes.ts";
import {
  buildDashedSpans,
  computeAxisBands,
  computeRegionalAxisBands,
  quantizeDashPatternPx,
  tableGridPixelGeometry,
} from "./editor-table-grid.ts";
import {
  fitTextFontSizeForBox,
  formatThousandSeparator,
  layoutText,
  wrapTextLines,
} from "./editor-text-layout.ts";
import * as sharedMono from "./index.ts";
import {
  fbplBitmapDimensions,
  isBrotherExtraAdapter,
  normalizeOptionalSettings,
  tdrjCustomGeometry,
} from "./print-settings-brother.ts";

const SHARED_MONO_DIR = import.meta.dirname;
const WEB_DIR = path.resolve(SHARED_MONO_DIR, "../../../../web");

const BRIDGE_ENTRIES: ReadonlyArray<readonly [string, Record<string, unknown>]> = [
  ["cut-mode-art", sharedMono.cutModeArt],
  ["design-match", sharedMono.designMatch],
  ["editor-arrange", sharedMono.editorArrange],
  ["editor-barcode", sharedMono.editorBarcode],
  ["editor-barcode-sequence", sharedMono.editorBarcodeSequence],
  ["editor-builtin-templates", sharedMono.editorBuiltinTemplates],
  ["editor-canvas", sharedMono.editorCanvas],
  ["editor-canvas-guides", sharedMono.editorCanvasGuides],
  ["editor-data-model", sharedMono.editorDataModel],
  ["editor-data-ops", sharedMono.editorDataOps],
  ["editor-datetime", sharedMono.editorDatetime],
  ["editor-fonts", sharedMono.editorFonts],
  ["editor-frames", sharedMono.editorFrames],
  ["editor-image-key", sharedMono.editorImageKey],
  ["editor-layouts", sharedMono.editorLayouts],
  ["editor-layouts-cable", sharedMono.editorLayoutsCable],
  ["editor-margins", sharedMono.editorMargins],
  ["editor-model", sharedMono.editorModel],
  ["editor-native-print", sharedMono.editorNativePrint],
  ["editor-output-range", sharedMono.editorOutputRange],
  ["editor-overlay-palette", sharedMono.editorOverlayPalette],
  ["editor-page", sharedMono.editorPage],
  ["editor-routing", sharedMono.editorRouting],
  ["editor-sequence", sharedMono.editorSequence],
  ["editor-shapes", sharedMono.editorShapes],
  ["editor-symbols", sharedMono.editorSymbols],
  ["editor-table-borders", sharedMono.editorTableBorders],
  ["editor-table-cell-content", sharedMono.editorTableCellContent],
  ["editor-table-grid", sharedMono.editorTableGrid],
  ["editor-tape-preview", sharedMono.editorTapePreview],
  ["editor-text", sharedMono.editorText],
  ["editor-text-layout", sharedMono.editorTextLayout],
  ["label-style-art", sharedMono.labelStyleArt],
  ["label-style-art-cable", sharedMono.labelStyleArtCable],
  ["label-style-art-parts", sharedMono.labelStyleArtParts],
  ["label-style-params", sharedMono.labelStyleParams],
  ["print-configuration", sharedMono.printConfiguration],
  ["print-coordination", sharedMono.printCoordination],
  ["print-pool", sharedMono.printPool],
  ["print-pool-variants", sharedMono.printPoolVariants],
  ["print-settings", sharedMono.printSettings],
  ["print-settings-brother", sharedMono.printSettingsBrother],
  ["print-settings-ql2", sharedMono.printSettingsQl2],
  ["supply-art", sharedMono.supplyArt],
  ["supply-select", sharedMono.supplySelect],
];

function collectFiles(dir: string, acc: string[] = []): string[] {
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) collectFiles(full, acc);
    else acc.push(full);
  }
  return acc;
}

function parseDeclaredValueExports(dtsSource: string): string[] {
  const names = new Set<string>();
  const pattern = /^export\s+declare\s+(?:const|let|var|function|class|enum)\s+([A-Za-z0-9_$]+)/gm;
  for (const match of dtsSource.matchAll(pattern)) {
    if (match[1]) names.add(match[1]);
  }
  return [...names].sort();
}

describe("shared-mono bridge integrity and declarations", () => {
  it("keeps every file under src/shared-mono at or below 400 lines", () => {
    const files = collectFiles(SHARED_MONO_DIR);
    expect(files.length).toBeGreaterThanOrEqual(100);
    for (const file of files) {
      const lines = fs.readFileSync(file, "utf8").split(/\r?\n/).length;
      expect(
        lines,
        `${path.relative(SHARED_MONO_DIR, file)} has ${lines} lines`,
      ).toBeLessThanOrEqual(400);
    }
  });

  it("matches every bridge re-export and .d.ts declaration 1-to-1 with web/*.js", async () => {
    expect(BRIDGE_ENTRIES).toHaveLength(45);
    for (const [webStem, bridgeModule] of BRIDGE_ENTRIES) {
      const webUrl = pathToFileURL(path.join(WEB_DIR, `${webStem}.js`)).href;
      const webModule = (await import(webUrl)) as Record<string, unknown>;
      const bridgeKeys = Object.keys(bridgeModule);
      expect(bridgeKeys.length, `${webStem} bridge should export symbols`).toBeGreaterThan(0);
      for (const key of bridgeKeys) {
        expect(bridgeModule[key], `${webStem}.${key} should be defined`).not.toBeUndefined();
        expect(bridgeModule[key], `${webStem}.${key} should match web/${webStem}.js`).toBe(
          webModule[key],
        );
      }

      const dtsPath = path.join(SHARED_MONO_DIR, "declarations", `${webStem}.d.ts`);
      const declared = parseDeclaredValueExports(fs.readFileSync(dtsPath, "utf8"));
      const actual = Object.keys(webModule).sort();
      expect(declared, `${webStem}.d.ts exports must match web/${webStem}.js`).toEqual(actual);
    }
  });
});

describe("shared-mono core pure modules", () => {
  it("executes editor-page, editor-text-layout, editor-shapes, and editor-table-grid", () => {
    expect(mmToUnit(MM_PER_INCH, "in")).toBeCloseTo(1, 6);
    expect(unitToMm(1, "in")).toBeCloseTo(25.4, 6);
    const doc = newDocument();
    expect(splitMargins(doc).orientation).toBe("landscape");
    expect(contentBox(doc).width_mm).toBeGreaterThan(0);
    const portrait = setOrientation(doc, "portrait");
    expect(portrait.orientation).toBe("portrait");
    expect(portrait.width_mm).toBe(doc.height_mm);
    expect(prepareOutputDocument(doc).doc.width_mm).toBe(doc.width_mm);

    const measureChar = (_ch: string, fontPx: number) => fontPx * 0.6;
    const textObj = createObject("text", doc, {
      text: "1234567",
      thousand_sep: true,
      font_size_mm: 4,
      text_box_mode: "fixed_frame_wrap",
    });
    expect(formatThousandSeparator("1234567")).toBe("1,234,567");
    expect(wrapTextLines(measureChar, "hello world", 12, 40, 0, 1).length).toBeGreaterThanOrEqual(
      2,
    );
    expect(layoutText(measureChar, textObj, "Hello World", 120, 40, 10).fits).toBe(true);
    expect(fitTextFontSizeForBox(measureChar, textObj, "ABC", 20, 8, 10)).toBeGreaterThan(0);

    expect(polygonVertices(10, 10, 5, 5, 6)).toHaveLength(6);
    expect(arcGeometry(20, 20, 1, "pie", 0, 180)).toMatchObject({ kind: "pie", closed: true });
    expect(lineDashSegments("dash", 2)).toEqual({ segments: [8, 5], isDouble: false });
    expect(endpointGeometry("arrow_filled", 10, 10, 1, 0).kind).toBe("arrow_filled");
    expect(fillPatternTile("cross", 8).pixels).toBeInstanceOf(Int8Array);

    expect(computeAxisBands([0, 10, 20], 10, 2)).toHaveLength(3);
    expect(computeRegionalAxisBands([0, 10, 20], 10, 3, 1)).toHaveLength(3);
    const dashPx = quantizeDashPatternPx("dash", 0.2, 360);
    expect(dashPx).not.toBeNull();
    expect(buildDashedSpans(0, 80, dashPx).length).toBeGreaterThan(1);
    const spec = defaultTableSpec(doc, { rows: 2, columns: 2 });
    const grid = tableGridPixelGeometry(generateTableObjects(doc, spec), spec.id, {
      feedDpi: 360,
      headDpi: 360,
      tableGroups: [spec],
    });
    expect(grid?.cells).toHaveLength(4);
  });

  it("executes editor-sequence, editor-datetime, editor-barcode, cable, range, and brother settings", () => {
    const seq = {
      ...sequenceDefaults(),
      enabled: true,
      field: "序号",
      start: 1,
      digits: 3,
      zero_fill: true,
      reset_after_print: false,
    };
    validateSequence(seq);
    expect(sequenceValue(seq, 0)).toBe("001");
    expect(expandSequence(seq, 3)).toEqual(["001", "002", "003"]);
    expect(previewSequence(seq, 2)[1]?.value).toBe("002");
    expect(advanceSequence(seq, 2).continue_offset).toBe(2);
    expect(selectionFromOffsets("ABC001", 3, 6)).toEqual({
      substring_start: 3,
      substring_length: 3,
    });
    expect(bindText("SN-{{序号}}", {}, seq, 1)).toBe("SN-002");

    const baseDate = new Date(2026, 0, 15, 9, 30, 0);
    expect(formatDateTime(baseDate, "YYYY-MM-DD")).toBe("2026-01-15");
    expect(formatDateTime(applyDateOffset(baseDate, { days: 5 }), "YYYY-MM-DD")).toBe("2026-01-20");
    expect(toFullWidthDigits("2026")).toBe("２０２６");
    const dtObj = createObject("datetime", newDocument(), {
      dt_update_mode: "at_print",
      dt_format: "YYYY-MM-DD",
    });
    expect(resolveDateTimeText(dtObj, { now: baseDate }).text).toBe("2026-01-15");

    const bc = createObject("barcode", newDocument(), {
      symbology: "CODE_128",
      text: "ABC-123",
      size_mode: "mm",
      narrow_bar_mm: 0.3,
      bar_height_mm: 10,
    });
    validateBarcodeObject(bc);
    expect(visibleBarcodeFields(bc)).toContain("narrow_bar_mm");
    expect(quantizeBarcodeMetrics(bc, 360).modulePx).toBeGreaterThan(0);
    expect(barcodeApiPayload(bc, "ABC-123", { dpi: 360 }).symbology).toBe("CODE_128");
    expect(barcodeRenderMultiplier(120, 60, 40, 20)).toBe(3);

    expect(parseBlockRatios("1, 2", 2)).toEqual([1, 2]);
    expect(findWirePreset("cat5_6")).not.toBeNull();
    const cableDoc = cableLayout(
      newDocument(),
      { id: "cable_wrap", layout: "wrap", width_mm: 50, height_mm: 18 },
      { diameter: 6 },
    );
    expect(cableDoc).not.toBeNull();
    expect(validateDocument(cableDoc).objects.length).toBeGreaterThan(0);

    const ds = insertRow(createEmptyDataset({ columns: ["品名", "份数"], rowCount: 0 }).data, {
      values: ["电源线", "2"],
    }).data;
    const plan = buildPrintPlan({
      hasDataset: true,
      dataView: sharedMono.editorDataModel.evaluateDataView(ds),
      options: { copies_column: "份数" },
    });
    expect(plan.totalSourcePages).toBe(2);
    expect(parseRecordCopies("3", { rowLabel: "第 1 行", columnName: "份数" })).toBe(3);
    expect(expandOutputOrder(2, 2, { collate: true })).toEqual([0, 1, 0, 1]);
    expect(continuationCutFirstGroup({ cut_mode: "every_n", cut_every_n: 3 }, 2)).toBe(2);

    expect(isBrotherExtraAdapter("brother_fbpl")).toBe(true);
    expect(fbplBitmapDimensions(50, 30, { head_dpi: 300 })).toEqual({
      width: 600,
      height: 360,
      dots_per_mm: 12,
    });
    expect(
      tdrjCustomGeometry({ widthMm: 58, dpi: 203, headPins: 448 }).printablePins,
    ).toBeGreaterThan(0);
    const optSettings: Record<string, unknown> = {
      label_width_mm: 50,
      media_sense: "gap",
      gap_mm: "",
    };
    normalizeOptionalSettings(optSettings);
    expect("gap_mm" in optSettings).toBe(false);
  });
});
