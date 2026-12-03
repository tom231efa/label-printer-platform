import { describe, expect, it, vi } from "vitest";
import {
  buildEditorResumeRequest,
  evaluateTilingSupport,
  groupPoolCandidatesSafe,
  MAX_UNIFIED_COPIES,
  needsColorDowngrade,
  resolveMaxCopies,
  resolvePrinterMaxColorMode,
  validateResumeStartPage,
  verifyNativePreviewSafe,
} from "./unified-mono-adapters.ts";
import {
  buildInitialDraftSettings,
  buildUnifiedSourceRef,
  evaluateDeviceDiagnostics,
  serializeSettingsForBackend,
  validateDraftSettings,
} from "./unified-print-settings.ts";
import { createPendingPrintController } from "./unified-print-submit.ts";
import {
  CAPS_EPSON,
  CAPS_FBPL,
  CAPS_PT,
  CAPS_QL_BICOLOR,
  CAPS_QL2_NOCUT,
  CAPS_TDRJ,
  CAPS_VC500W,
  makeDoc,
  PRINTER_EPSON,
  PRINTER_FBPL,
  PRINTER_IPP,
  PRINTER_PT,
  PRINTER_QL_BICOLOR,
  PRINTER_QL2_NOCUT,
  PRINTER_TDRJ,
  PRINTER_VC500W,
  SAMPLE_RECOVERY_OPTIONS,
} from "./unified-print-test-fixtures.ts";
import type { UnifiedPreparedPreview, UnifiedPrintHostServices } from "./unified-print-types.ts";

describe("P5-2 adapter settings serialization & constraints", () => {
  it("serializes Brother VC-500W with exact full-color fields and omits monochrome fields", () => {
    const doc = {
      ...makeDoc("full_color"),
      print_prefs: {
        mode: "color" as const,
        brightness: 2,
        color_balance: [1, -1, 3] as [number, number, number],
        cut_mode: "half" as const,
      },
    };
    const draft = buildInitialDraftSettings(PRINTER_VC500W, CAPS_VC500W, doc);
    const payload = serializeSettingsForBackend(draft, PRINTER_VC500W, CAPS_VC500W, doc);
    expect(payload).toEqual({
      mode: "standard",
      cut_mode: "each_label",
      half_cut: true,
      collate: true,
      brightness: 2,
      color_balance: [1, -1, 3],
    });
    expect(resolveMaxCopies(PRINTER_VC500W, CAPS_VC500W)).toBe(99);
  });

  it("includes two_color & bicolor_dither on QL bicolor only for bicolor documents", () => {
    const bicolorDoc = makeDoc("bicolor_black_red");
    const biDraft = buildInitialDraftSettings(PRINTER_QL_BICOLOR, CAPS_QL_BICOLOR, bicolorDoc, {
      mode: "high_resolution",
      bicolor_dither: true,
    });
    const biPayload = serializeSettingsForBackend(
      biDraft,
      PRINTER_QL_BICOLOR,
      CAPS_QL_BICOLOR,
      bicolorDoc,
    );
    expect(biPayload.mode).toBe("standard");
    expect(biPayload.two_color).toBe(true);
    expect(biPayload.bicolor_dither).toBe(true);
    expect(validateDraftSettings(biDraft, PRINTER_QL_BICOLOR, CAPS_QL_BICOLOR, bicolorDoc)).toEqual(
      [],
    );

    const monoDoc = makeDoc("monochrome");
    const monoDraft = buildInitialDraftSettings(PRINTER_QL_BICOLOR, CAPS_QL_BICOLOR, monoDoc);
    const monoPayload = serializeSettingsForBackend(
      monoDraft,
      PRINTER_QL_BICOLOR,
      CAPS_QL_BICOLOR,
      monoDoc,
    );
    expect(monoPayload.two_color).toBeUndefined();
    expect(monoPayload.bicolor_dither).toBeUndefined();
  });

  it("forces cut_mode=none on QL2 without cutter while preserving density and custom_record", () => {
    const doc = makeDoc("monochrome");
    const draft = buildInitialDraftSettings(PRINTER_QL2_NOCUT, CAPS_QL2_NOCUT, doc, {
      density: 3,
      custom_record: "LOT-2026",
      cut_mode: "each_label",
    });
    const payload = serializeSettingsForBackend(draft, PRINTER_QL2_NOCUT, CAPS_QL2_NOCUT, doc);
    expect(payload.cut_mode).toBe("none");
    expect(payload.density).toBe(3);
    expect(payload.custom_record).toBe("LOT-2026");
  });

  it("serializes FBPL speed_ips as string and drops cut_every_n on non-cutter post_print", () => {
    const doc = makeDoc("monochrome");
    const draft = buildInitialDraftSettings(PRINTER_FBPL, CAPS_FBPL, doc, {
      post_print: "tear_on",
      speed_ips: "6",
      cut_mode: "every_n",
      cut_every_n: 5,
    });
    const payload = serializeSettingsForBackend(draft, PRINTER_FBPL, CAPS_FBPL, doc);
    expect(payload.speed_ips).toBe("6");
    expect(payload.cut_mode).toBe("none");
    expect(payload.cut_every_n).toBeUndefined();
  });

  it("serializes Brother PT cut_first_group_n and Epson LW drop_stop without leaking foreign fields", () => {
    const doc = makeDoc("monochrome");
    const ptDraft = buildInitialDraftSettings(PRINTER_PT, CAPS_PT, doc, {
      cut_mode: "every_n",
      cut_every_n: 5,
      cut_first_group_n: 2,
      half_cut: true,
    });
    const ptPayload = serializeSettingsForBackend(ptDraft, PRINTER_PT, CAPS_PT, doc);
    expect(ptPayload.cut_every_n).toBe(5);
    expect(ptPayload.cut_first_group_n).toBe(2);
    expect(ptPayload.drop_stop).toBeUndefined();
    expect(ptPayload.density).toBeUndefined();

    const epsonDraft = buildInitialDraftSettings(PRINTER_EPSON, CAPS_EPSON, doc, {
      density: -2,
      drop_stop: true,
    });
    const epsonPayload = serializeSettingsForBackend(epsonDraft, PRINTER_EPSON, CAPS_EPSON, doc);
    expect(epsonPayload.density).toBe(-2);
    expect(epsonPayload.drop_stop).toBe(true);
    expect(epsonPayload.chain_print).toBeUndefined();
    expect(epsonPayload.margin_mm).toBeUndefined();
    expect(epsonPayload.die_cut_width_offset).toBeUndefined();
    expect(epsonPayload.die_cut_length_offset).toBeUndefined();
  });

  it("handles Epson die-cut alignment offsets when supported, resets/omits when unsupported, and preserves across preview verify (F4-2)", () => {
    const doc = makeDoc("monochrome");
    const dieCutCaps = {
      ...CAPS_EPSON,
      fields: {
        ...CAPS_EPSON.fields,
        die_cut_width_offset: {
          supported: true,
          group: "模切标签对齐",
          label: "标签带宽度方向",
          min: -5,
          max: 5,
          step: 1,
          default: 0,
        },
        die_cut_length_offset: {
          supported: true,
          group: "模切标签对齐",
          label: "标签带长度方向",
          min: -5,
          max: 5,
          step: 1,
          default: 0,
        },
      },
    };

    // 1. Supported: defaults to 0, accepts valid changes, validates & serializes cleanly
    const initial = buildInitialDraftSettings(PRINTER_EPSON, dieCutCaps, doc);
    expect(initial.die_cut_width_offset).toBe(0);
    expect(initial.die_cut_length_offset).toBe(0);

    const adjusted = buildInitialDraftSettings(PRINTER_EPSON, dieCutCaps, doc, {
      die_cut_width_offset: 3,
      die_cut_length_offset: -4,
    });
    const payload = serializeSettingsForBackend(adjusted, PRINTER_EPSON, dieCutCaps, doc);
    expect(payload.die_cut_width_offset).toBe(3);
    expect(payload.die_cut_length_offset).toBe(-4);
    expect(validateDraftSettings(adjusted, PRINTER_EPSON, dieCutCaps, doc)).toEqual([]);

    // 2. Preview verification preserves die_cut offsets returned by backend without throwing
    const verified = verifyNativePreviewSafe(
      {
        source_pages: [{ png_base64: "AAAA", width: 384, height: 384 }],
        output_order: [0],
        cut_after: [true],
        half_cut_after: [false],
        half_cut_requested: false,
        profile: dieCutCaps.modes[0] as never,
        effective_settings: {
          mode: "fast",
          cut_mode: "each_label",
          die_cut_width_offset: 3,
          die_cut_length_offset: -4,
        } as never,
        media_signature: "sig-epson-dc",
        target_fingerprint: "a".repeat(64),
        dispatch_mode: "fixed",
        priority: 50,
        scheduling: {
          reason: "单机打印",
          strategy: "model_and_media",
          selected_printer_id: PRINTER_EPSON.id,
          targets: [],
          candidates: [
            {
              printer_id: PRINTER_EPSON.id,
              name: PRINTER_EPSON.name,
              eligible: true,
              reasons: [],
            },
          ],
        },
      } as never,
      1,
      1,
      { printer_id: PRINTER_EPSON.id, candidate_printer_ids: [], priority: 50 },
    );
    expect(
      (verified.effective_settings as Record<string, unknown> | undefined)?.die_cut_width_offset,
    ).toBe(3);
    expect(
      (verified.effective_settings as Record<string, unknown> | undefined)?.die_cut_length_offset,
    ).toBe(-4);

    // 3. Unsupported capabilities (e.g. after switching to continuous tape): resets to null and omits non-zero
    const afterSwap = buildInitialDraftSettings(PRINTER_EPSON, CAPS_EPSON, doc, {
      die_cut_width_offset: 3,
      die_cut_length_offset: -4,
    });
    expect(afterSwap.die_cut_width_offset).toBeNull();
    expect(afterSwap.die_cut_length_offset).toBeNull();
    const contPayload = serializeSettingsForBackend(afterSwap, PRINTER_EPSON, CAPS_EPSON, doc);
    expect(contPayload.die_cut_width_offset).toBeUndefined();
    expect(contPayload.die_cut_length_offset).toBeUndefined();

    // 4. Out-of-range saved values reset to field default (0) when capability bounds narrow
    const narrowCaps = {
      ...dieCutCaps,
      fields: {
        ...dieCutCaps.fields,
        die_cut_width_offset: { supported: true, min: -2, max: 2, step: 1, default: 0 },
        die_cut_length_offset: { supported: true, min: -2, max: 2, step: 1, default: 0 },
      },
    };
    const narrowed = buildInitialDraftSettings(PRINTER_EPSON, narrowCaps, doc, {
      die_cut_width_offset: 4,
      die_cut_length_offset: -2,
    });
    expect(narrowed.die_cut_width_offset).toBe(0);
    expect(narrowed.die_cut_length_offset).toBe(-2);

    // 5. Validation catches direct out-of-range offsets and non-zero offsets when unsupported
    expect(
      validateDraftSettings(
        { ...adjusted, die_cut_width_offset: 9 },
        PRINTER_EPSON,
        dieCutCaps,
        doc,
      ),
    ).toContain("模切标签对齐超出范围");
    expect(
      validateDraftSettings(
        { ...afterSwap, die_cut_length_offset: 2 },
        PRINTER_EPSON,
        CAPS_EPSON,
        doc,
      ),
    ).toContain("当前耗材不支持模切标签对齐");

    // 6. Pool candidate grouping handles die-cut offsets natively without stripping:
    // preserves offsets on compatible Epson die-cut candidate and drops them on Brother PT.
    const epsonDieCut300 = { ...PRINTER_EPSON, id: "epson-dc-300", name: "Epson 300" };
    const epsonDieCut300Caps = {
      ...dieCutCaps,
      modes: dieCutCaps.modes.map((m) => ({ ...m, feed_dpi: 300, head_dpi: 300 })),
    };
    const grouped = groupPoolCandidatesSafe({
      primary: PRINTER_EPSON,
      primaryCaps: dieCutCaps,
      primarySettings: payload,
      primaryProfile: dieCutCaps.modes[0] as never,
      printers: [PRINTER_EPSON, epsonDieCut300, PRINTER_PT],
      candidateIds: [epsonDieCut300.id, PRINTER_PT.id],
      capabilitiesById: new Map([
        [epsonDieCut300.id, epsonDieCut300Caps],
        [PRINTER_PT.id, CAPS_PT],
      ]),
    });
    expect(grouped.groupRejections).toEqual({});
    const epsonGroup = grouped.groups.find((g) => g.printer_ids.includes(epsonDieCut300.id));
    const ptGroup = grouped.groups.find((g) => g.printer_ids.includes(PRINTER_PT.id));
    expect(
      (epsonGroup?.settings as Record<string, unknown> | undefined)?.die_cut_width_offset,
    ).toBe(3);
    expect(
      (epsonGroup?.settings as Record<string, unknown> | undefined)?.die_cut_length_offset,
    ).toBe(-4);
    expect(
      (ptGroup?.settings as Record<string, unknown> | undefined)?.die_cut_width_offset,
    ).toBeUndefined();
    expect(
      (ptGroup?.settings as Record<string, unknown> | undefined)?.die_cut_length_offset,
    ).toBeUndefined();
  });

  it("enforces tiling restrictions across all adapters matching backend rules", () => {
    expect(
      evaluateTilingSupport({
        printer: PRINTER_VC500W,
        capabilities: CAPS_VC500W,
        profile: CAPS_VC500W.modes[0] ?? null,
        settings: null,
      }).supported,
    ).toBe(false);

    expect(
      evaluateTilingSupport({
        printer: PRINTER_PT,
        capabilities: CAPS_PT,
        profile: CAPS_PT.modes[0] ?? null,
        settings: { expected_media_type: 0x11 },
      }).supported,
    ).toBe(false);

    expect(
      evaluateTilingSupport({
        printer: PRINTER_QL_BICOLOR,
        capabilities: CAPS_QL_BICOLOR,
        profile: CAPS_QL_BICOLOR.modes[0] ?? null,
        settings: { media_code: "29x90" },
      }).supported,
    ).toBe(false);

    expect(
      evaluateTilingSupport({
        printer: PRINTER_TDRJ,
        capabilities: CAPS_TDRJ,
        profile: CAPS_TDRJ.modes[0] ?? null,
        settings: { media_code: "rd_51x26" },
      }).supported,
    ).toBe(false);

    expect(
      evaluateTilingSupport({
        printer: PRINTER_FBPL,
        capabilities: CAPS_FBPL,
        profile: CAPS_FBPL.modes[0] ?? null,
        settings: { media_sense: "gap" },
      }).supported,
    ).toBe(false);

    expect(
      evaluateTilingSupport({
        printer: PRINTER_FBPL,
        capabilities: CAPS_FBPL,
        profile: CAPS_FBPL.modes[0] ?? null,
        settings: { media_sense: "continuous" },
      }).supported,
    ).toBe(true);
  });

  it("caps copies at 1000, sets editor_kind=unified on source_ref, and detects color downgrade", () => {
    expect(resolveMaxCopies(PRINTER_PT, CAPS_PT)).toBe(MAX_UNIFIED_COPIES);
    expect(resolveMaxCopies(PRINTER_IPP, null)).toBe(99);
    expect(buildUnifiedSourceRef({ templateId: "tpl-1", draftId: "dr-1" })).toEqual({
      source_kind: "editor",
      editor_kind: "unified",
      template_id: "tpl-1",
      draft_id: "dr-1",
    });

    expect(resolvePrinterMaxColorMode(PRINTER_PT, CAPS_PT)).toBe("monochrome");
    expect(
      resolvePrinterMaxColorMode(
        { ...PRINTER_QL_BICOLOR, roll_media_kind: "dk_2205_mono" },
        { ...CAPS_QL_BICOLOR, roll_media_kind: "dk_2205_mono" },
      ),
    ).toBe("monochrome");
    expect(needsColorDowngrade("full_color", "monochrome")).toBe(true);
    expect(needsColorDowngrade("bicolor_black_red", "monochrome")).toBe(true);
    expect(needsColorDowngrade("monochrome", "full_color")).toBe(false);
  });

  it("validates recovery start pages, builds resume request, and freezes idempotency keys on retry", async () => {
    expect(validateResumeStartPage(5, 10)).toEqual({
      startPage: 5,
      confirmedPages: 4,
      remainingPages: 6,
    });
    expect(() => validateResumeStartPage(0, 10)).toThrow();
    expect(() => validateResumeStartPage(11, 10)).toThrow();

    const resumeReq = buildEditorResumeRequest(SAMPLE_RECOVERY_OPTIONS, 5);
    expect(resumeReq.startPage).toBe(5);
    expect(resumeReq.endPage).toBe(10);
    expect(resumeReq.editorKind).toBe("unified");
    expect(resumeReq.jobSettings?.cut_mode).toBe("every_n");
    expect(resumeReq.jobSettings?.cut_every_n).toBe(3);

    const ctrl = createPendingPrintController();
    const seenKeys: string[] = [];
    const submitNativeJob = vi
      .fn()
      .mockImplementationOnce(async (req: { idempotency_key: string }) => {
        seenKeys.push(req.idempotency_key);
        throw new Error("NETWORK_TIMEOUT");
      })
      .mockImplementationOnce(async (req: { idempotency_key: string }) => {
        seenKeys.push(req.idempotency_key);
        return { job: { id: "j1" }, created: true };
      });
    const host = {
      getPrintCapabilities: vi.fn(),
      previewPrint: vi.fn(),
      submitNativeJob,
    } as unknown as UnifiedPrintHostServices;
    const prepared = {
      kind: "native",
      nativeRequest: {
        printer_id: "pt-1",
        name: "Test",
        pages_base64: ["AAAA"],
        copies: 1,
        settings: {},
        media_signature: null,
        target_fingerprint: null,
        idempotency_key: "fixed-idem-key-1234",
        dispatch_mode: "fixed",
        candidate_targets: [],
        priority: 50,
      },
      batchRequest: null,
      nextSequence: null,
    } as unknown as UnifiedPreparedPreview;

    await expect(ctrl.submit(prepared, host)).rejects.toThrow("NETWORK_TIMEOUT");
    expect(ctrl.hasPending()).toBe(true);
    const retried = await ctrl.retry(host);
    expect(retried.created).toBe(true);
    expect(ctrl.hasPending()).toBe(false);
    expect(seenKeys).toEqual(["fixed-idem-key-1234", "fixed-idem-key-1234"]);
  });

  it("evaluates widthMismatch against printable height (not nominal tape width) for mono native printers", () => {
    const epsonBaseMode = CAPS_EPSON.modes[0];
    const ptBaseMode = CAPS_PT.modes[0];
    expect(epsonBaseMode).toBeDefined();
    expect(ptBaseMode).toBeDefined();
    if (!epsonBaseMode || !ptBaseMode) return;

    // 1. Real hardware Epson LW-Z5000 24 mm: printable_height_points=240 @ 300 dpi = 20.32 mm
    const epson24Caps = {
      ...CAPS_EPSON,
      modes: [
        {
          ...epsonBaseMode,
          printable_height_points: 240,
          head_dpi: 300,
          feed_dpi: 300,
          tape_width_mm: 24,
        },
      ],
    };
    const epsonSyncedDoc = makeDoc("monochrome", {
      width_mm: 60,
      height_mm: (240 * 25.4) / 300,
      dpi: 300,
    });
    const epsonDraft = buildInitialDraftSettings(PRINTER_EPSON, epson24Caps, epsonSyncedDoc);
    const epsonOk = evaluateDeviceDiagnostics({
      printer: PRINTER_EPSON,
      capabilities: epson24Caps,
      doc: epsonSyncedDoc,
      draft: epsonDraft,
    });
    expect(epsonOk.some((d) => d.key === "uPrint.warn.widthMismatch")).toBe(false);

    // Nominal 24 mm canvas DOES trigger widthMismatch against 20.32 mm printable height
    const epsonNominalDoc = makeDoc("monochrome", { width_mm: 60, height_mm: 24, dpi: 300 });
    const epsonBad = evaluateDeviceDiagnostics({
      printer: PRINTER_EPSON,
      capabilities: epson24Caps,
      doc: epsonNominalDoc,
      draft: epsonDraft,
    });
    expect(epsonBad.some((d) => d.key === "uPrint.warn.widthMismatch")).toBe(true);

    // 2. Real hardware Brother PT-P950NW 12 mm: printable_height_points=150 @ 360 dpi = 10.5833 mm
    const pt12Printer = { ...PRINTER_PT, media_width_mm: 12 };
    const pt12Caps = {
      ...CAPS_PT,
      loaded_media: { media_type: 1, width_mm: 12, source: "brother_status" },
      modes: [
        {
          ...ptBaseMode,
          printable_height_points: 150,
          head_dpi: 360,
          feed_dpi: 360,
          tape_width_mm: 12,
        },
      ],
    };
    const pt12SyncedDoc = makeDoc("monochrome", {
      width_mm: 60,
      height_mm: (150 * 25.4) / 360,
      dpi: 360,
    });
    const pt12Draft = buildInitialDraftSettings(pt12Printer, pt12Caps, pt12SyncedDoc);
    expect(
      evaluateDeviceDiagnostics({
        printer: pt12Printer,
        capabilities: pt12Caps,
        doc: pt12SyncedDoc,
        draft: pt12Draft,
      }).some((d) => d.key === "uPrint.warn.widthMismatch"),
    ).toBe(false);

    // Portrait synced PT 12 mm also has zero widthMismatch warnings
    const pt12PortraitDoc = makeDoc("monochrome", {
      orientation: "portrait",
      width_mm: (150 * 25.4) / 360,
      height_mm: 60,
      dpi: 360,
    });
    expect(
      evaluateDeviceDiagnostics({
        printer: pt12Printer,
        capabilities: pt12Caps,
        doc: pt12PortraitDoc,
        draft: pt12Draft,
      }).some((d) => d.key === "uPrint.warn.widthMismatch"),
    ).toBe(false);

    // Nominal 12 mm canvas triggers widthMismatch
    const pt12NominalDoc = makeDoc("monochrome", { width_mm: 60, height_mm: 12, dpi: 360 });
    expect(
      evaluateDeviceDiagnostics({
        printer: pt12Printer,
        capabilities: pt12Caps,
        doc: pt12NominalDoc,
        draft: pt12Draft,
      }).some((d) => d.key === "uPrint.warn.widthMismatch"),
    ).toBe(true);

    // 3. Brother FBPL upright 60x40 mm: matches on 60x40, warns on 80x40
    const fbplOkDoc = makeDoc("monochrome", { width_mm: 60, height_mm: 40, dpi: 203 });
    const fbplDraft = buildInitialDraftSettings(PRINTER_FBPL, CAPS_FBPL, fbplOkDoc);
    expect(
      evaluateDeviceDiagnostics({
        printer: PRINTER_FBPL,
        capabilities: CAPS_FBPL,
        doc: fbplOkDoc,
        draft: fbplDraft,
      }).some((d) => d.key === "uPrint.warn.widthMismatch"),
    ).toBe(false);
    const fbplMismatchDoc = makeDoc("monochrome", { width_mm: 80, height_mm: 40, dpi: 203 });
    expect(
      evaluateDeviceDiagnostics({
        printer: PRINTER_FBPL,
        capabilities: CAPS_FBPL,
        doc: fbplMismatchDoc,
        draft: fbplDraft,
      }).some((d) => d.key === "uPrint.warn.widthMismatch"),
    ).toBe(true);

    // 4. Brother QL bicolor 62 mm & VC-500W 50 mm keep nominal color rules
    const qlBiDoc = makeDoc("bicolor_black_red", { width_mm: 100, height_mm: 62, dpi: 300 });
    const qlBiDraft = buildInitialDraftSettings(PRINTER_QL_BICOLOR, CAPS_QL_BICOLOR, qlBiDoc);
    expect(
      evaluateDeviceDiagnostics({
        printer: PRINTER_QL_BICOLOR,
        capabilities: CAPS_QL_BICOLOR,
        doc: qlBiDoc,
        draft: qlBiDraft,
      }).some((d) => d.key === "uPrint.warn.widthMismatch"),
    ).toBe(false);

    const vcDoc = makeDoc("full_color", { width_mm: 85, height_mm: 50, dpi: 320 });
    const vcDraft = buildInitialDraftSettings(PRINTER_VC500W, CAPS_VC500W, vcDoc);
    expect(
      evaluateDeviceDiagnostics({
        printer: PRINTER_VC500W,
        capabilities: CAPS_VC500W,
        doc: vcDoc,
        draft: vcDraft,
      }).some((d) => d.key === "uPrint.warn.widthMismatch"),
    ).toBe(false);
  });

  it("omits margin_mm when QL manually switches from continuous to die-cut (F9-1 live fix)", () => {
    const doc = makeDoc("monochrome", { width_mm: 58, height_mm: 58, dpi: 300 });
    const qlContCaps = {
      ...CAPS_QL_BICOLOR,
      color_capability: "monochrome_1bit",
      roll_media_kind: "dk_2205_mono",
      fields: {
        ...CAPS_QL_BICOLOR.fields,
        margin_mm: { supported: true, adjustable: true, min: 2.9633, max: 127, step: 0.5 },
      },
    };
    const draft = {
      ...buildInitialDraftSettings(PRINTER_QL_BICOLOR, qlContCaps, doc),
      media_code: "29x90",
      margin_mm: 3,
    };
    const payload = serializeSettingsForBackend(draft, PRINTER_QL_BICOLOR, qlContCaps, doc);
    expect(payload.margin_mm).toBeUndefined();
  });

  it("serializes and validates margin_mm when QL switches from die-cut back to continuous (F11)", () => {
    const fixed35Mm = (35 * 25.4) / 300;
    const doc = makeDoc("monochrome", { width_mm: 62, height_mm: 62, dpi: 300 });
    const baseMode = CAPS_QL_BICOLOR.modes[0];
    if (!baseMode) throw new Error("missing base mode");
    const qlDieCaps = {
      ...CAPS_QL_BICOLOR,
      color_capability: "monochrome_1bit",
      roll_media_kind: "dk_2205_mono",
      default_settings: {
        ...CAPS_QL_BICOLOR.default_settings,
        media_code: "29x90",
        margin_mm: 0,
      },
      modes: [
        {
          ...baseMode,
          media_code: "29x90",
          media_shape: "rectangular",
          label_width_mm: 29,
          label_length_mm: 90,
          margin_dots: 0,
          min_margin_dots: 0,
          max_margin_dots: 0,
          actual_margin_mm: 0,
        },
      ],
      fields: {
        ...CAPS_QL_BICOLOR.fields,
        margin_mm: {
          supported: false,
          adjustable: false,
          fixed: 0,
          min: 0,
          max: 0,
          continuous_min: fixed35Mm,
          continuous_max: 127,
        },
      },
    };
    const contDraft = {
      ...buildInitialDraftSettings(PRINTER_QL_BICOLOR, qlDieCaps, doc),
      media_code: "62",
      margin_mm: 10,
    };
    const payload = serializeSettingsForBackend(contDraft, PRINTER_QL_BICOLOR, qlDieCaps, doc);
    expect(payload.margin_mm).toBe(10);
    expect(validateDraftSettings(contDraft, PRINTER_QL_BICOLOR, qlDieCaps, doc)).toEqual([]);
    expect(
      validateDraftSettings({ ...contDraft, margin_mm: 1 }, PRINTER_QL_BICOLOR, qlDieCaps, doc)
        .length,
    ).toBeGreaterThan(0);

    // Switching back to die-cut still omits margin_mm.
    const diePayload = serializeSettingsForBackend(
      { ...contDraft, media_code: "29x90", margin_mm: 10 },
      PRINTER_QL_BICOLOR,
      qlDieCaps,
      doc,
    );
    expect(diePayload.margin_mm).toBeUndefined();
  });
});
