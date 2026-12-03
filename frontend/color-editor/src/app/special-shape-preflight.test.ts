import { describe, expect, it } from "vitest";
import { prepareUnifiedMonoDocumentForNative } from "../canvas/export/index.ts";
import { projectUnifiedDocumentToMono } from "../canvas/mono-bridge/index.ts";
import {
  BUILTIN_LAYOUT_STYLES,
  createDefaultLayoutParams,
  generateUnifiedLayoutDocument,
  type LayoutGenerationOptions,
  type LayoutStyleSpec,
  SPECIAL_SHAPE_LAYOUT_STYLES,
} from "../features/layouts/index.ts";
import { collectDocumentIssues } from "../features/status-bar/index.ts";
import {
  createDefaultUnifiedDocument,
  type LabelShape,
  type UnifiedDocument,
  validateUnifiedDocument,
} from "../model/index.ts";
import type { MarginContextLike } from "../shared-mono/editor-model.ts";
import {
  editorModel,
  editorTextLayout,
  type PrintCapabilities,
  type PrintModeProfile,
} from "../shared-mono/index.ts";

/** Realistic CJK/Latin width estimator matching browser Canvas 2D metrics. */
function measureChar(ch: string, fontPx: number): number {
  const code = ch.codePointAt(0) ?? 0;
  if (
    (code >= 0x2e80 && code <= 0x9fff) ||
    (code >= 0xf900 && code <= 0xfaff) ||
    (code >= 0xff00 && code <= 0xffef)
  ) {
    return fontPx;
  }
  return fontPx * 0.6;
}

function makeBaseDoc(): UnifiedDocument {
  return createDefaultUnifiedDocument({
    colorMode: "monochrome",
    widthMm: 50,
    heightMm: 24,
    dpi: 300,
  });
}

interface DeviceFixtureInput {
  readonly adapter: string;
  readonly model: string;
  readonly dpi: number;
  readonly printablePoints: number;
  readonly minLenDots: number;
  readonly maxLenDots: number;
  readonly tapeWidthMm: number;
  readonly crossMinMarginMm: number;
  readonly mediaShape: string;
  readonly labelShape: LabelShape;
  readonly loadedMedia: Record<string, unknown>;
  readonly marginDots?: number;
  readonly dieCutFixedMarginMm?: number;
  readonly mediaCode?: string;
  readonly labelWidthMm?: number;
  readonly labelLengthMm?: number;
  readonly centerHoleMm?: number;
}

function makeDeviceContext(input: DeviceFixtureInput): {
  readonly capabilities: PrintCapabilities;
  readonly profile: PrintModeProfile;
  readonly marginContext: MarginContextLike;
} {
  const marginDots = input.marginDots ?? 0;
  const profile = {
    id: "standard",
    feed_dpi: input.dpi,
    head_dpi: input.dpi,
    printable_height_points: input.printablePoints,
    min_length_dots: input.minLenDots,
    max_length_dots: input.maxLenDots,
    ...(input.maxLenDots > input.minLenDots ? { total_max_length_dots: input.maxLenDots } : {}),
    margin_dots: marginDots,
    min_margin_dots: marginDots,
    max_margin_dots: marginDots,
    actual_margin_mm: (marginDots * 25.4) / input.dpi,
    tape_width_mm: input.tapeWidthMm,
    cross_min_margin_mm: input.crossMinMarginMm,
    ...(input.labelWidthMm != null ? { label_width_mm: input.labelWidthMm } : {}),
    ...(input.labelLengthMm != null ? { label_length_mm: input.labelLengthMm } : {}),
    ...(input.mediaCode ? { media_code: input.mediaCode } : {}),
    media_shape: input.mediaShape,
    ...(input.centerHoleMm != null ? { center_hole_no_print_mm: input.centerHoleMm } : {}),
    label_shape: input.labelShape,
  } as unknown as PrintModeProfile;

  const fixedMargin = input.dieCutFixedMarginMm;
  const marginField =
    fixedMargin !== undefined
      ? {
          supported: false,
          adjustable: false,
          fixed: fixedMargin,
          min: fixedMargin,
          max: fixedMargin,
          cross_min_mm: input.crossMinMarginMm,
        }
      : {
          supported: input.adapter !== "epson_labelworks",
          adjustable: false,
          cross_min_mm: input.crossMinMarginMm,
        };
  const capabilities = {
    adapter: input.adapter,
    model: input.model,
    native: true,
    loaded_media: input.loadedMedia,
    fields: { margin_mm: marginField },
    default_settings: {},
  } as unknown as PrintCapabilities;
  const marginContext = {
    adapter: input.adapter,
    capabilities,
    profile,
    loadedMedia: input.loadedMedia,
    deviceLabelShape: input.labelShape,
  } as unknown as MarginContextLike;
  return { capabilities, profile, marginContext };
}

function styleById(id: string): LayoutStyleSpec {
  const found = BUILTIN_LAYOUT_STYLES.find((s) => s.id === id);
  if (!found) throw new Error(`Missing layout style: ${id}`);
  return found;
}

interface LayoutPreflightCase {
  readonly label: string;
  readonly styleId: string;
  readonly options: LayoutGenerationOptions;
  readonly capabilities?: PrintCapabilities | null;
  readonly profile?: PrintModeProfile | null;
}

function buildAllSpecialShapeCases(): LayoutPreflightCase[] {
  const defaults = createDefaultLayoutParams();
  const cases: LayoutPreflightCase[] = [];

  // 1. round_label: every preset offline + live QL / QL2 / Epson profiles
  for (const preset of ["12dia", "24dia", "epson_25"] as const) {
    cases.push(
      {
        label: `round_label offline (${preset})`,
        styleId: "round_label",
        options: { ...defaults, roundPreset: preset },
      },
      {
        label: `round_label offline (${preset}, subtitle)`,
        styleId: "round_label",
        options: { ...defaults, roundPreset: preset, specialSubtitle: "副标题" },
      },
    );
  }

  const ql12 = makeDeviceContext({
    adapter: "brother_ql",
    model: "QL-820NWB",
    dpi: 300,
    printablePoints: 94,
    minLenDots: 94,
    maxLenDots: 94,
    tapeWidthMm: 12,
    labelWidthMm: 12,
    labelLengthMm: 12,
    crossMinMarginMm: (24 * 25.4) / 300,
    dieCutFixedMarginMm: 0,
    mediaCode: "12dia",
    mediaShape: "round",
    labelShape: { kind: "round" },
    loadedMedia: {
      kind: "die_cut",
      shape: "round",
      matched_code: "12dia",
      width_mm: 12,
      length_mm: 12,
      media_type: 0x0b,
    },
  });
  const ql70012 = makeDeviceContext({
    adapter: "brother_ql",
    model: "QL-700",
    dpi: 300,
    printablePoints: 94,
    minLenDots: 94,
    maxLenDots: 94,
    tapeWidthMm: 12,
    labelWidthMm: 12,
    labelLengthMm: 12,
    marginDots: 35,
    dieCutFixedMarginMm: (35 * 25.4) / 300,
    crossMinMarginMm: (24 * 25.4) / 300,
    mediaCode: "12dia",
    mediaShape: "round",
    labelShape: { kind: "round" },
    loadedMedia: {
      kind: "die_cut",
      shape: "round",
      matched_code: "12dia",
      width_mm: 12,
      length_mm: 12,
      media_type: 0x0b,
    },
  });
  const ql212 = makeDeviceContext({
    adapter: "brother_ql2",
    model: "QL-2150NWB",
    dpi: 300,
    printablePoints: 95,
    minLenDots: 95,
    maxLenDots: 95,
    tapeWidthMm: 12,
    labelWidthMm: 12,
    labelLengthMm: 12,
    dieCutFixedMarginMm: 0,
    crossMinMarginMm: 1.9473333333333331,
    mediaCode: "12dia",
    mediaShape: "round",
    labelShape: { kind: "round" },
    loadedMedia: {
      kind: "die_cut",
      shape: "round",
      matched_code: "12dia",
      width_mm: 12,
      length_mm: 12,
      media_type: 0x4b,
    },
  });
  const ql24 = makeDeviceContext({
    adapter: "brother_ql",
    model: "QL-820NWB",
    dpi: 300,
    printablePoints: 236,
    minLenDots: 236,
    maxLenDots: 236,
    tapeWidthMm: 24,
    labelWidthMm: 24,
    labelLengthMm: 24,
    dieCutFixedMarginMm: 0,
    crossMinMarginMm: (24 * 25.4) / 300,
    mediaCode: "24dia",
    mediaShape: "round",
    labelShape: { kind: "round" },
    loadedMedia: {
      kind: "die_cut",
      shape: "round",
      matched_code: "24dia",
      width_mm: 24,
      length_mm: 24,
      media_type: 0x0b,
    },
  });
  const ql58 = makeDeviceContext({
    adapter: "brother_ql",
    model: "QL-820NWB",
    dpi: 300,
    printablePoints: 618,
    minLenDots: 618,
    maxLenDots: 618,
    tapeWidthMm: 58.3,
    labelWidthMm: 58.3,
    labelLengthMm: 58.3,
    dieCutFixedMarginMm: 0,
    crossMinMarginMm: 2.9633333333333334,
    mediaCode: "58dia",
    mediaShape: "round",
    centerHoleMm: 22,
    labelShape: { kind: "round", center_hole: { diameter_mm: 22 } },
    loadedMedia: {
      kind: "die_cut",
      shape: "round",
      matched_code: "58dia",
      width_mm: 58.3,
      length_mm: 58.3,
      media_type: 0x0b,
    },
  });
  const epsonRound = makeDeviceContext({
    adapter: "epson_labelworks",
    model: "LW-Z900",
    dpi: 360,
    printablePoints: 354,
    minLenDots: 354,
    maxLenDots: 354,
    tapeWidthMm: 36,
    labelWidthMm: 25.4,
    labelLengthMm: 25.4,
    crossMinMarginMm: (25.4 - (354 * 25.4) / 360) / 2,
    mediaShape: "round",
    labelShape: { kind: "round" },
    loadedMedia: { kind: "die_cut_round", shape: "round", width_mm: 36, media_type: 96 },
  });

  cases.push(
    {
      label: "round_label live QL-820NWB 12dia",
      styleId: "round_label",
      options: { ...defaults, roundPreset: "12dia", context: ql12.marginContext },
      capabilities: ql12.capabilities,
      profile: ql12.profile,
    },
    {
      label: "round_label live QL-700 12dia",
      styleId: "round_label",
      options: { ...defaults, roundPreset: "12dia", context: ql70012.marginContext },
      capabilities: ql70012.capabilities,
      profile: ql70012.profile,
    },
    {
      label: "round_label live QL-2150NWB 12dia",
      styleId: "round_label",
      options: { ...defaults, roundPreset: "12dia", context: ql212.marginContext },
      capabilities: ql212.capabilities,
      profile: ql212.profile,
    },
    {
      label: "round_label live QL-820NWB 24dia",
      styleId: "round_label",
      options: { ...defaults, roundPreset: "24dia", context: ql24.marginContext },
      capabilities: ql24.capabilities,
      profile: ql24.profile,
    },
    {
      label: "round_label live QL-820NWB 24dia (subtitle)",
      styleId: "round_label",
      options: {
        ...defaults,
        roundPreset: "24dia",
        specialSubtitle: "副标题",
        context: ql24.marginContext,
      },
      capabilities: ql24.capabilities,
      profile: ql24.profile,
    },
    {
      label: "round_label live QL-820NWB 58dia",
      styleId: "round_label",
      options: { ...defaults, roundPreset: "24dia", context: ql58.marginContext },
      capabilities: ql58.capabilities,
      profile: ql58.profile,
    },
    {
      label: "round_label live Epson TR=96",
      styleId: "round_label",
      options: { ...defaults, roundPreset: "epson_25", context: epsonRound.marginContext },
      capabilities: epsonRound.capabilities,
      profile: epsonRound.profile,
    },
  );

  // 2. cd_dvd_label
  cases.push(
    { label: "cd_dvd_label offline", styleId: "cd_dvd_label", options: { ...defaults } },
    {
      label: "cd_dvd_label live QL-820NWB 58dia",
      styleId: "cd_dvd_label",
      options: { ...defaults, context: ql58.marginContext },
      capabilities: ql58.capabilities,
      profile: ql58.profile,
    },
  );

  // 3. oval_label
  const epsonOval = makeDeviceContext({
    adapter: "epson_labelworks",
    model: "LW-Z900",
    dpi: 360,
    printablePoints: 354,
    minLenDots: 538,
    maxLenDots: 538,
    tapeWidthMm: 36,
    labelWidthMm: 25.4,
    labelLengthMm: 38.1,
    crossMinMarginMm: (25.4 - (354 * 25.4) / 360) / 2,
    mediaShape: "oval",
    labelShape: { kind: "oval" },
    loadedMedia: { kind: "die_cut_oval", shape: "oval", width_mm: 36, media_type: 97 },
  });
  cases.push(
    { label: "oval_label offline", styleId: "oval_label", options: { ...defaults } },
    {
      label: "oval_label offline (subtitle)",
      styleId: "oval_label",
      options: { ...defaults, specialSubtitle: "副标题" },
    },
    {
      label: "oval_label live Epson TR=97",
      styleId: "oval_label",
      options: { ...defaults, context: epsonOval.marginContext },
      capabilities: epsonOval.capabilities,
      profile: epsonOval.profile,
    },
  );

  // 4. wristband
  const ql2Wristband = makeDeviceContext({
    adapter: "brother_ql2",
    model: "QL-4150NWB",
    dpi: 300,
    printablePoints: 265,
    minLenDots: 1630,
    maxLenDots: 1630,
    tapeWidthMm: 25.4,
    labelWidthMm: 25.4,
    labelLengthMm: 254,
    dieCutFixedMarginMm: 0,
    crossMinMarginMm: 1.524,
    mediaCode: "25x254wristband",
    mediaShape: "wristband",
    labelShape: { kind: "wristband", tails: { leading_mm: 80.01, trailing_mm: 35.98 } },
    loadedMedia: {
      kind: "die_cut",
      shape: "wristband",
      matched_code: "25x254wristband",
      width_mm: 25.4,
      length_mm: 254,
      media_type: 0x4b,
    },
  });
  cases.push(
    { label: "wristband offline", styleId: "wristband", options: { ...defaults } },
    {
      label: "wristband live QL-4150NWB",
      styleId: "wristband",
      options: { ...defaults, context: ql2Wristband.marginContext },
      capabilities: ql2Wristband.capabilities,
      profile: ql2Wristband.profile,
    },
  );

  // 5. price_tag
  const ql2PriceTag = makeDeviceContext({
    adapter: "brother_ql2",
    model: "QL-4150NWB",
    dpi: 300,
    printablePoints: 638,
    minLenDots: 238,
    maxLenDots: 238,
    tapeWidthMm: 57,
    labelWidthMm: 57,
    labelLengthMm: 26,
    dieCutFixedMarginMm: 0,
    crossMinMarginMm: 1.4393333333333331,
    mediaCode: "57x26pricetag",
    mediaShape: "price_tag",
    labelShape: {
      kind: "price_tag",
      corner_radius_mm: 2.2,
      folds: [
        { position_axis: "feed", position_ratio: 0.5, style: "fold", invert_back_panel: true },
      ],
      keepout_zones: [
        {
          kind: "cutout",
          enforcement: "warn",
          rect: { feed_start_mm: 5.04, feed_end_mm: 15.04, cross_end_mm: 19.06 },
        },
        {
          kind: "cutout",
          enforcement: "warn",
          rect: { feed_start_mm: 5.04, feed_end_mm: 15.04, cross_start_mm: 35.06 },
        },
      ],
    },
    loadedMedia: {
      kind: "die_cut",
      shape: "price_tag",
      matched_code: "57x26pricetag",
      width_mm: 57,
      length_mm: 26,
      media_type: 0x4b,
    },
  });
  cases.push(
    { label: "price_tag offline", styleId: "price_tag", options: { ...defaults } },
    {
      label: "price_tag live QL-4150NWB",
      styleId: "price_tag",
      options: { ...defaults, context: ql2PriceTag.marginContext },
      capabilities: ql2PriceTag.capabilities,
      profile: ql2PriceTag.profile,
    },
  );

  // 6. glasses_tag: both presets offline + live QL2
  for (const [preset, wMm, lMm, pts, lenDots] of [
    ["30x18glasses", 30, 18, 319, 143],
    ["35x21glasses", 35, 21, 378, 179],
  ] as const) {
    cases.push({
      label: `glasses_tag offline (${preset})`,
      styleId: "glasses_tag",
      options: { ...defaults, glassesPreset: preset },
    });
    const live = makeDeviceContext({
      adapter: "brother_ql2",
      model: "QL-2150NWB",
      dpi: 300,
      printablePoints: pts,
      minLenDots: lenDots,
      maxLenDots: lenDots,
      tapeWidthMm: wMm,
      labelWidthMm: wMm,
      labelLengthMm: lMm,
      dieCutFixedMarginMm: 0,
      crossMinMarginMm: 1.524,
      mediaCode: preset,
      mediaShape: "glasses",
      labelShape: {
        kind: "glasses",
        corner_radius_mm: 1.2,
        folds: [
          { position_axis: "feed", position_ratio: 0.5, style: "fold", invert_back_panel: true },
        ],
      },
      loadedMedia: {
        kind: "die_cut",
        shape: "glasses",
        matched_code: preset,
        width_mm: wMm,
        length_mm: lMm,
        media_type: 0x4b,
      },
    });
    cases.push({
      label: `glasses_tag live QL-2150NWB (${preset})`,
      styleId: "glasses_tag",
      options: { ...defaults, glassesPreset: preset, context: live.marginContext },
      capabilities: live.capabilities,
      profile: live.profile,
    });
  }

  // 7. self_expiring
  const ql2SelfExp = makeDeviceContext({
    adapter: "brother_ql2",
    model: "QL-4150NWB",
    dpi: 300,
    printablePoints: 519,
    minLenDots: 769,
    maxLenDots: 769,
    tapeWidthMm: 47,
    labelWidthMm: 47,
    labelLengthMm: 71,
    dieCutFixedMarginMm: 0,
    crossMinMarginMm: 1.524,
    mediaCode: "47x71selfexpiring",
    mediaShape: "self_expiring",
    labelShape: { kind: "self_expiring" },
    loadedMedia: {
      kind: "die_cut",
      shape: "self_expiring",
      matched_code: "47x71selfexpiring",
      width_mm: 47,
      length_mm: 71,
      media_type: 0x4b,
    },
  });
  cases.push(
    { label: "self_expiring offline", styleId: "self_expiring", options: { ...defaults } },
    {
      label: "self_expiring live QL-4150NWB",
      styleId: "self_expiring",
      options: { ...defaults, context: ql2SelfExp.marginContext },
      capabilities: ql2SelfExp.capabilities,
      profile: ql2SelfExp.profile,
    },
  );

  // 8. folder_index: all 3 widths (18 / 24 / 36 mm) at default & min lengths + live Epson TR=17
  for (const [widthMm, dots, crossMin] of [
    [18, 180, 1.38],
    [24, 240, 1.84],
    [36, 361, 2.717666666666668],
  ] as const) {
    const live = makeDeviceContext({
      adapter: "epson_labelworks",
      model: "LW-Z5000",
      dpi: 300,
      printablePoints: dots,
      minLenDots: 1,
      maxLenDots: 11811,
      tapeWidthMm: widthMm,
      crossMinMarginMm: crossMin,
      mediaShape: "folder",
      labelShape: {
        kind: "folder",
        folds: [
          { position_axis: "cross", position_ratio: 0.5, style: "fold", invert_back_panel: true },
        ],
      },
      loadedMedia: { kind: "folder", shape: "folder", width_mm: widthMm, media_type: 17 },
    });
    cases.push(
      {
        label: `folder_index offline (${widthMm}mm x 60mm)`,
        styleId: "folder_index",
        options: { ...defaults, folderWidthMm: widthMm, folderLengthMm: 60 },
      },
      {
        label: `folder_index offline (${widthMm}mm x 20mm min)`,
        styleId: "folder_index",
        options: { ...defaults, folderWidthMm: widthMm, folderLengthMm: 20 },
      },
      {
        label: `folder_index live Epson TR=17 (${widthMm}mm)`,
        styleId: "folder_index",
        options: {
          ...defaults,
          folderWidthMm: widthMm,
          folderLengthMm: 60,
          context: live.marginContext,
        },
        capabilities: live.capabilities,
        profile: live.profile,
      },
    );
  }

  return cases;
}

describe("special-shape layout preflight checks across every style and spec (B-1)", () => {
  it("covers every special-shape layout style", () => {
    const cases = buildAllSpecialShapeCases();
    const covered = new Set(cases.map((c) => c.styleId));
    for (const style of SPECIAL_SHAPE_LAYOUT_STYLES) {
      expect(covered.has(style.id), `Missing preflight test case for ${style.id}`).toBe(true);
    }
  });

  it("generates documents with no schema error, no bounds/keepout issues, and passing text preflight for every spec", () => {
    const failures: string[] = [];

    for (const tc of buildAllSpecialShapeCases()) {
      const style = styleById(tc.styleId);
      const result = generateUnifiedLayoutDocument(makeBaseDoc(), style, tc.options);
      const doc = result.document;

      const validation = validateUnifiedDocument(doc);
      if (!validation.valid) {
        failures.push(`${tc.label}: invalid schema ${JSON.stringify(validation.issues)}`);
        continue;
      }

      const docIssues = collectDocumentIssues(doc, {
        labelShape: doc.canvas.label_shape ?? null,
      });
      if (docIssues.length > 0) {
        failures.push(
          `${tc.label}: document issues [${docIssues.map((i) => `${i.code}:${i.message}`).join(", ")}]`,
        );
      }

      const preMonoDoc = projectUnifiedDocumentToMono(doc);
      const monoWarnings = editorModel.documentWarnings(preMonoDoc, {}, null, 0, {
        capabilities: tc.capabilities ?? undefined,
        profile: tc.profile ?? undefined,
      });
      if (monoWarnings.length > 0) {
        failures.push(`${tc.label}: documentWarnings [${monoWarnings.join("; ")}]`);
      }

      const prepared = prepareUnifiedMonoDocumentForNative(
        doc,
        tc.capabilities ?? null,
        tc.profile ?? null,
        {},
      );
      const preparedMono = projectUnifiedDocumentToMono(prepared.doc);
      const scale = prepared.doc.canvas.dpi / 25.4;
      for (const obj of prepared.doc.objects) {
        if (!obj.visible || obj.type !== "text") continue;
        const monoObj = preparedMono.objects.find((m) => m.id === obj.id);
        expect(monoObj, `${tc.label}: missing projected mono text ${obj.id}`).toBeDefined();
        if (!monoObj) continue;
        const wPx = Math.max(1, obj.width_mm * scale);
        const hPx = Math.max(1, obj.height_mm * scale);
        const layout = editorTextLayout.layoutText(
          measureChar,
          monoObj,
          obj.content,
          wPx,
          hPx,
          scale,
        );
        if (!layout.fits) {
          failures.push(
            `${tc.label}: text "${obj.content}" overflows box (${obj.width_mm}x${obj.height_mm}mm, font=${obj.font_size_mm}mm, mode=${obj.text_box_mode})`,
          );
        }
        // Default text must also fit at its computed initial font_size_mm without emergency clipping.
        const clipLayout = editorTextLayout.layoutText(
          measureChar,
          { ...monoObj, text_box_mode: "clip", fix_frame_size: true },
          obj.content,
          wPx,
          hPx,
          scale,
        );
        if (!clipLayout.fits) {
          failures.push(
            `${tc.label}: initial font_size_mm=${obj.font_size_mm}mm for "${obj.content}" exceeds box (${obj.width_mm}x${obj.height_mm}mm)`,
          );
        }
      }
    }

    expect(failures).toEqual([]);
  });

  it("checks all non-special-shape built-in layout styles with defaults for text preflight", () => {
    const defaults = createDefaultLayoutParams();
    const failures: string[] = [];
    for (const style of BUILTIN_LAYOUT_STYLES) {
      if (SPECIAL_SHAPE_LAYOUT_STYLES.some((s) => s.id === style.id)) continue;
      const result = generateUnifiedLayoutDocument(makeBaseDoc(), style, defaults);
      const doc = result.document;
      const monoDoc = projectUnifiedDocumentToMono(doc);
      const scale = doc.canvas.dpi / 25.4;
      for (const obj of doc.objects) {
        if (!obj.visible || obj.type !== "text") continue;
        const monoObj = monoDoc.objects.find((m) => m.id === obj.id);
        if (!monoObj) continue;
        const wPx = Math.max(1, obj.width_mm * scale);
        const hPx = Math.max(1, obj.height_mm * scale);
        const layout = editorTextLayout.layoutText(
          measureChar,
          monoObj,
          obj.content,
          wPx,
          hPx,
          scale,
        );
        if (!layout.fits) {
          failures.push(
            `${style.id}: text "${obj.content}" overflows box (${obj.width_mm}x${obj.height_mm}mm, font=${obj.font_size_mm}mm, mode=${obj.text_box_mode})`,
          );
        }
      }
    }
    expect(failures).toEqual([]);
  });
});
