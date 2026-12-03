import { describe, expect, it } from "vitest";
import { createDefaultUnifiedDocument } from "../../../model/index.ts";
import { createUnifiedObject } from "../../../store/index.ts";
import {
  barcodeObjectToFieldValues,
  computeOptionChangeValues,
  computeSizeModeSwitchValues,
  computeSymbologySwitchValues,
  formatBarcodeMetricsLabel,
  groupBarcodeCatalog,
  isLowContrastBarcodeColor,
  resolveBarcodeInspectorMeta,
} from "./barcode-helpers.ts";
import { MOCK_BARCODE_CATALOG } from "./extended-test-fixtures.ts";
import {
  buildFitToPrintAreaUpdates,
  buildRotateAroundBoundsUpdates,
  buildScaleBoundsUpdates,
  buildTranslateUpdates,
  computeObjectsBounds,
  countRigidSelectionUnits,
} from "./group-transform-helpers.ts";

describe("barcode-helpers", () => {
  it("groups catalog items into 1d, databar, and 2d with fallback for unknown symbology", () => {
    const groups = groupBarcodeCatalog(MOCK_BARCODE_CATALOG, "UNKNOWN_CODE");
    expect(groups.map((g) => g.group)).toEqual(["1d", "databar", "2d"]);
    expect(groups[0]?.items[0]?.id).toBe("UNKNOWN_CODE");
  });

  it("handles symbology switching, size_mode conversion, visible_when, and MicroQR version 1 cleanup", () => {
    const doc = createDefaultUnifiedDocument();
    const bc = createUnifiedObject("barcode", doc, {
      symbology: "CODE_39",
      content: "ABC-001",
      include_text: true,
      options: { check_digit: true, wide_ratio: 2.5 },
    });
    const base = barcodeObjectToFieldValues(bc);

    // Switch to mm mode
    const mmValues = computeSizeModeSwitchValues(base, "mm", 300, MOCK_BARCODE_CATALOG);
    expect(mmValues.size_mode).toBe("mm");
    expect(mmValues.narrow_bar_mm).toBeGreaterThanOrEqual(0.1);
    expect(mmValues.bar_height_mm).toBeGreaterThanOrEqual(1);

    // Switch to MAXICODE clamps narrow_bar_mm >= 0.5 and strips CODE_39 options & include_text
    const maxi = computeSymbologySwitchValues(
      { ...mmValues, narrow_bar_mm: 0.2 },
      "MAXICODE",
      MOCK_BARCODE_CATALOG,
    );
    expect(maxi.symbology).toBe("MAXICODE");
    expect(maxi.include_text).toBe(false);
    expect(maxi.narrow_bar_mm).toBeGreaterThanOrEqual(0.5);
    expect(maxi.options.check_digit).toBeUndefined();
    expect(maxi.options.wide_ratio).toBeUndefined();

    // MaxiCode mode 4 hides carrier fields; mode 2 reveals them
    const metaMode4 = resolveBarcodeInspectorMeta(maxi, MOCK_BARCODE_CATALOG);
    expect(metaMode4.visibleOptions.map((o) => o.key)).toEqual(["maxicode_mode"]);
    const modeOpt = metaMode4.visibleOptions[0];
    expect(modeOpt).toBeDefined();
    if (!modeOpt) return;
    const maxiMode2 = computeOptionChangeValues(maxi, modeOpt, "2", 300, MOCK_BARCODE_CATALOG);
    expect(maxiMode2.options.maxicode_mode).toBe(2);
    const metaMode2 = resolveBarcodeInspectorMeta(maxiMode2, MOCK_BARCODE_CATALOG);
    expect(metaMode2.visibleOptions.map((o) => o.key)).toEqual([
      "maxicode_mode",
      "maxicode_postal",
      "maxicode_country",
      "maxicode_service",
    ]);

    // Micro QR version 1 clears qr_ec_level
    const mqr = computeSymbologySwitchValues(
      { ...base, options: { qr_ec_level: "M" } },
      "MICRO_QR_CODE",
      MOCK_BARCODE_CATALOG,
    );
    const mqrMeta = resolveBarcodeInspectorMeta(mqr, MOCK_BARCODE_CATALOG);
    const verOpt = mqrMeta.visibleOptions.find((o) => o.key === "qr_version");
    expect(verOpt).toBeDefined();
    if (!verOpt) return;
    const mqrV1 = computeOptionChangeValues(
      { ...mqr, options: { qr_ec_level: "M" } },
      verOpt,
      1,
      300,
      MOCK_BARCODE_CATALOG,
    );
    expect(mqrV1.options.qr_version).toBe(1);
    expect(mqrV1.options.qr_ec_level).toBeUndefined();

    // Metrics label and contrast check (V-18: no dpi jargon, unit-aware)
    const label = formatBarcodeMetricsLabel(mmValues, 300, MOCK_BARCODE_CATALOG, "mm");
    expect(label.toLowerCase()).not.toContain("dpi");
    expect(label).toContain("mm");
    expect(isLowContrastBarcodeColor("#F5E642")).toBe(true);
    expect(isLowContrastBarcodeColor("#000000")).toBe(false);
  });
});

describe("group-transform-helpers", () => {
  it("computes bounds, translate, scale, rotate, fit-print-area, and rigid unit count", () => {
    const doc = createDefaultUnifiedDocument();
    doc.canvas.width_mm = 80;
    doc.canvas.height_mm = 40;
    doc.canvas.margins_mm = { left: 2, right: 2, top: 2, bottom: 2 };
    const a = createUnifiedObject("text", doc, {
      id: "t1",
      x_mm: 10,
      y_mm: 10,
      width_mm: 20,
      height_mm: 10,
      parent_id: "grp_1",
    });
    const b = createUnifiedObject("text", doc, {
      id: "t2",
      x_mm: 40,
      y_mm: 15,
      width_mm: 10,
      height_mm: 10,
      parent_id: "grp_1",
    });
    const c = createUnifiedObject("text", doc, {
      id: "t3",
      x_mm: 60,
      y_mm: 10,
      width_mm: 10,
      height_mm: 10,
    });
    doc.objects = [a, b, c];
    doc.groups = [
      { id: "grp_1", name: "G1", parent_id: null, visible: true, locked: false, collapsed: false },
    ];

    expect(countRigidSelectionUnits(doc, [a, b, c])).toBe(2);
    const bounds = computeObjectsBounds([a, b]);
    expect(bounds).toEqual({ x_mm: 10, y_mm: 10, width_mm: 40, height_mm: 15 });
    if (!bounds) return;

    const moved = buildTranslateUpdates([a, b], 5, -3);
    expect(moved[0]?.patch).toEqual({ x_mm: 15, y_mm: 7 });

    const scaled = buildScaleBoundsUpdates([a, b], bounds, 80, 30);
    expect(scaled[0]?.patch.width_mm).toBe(40);
    expect(scaled[1]?.patch.x_mm).toBe(70);

    const rotated = buildRotateAroundBoundsUpdates([a, b], bounds, 90);
    expect(rotated[0]?.patch.rotation_deg).toBe(90);

    const fitted = buildFitToPrintAreaUpdates([a, b], doc.canvas);
    expect(fitted.length).toBe(2);
  });
});
