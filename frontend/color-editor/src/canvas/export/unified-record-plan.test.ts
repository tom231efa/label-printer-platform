// @vitest-environment happy-dom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  createDefaultUnifiedDocument,
  type UnifiedBarcodeObject,
  type UnifiedColorMode,
  type UnifiedDateTimeObject,
  type UnifiedDocument,
  type UnifiedTextObject,
  validateUnifiedDocument,
} from "../../model/index.ts";
import { editorDatetime } from "../../shared-mono/index.ts";
import { EMPTY_ASSET_REGISTRY } from "../asset-registry.ts";
import {
  buildSelectedObjectsUnifiedDocument,
  buildSingleRecordPrintPlan,
  exportUnifiedPng,
  resolveUnifiedPrintPlan,
} from "./index.ts";

const TINY_PNG_BASE64 =
  "iVBORw0KGgoAAAANSUhEUgAAAAQAAAAECAYAAACp8Z5+AAAAEklEQVR42mNkYGBgYBgFo2AUAAQAAQAA/wH/3QAAAABJRU5ErkJggg==";

function installTextCaptureCanvas() {
  const drawnTexts: string[] = [];
  const noop = () => {};
  const ctxStub = {
    save: noop,
    restore: noop,
    scale: noop,
    translate: noop,
    rotate: noop,
    beginPath: noop,
    closePath: noop,
    rect: noop,
    clip: noop,
    moveTo: noop,
    lineTo: noop,
    quadraticCurveTo: noop,
    bezierCurveTo: noop,
    ellipse: noop,
    arc: noop,
    fill: noop,
    stroke: noop,
    fillRect: noop,
    strokeRect: noop,
    clearRect: noop,
    fillText: (text: string) => {
      drawnTexts.push(String(text));
    },
    strokeText: noop,
    drawImage: noop,
    setLineDash: noop,
    setTransform: noop,
    getTransform: () => ({ a: 1, b: 0, c: 0, d: 1, e: 0, f: 0 }),
    measureText: (text: string) => ({ width: Math.max(4, text.length * 8) }),
    getImageData: (_x: number, _y: number, w: number, h: number) => {
      // Non-blank RGBA buffer (first pixel black) so blank-page check passes deterministically.
      const data = new Uint8ClampedArray(Math.max(1, w) * Math.max(1, h) * 4).fill(255);
      data[0] = 0;
      data[1] = 0;
      data[2] = 0;
      return { width: w, height: h, data };
    },
    putImageData: noop,
    createPattern: () => ({}),
    imageSmoothingEnabled: true,
    fillStyle: "#000000",
    strokeStyle: "#000000",
    lineWidth: 1,
    lineJoin: "miter",
    lineCap: "butt",
    miterLimit: 10,
    globalAlpha: 1,
    font: "12px sans-serif",
    textAlign: "left",
    textBaseline: "alphabetic",
    shadowColor: "transparent",
    shadowBlur: 0,
    shadowOffsetX: 0,
    shadowOffsetY: 0,
  };

  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockImplementation(
    () => ctxStub as unknown as CanvasRenderingContext2D,
  );
  vi.spyOn(HTMLCanvasElement.prototype, "toDataURL").mockImplementation(
    () => `data:image/png;base64,${TINY_PNG_BASE64}`,
  );
  vi.spyOn(HTMLCanvasElement.prototype, "toBlob").mockImplementation((cb) => {
    cb(new Blob([Uint8Array.from([137, 80, 78, 71])], { type: "image/png" }));
  });
  return drawnTexts;
}

function makeTextObj(id: string, content: string): UnifiedTextObject {
  return {
    id,
    type: "text",
    name: id,
    parent_id: null,
    x_mm: 4,
    y_mm: 4,
    width_mm: 40,
    height_mm: 10,
    rotation_deg: 0,
    flip_x: false,
    flip_y: false,
    opacity: 1,
    visible: true,
    locked: false,
    content,
    font_family: "sans-serif",
    font_size_mm: 4,
    bold: false,
    italic: false,
    underline: false,
    double_underline: false,
    strike: false,
    double_strike: false,
    align: "left",
    valign: "top",
    baseline: "standard",
    vertical: false,
    line_height: 1.2,
    letter_spacing_mm: 0,
    text_scale_x: 1,
    text_scale_y: 1,
    text_path: "straight",
    arc_degrees: 120,
    arc_radius_mm: 12,
    text_box_mode: "clip",
    wrap_text: false,
    fix_frame_size: true,
    keep_aspect: true,
    drag_box: null,
    thousand_sep: false,
    color: "#000000",
    invert_text: false,
    background_fill: "transparent",
    background_color: "#FFFFFF",
    mono_effect: "none",
    outline_width_mm: 0.3,
    color_deco: {
      style: "none",
      stroke_color: "#FFFFFF",
      stroke_width_mm: 0,
      shadow_color: "#000000",
      shadow_opacity: 0.35,
      shadow_blur_mm: 0,
      shadow_offset_x_mm: 0,
      shadow_offset_y_mm: 0,
    },
  };
}

function makeDateTimeObj(
  id: string,
  overrides: Partial<UnifiedDateTimeObject>,
): UnifiedDateTimeObject {
  const base = makeTextObj(id, "");
  return {
    ...base,
    type: "datetime",
    dt_format: "YYYY-MM-DD",
    dt_update_mode: "manual",
    dt_fixed_value: "2026-06-15",
    dt_half_width: true,
    dt_offset: { years: 0, months: 0, weeks: 0, days: 2, hours: 0, minutes: 0 },
    dt_offset_field: "",
    dt_offset_field_unit: "days",
    dt_offset_field_sign: 1,
    ...overrides,
  };
}

function makeDocForMode(colorMode: UnifiedColorMode): UnifiedDocument {
  return createDefaultUnifiedDocument({
    colorMode,
    widthMm: 60,
    heightMm: colorMode === "bicolor_black_red" ? 62 : 24,
    dpi: 300,
    marginPreset: "none",
    bleedMm: 0,
  });
}

const ALL_MODES: readonly UnifiedColorMode[] = ["monochrome", "bicolor_black_red", "full_color"];

describe("Blocker 4 & Blocker 5: single-record plan and resolve-once selection export", () => {
  beforeEach(() => {
    vi.restoreAllMocks();
  });
  afterEach(() => {
    vi.restoreAllMocks();
  });

  it("Blocker 4A: preserves current serial index (009, never resets to 001) across all 3 color modes", async () => {
    for (const mode of ALL_MODES) {
      const drawn = installTextCaptureCanvas();
      const base = makeDocForMode(mode);
      const doc: UnifiedDocument = {
        ...base,
        sequence: {
          ...base.sequence,
          enabled: true,
          field: "打印序号",
          start: 1,
          step: 1,
          digits: 3,
        },
        objects: [makeTextObj("t-seq", "{{打印序号}}")],
      };

      const plan = resolveUnifiedPrintPlan(doc, {
        currentRow: {},
        currentIndex: 8,
        sequence: doc.sequence,
      });
      expect(plan.uniqueEntries[0]?.serialIndex, mode).toBe(8);

      await exportUnifiedPng(doc, {
        useDeviceResolution: false,
        targetSpec: { rasterizeMonochrome: false },
        dataContext: { row: {}, index: 8, sequence: doc.sequence },
        services: { assets: EMPTY_ASSET_REGISTRY },
      });

      const joined = drawn.join("");
      expect(joined, `${mode} full-page PNG must draw 009`).toContain("009");
      expect(joined, `${mode} full-page PNG must not reset to 001`).not.toContain("001");
      vi.restoreAllMocks();
    }
  });

  it("Blocker 4B: exports {{v}}-{{打印序号}} without unbound-field errors in full-page and selected-only PNG across all 3 color modes", async () => {
    for (const mode of ALL_MODES) {
      for (const selectedOnly of [false, true]) {
        const drawn = installTextCaptureCanvas();
        const base = makeDocForMode(mode);
        const doc: UnifiedDocument = {
          ...base,
          sequence: {
            ...base.sequence,
            enabled: true,
            field: "打印序号",
            start: 1,
            step: 1,
            digits: 3,
          },
          objects: [makeTextObj("t-mix", "{{v}}-{{打印序号}}")],
        };

        const res = await exportUnifiedPng(doc, {
          selectedOnly,
          selectedIds: ["t-mix"],
          useDeviceResolution: false,
          targetSpec: { rasterizeMonochrome: false },
          dataContext: { row: { v: "BOX" }, index: 2, sequence: doc.sequence },
          services: { assets: EMPTY_ASSET_REGISTRY },
        });
        expect(res.warnings, `${mode} selectedOnly=${String(selectedOnly)}`).toEqual([]);
        expect(drawn.join(""), `${mode} selectedOnly=${String(selectedOnly)}`).toContain("BOX-003");
        vi.restoreAllMocks();
      }
    }
  });

  it("Blocker 5A: selected-only datetime with +2 days offset evaluates strictly ONCE (2026-06-17, never 2026-06-19) across all 3 color modes", async () => {
    for (const mode of ALL_MODES) {
      const base = makeDocForMode(mode);
      const dt = makeDateTimeObj("dt-off", {
        dt_format: "YYYY-MM-DD",
        dt_update_mode: "manual",
        dt_fixed_value: "2026-06-15",
        dt_offset: { years: 0, months: 0, weeks: 0, days: 2, hours: 0, minutes: 0 },
      });
      const doc: UnifiedDocument = { ...base, objects: [dt] };
      const now = new Date(2026, 5, 15, 10, 0, 0);

      // Full-page export
      const drawnFull = installTextCaptureCanvas();
      const fullRes = await exportUnifiedPng(doc, {
        selectedOnly: false,
        useDeviceResolution: false,
        targetSpec: { rasterizeMonochrome: false },
        dataContext: { row: {}, index: 0, now },
        services: { assets: EMPTY_ASSET_REGISTRY },
      });
      expect(fullRes.warnings, `${mode} full`).toEqual([]);
      expect(drawnFull.join(""), `${mode} full`).toContain("2026-06-17");
      vi.restoreAllMocks();

      // Selected-only export
      const drawnSel = installTextCaptureCanvas();
      const selRes = await exportUnifiedPng(doc, {
        selectedOnly: true,
        selectedIds: ["dt-off"],
        useDeviceResolution: false,
        targetSpec: { rasterizeMonochrome: false },
        dataContext: { row: {}, index: 0, now },
        services: { assets: EMPTY_ASSET_REGISTRY },
      });
      expect(selRes.warnings, `${mode} sel`).toEqual([]);
      const selText = drawnSel.join("");
      expect(selText, `${mode} sel must render 2026-06-17`).toContain("2026-06-17");
      expect(selText, `${mode} sel must NOT double-offset to 2026-06-19`).not.toContain(
        "2026-06-19",
      );
      vi.restoreAllMocks();
    }
  });

  it("Blocker 5B & 5C: selected-only datetime with HH:mm:ss, YYYY/MM/DD, and all preset formats succeeds with zero warnings/errors across all 3 color modes", async () => {
    const fixedClock = new Date(2026, 5, 15, 14, 30, 5);
    const keyFormats = [
      { format: "HH:mm:ss", expected: "15:45:05" },
      { format: "YYYY/MM/DD", expected: "2026/06/17" },
    ] as const;

    for (const mode of ALL_MODES) {
      for (const { format, expected } of keyFormats) {
        const drawn = installTextCaptureCanvas();
        const base = makeDocForMode(mode);
        const dt = makeDateTimeObj("dt-fmt", {
          dt_format: format,
          dt_update_mode: "manual",
          dt_fixed_value: "2026-06-15T14:30:05",
          dt_offset: { years: 0, months: 0, weeks: 0, days: 2, hours: 1, minutes: 15 },
        });
        const doc: UnifiedDocument = { ...base, objects: [dt] };

        const res = await exportUnifiedPng(doc, {
          selectedOnly: true,
          selectedIds: ["dt-fmt"],
          useDeviceResolution: false,
          targetSpec: { rasterizeMonochrome: false },
          dataContext: { row: {}, index: 0, now: fixedClock },
          services: { assets: EMPTY_ASSET_REGISTRY },
        });
        expect(res.warnings, `${mode} ${format}`).toEqual([]);
        expect(drawn.join(""), `${mode} ${format}`).toContain(expected);
        vi.restoreAllMocks();
      }
    }

    // Verify ALL preset formats in DATETIME_FORMATS produce valid cropped documents without invalid-date errors
    const presets = editorDatetime.DATETIME_FORMATS;
    expect(presets.length).toBeGreaterThan(10);
    for (const preset of presets) {
      const base = makeDocForMode("full_color");
      const dt = makeDateTimeObj("dt-preset", {
        dt_format: preset.pattern,
        dt_update_mode: "manual",
        dt_fixed_value: "2026-06-15T14:30:05",
        dt_offset: { years: 0, months: 0, weeks: 0, days: -3, hours: 2, minutes: 0 },
      });
      const doc: UnifiedDocument = { ...base, objects: [dt] };
      const cropped = buildSelectedObjectsUnifiedDocument(doc, ["dt-preset"], {
        dataContext: { row: {}, index: 0, now: fixedClock },
        strict: true,
      });
      expect(validateUnifiedDocument(cropped).valid, `preset ${preset.pattern}`).toBe(true);
      const frozenObj = cropped.objects[0];
      expect(frozenObj?.type, `preset ${preset.pattern}`).toBe("text");
      const expectedText = editorDatetime.resolveDateTimeText(dt as never, {
        now: fixedClock,
        row: {},
        strict: true,
      }).text;
      expect(frozenObj?.type === "text" ? frozenObj.content : "", preset.pattern).toBe(
        expectedText,
      );
    }
  });

  it("freezes dynamic barcodes and preserves buildSingleRecordPrintPlan contract", () => {
    const base = makeDocForMode("monochrome");
    const barcode: UnifiedBarcodeObject = {
      id: "bc-1",
      type: "barcode",
      name: "bc-1",
      parent_id: null,
      x_mm: 5,
      y_mm: 4,
      width_mm: 30,
      height_mm: 12,
      rotation_deg: 0,
      flip_x: false,
      flip_y: false,
      opacity: 1,
      visible: true,
      locked: false,
      content: "{{sku}}-{{打印序号}}",
      symbology: "CODE128",
      size_mode: "px",
      scale: 2,
      bar_height: 40,
      include_text: true,
      color: "#000000",
      options: {},
      partial_sequence: { enabled: true, start: 4, length: 3, field: "打印序号" },
    };
    const doc: UnifiedDocument = {
      ...base,
      sequence: {
        ...base.sequence,
        enabled: true,
        field: "打印序号",
        start: 10,
        step: 5,
        digits: 4,
      },
      objects: [barcode],
    };
    const single = buildSingleRecordPrintPlan(doc, {
      row: { sku: "SKU" },
      index: 3,
      sequence: doc.sequence,
    });
    expect(single.plan.uniqueEntries[0]?.row).toEqual({ sku: "SKU" });
    expect(single.plan.uniqueEntries[0]?.serialIndex).toBe(3);

    const cropped = buildSelectedObjectsUnifiedDocument(doc, ["bc-1"], {
      dataContext: single.dataContext,
      strict: true,
    });
    const val = validateUnifiedDocument(cropped);
    expect(val.issues).toEqual([]);
    expect(val.valid).toBe(true);
    expect(cropped.sequence.enabled).toBe(false);
    const frozenBc = cropped.objects[0];
    expect(frozenBc?.type).toBe("barcode");
    expect(frozenBc?.type === "barcode" ? frozenBc.content : "").toBe("SKU-0025");
    expect(frozenBc?.type === "barcode" ? frozenBc.partial_sequence : "bad").toBeNull();
  });
});
