import { describe, expect, it } from "vitest";
import { createDefaultUnifiedDocument } from "../../model/index.ts";
import { bindText } from "../../shared-mono/editor-model.ts";
import {
  defaultSegment,
  previewSequence,
  sequenceDefaults,
  sequenceValue,
} from "../../shared-mono/editor-sequence.ts";
import { createUnifiedEditorStore, createUnifiedObject } from "../../store/index.ts";
import {
  advanceSequenceDraft,
  buildBarcodePartialSequencePlan,
  codepointSelectionFromUtf16,
  createSequenceSegment,
  evaluateSequenceAt,
  evaluateSequencePreview,
  expandSequenceValues,
  findBarcodeDigitSpans,
  getBarcodeSequenceSummary,
  normalizeSequenceDraft,
  resetSequenceDraftProgress,
  resolveBarcodeTargets,
  resolveDateTimeTargets,
  suggestSequenceFieldName,
  toMonoSequence,
  utf16RangeFromCodepoints,
} from "./sequence-helpers.ts";

describe("sequence-helpers parity with web/editor-sequence.js", () => {
  it("matches omitted-digits=0 semantics on explicit sequences and numeric segments while fresh defaults use digits=3", () => {
    // Fresh defaults from sequenceDefaults() & defaultSegment('numeric') use digits=3.
    const fresh = normalizeSequenceDraft(null);
    expect(fresh.digits).toBe(3);
    expect(fresh.zero_fill).toBe(true);
    expect(createSequenceSegment("numeric")).toEqual(defaultSegment("numeric"));

    // Explicit legacy sequence omitting digits evaluates as 0 (no zero-padding), matching web/editor-sequence.js:237.
    const omittedTop = normalizeSequenceDraft({
      enabled: true,
      mode: "numeric",
      start: 7,
      step: 1,
    });
    expect(omittedTop.digits).toBe(0);
    expect(evaluateSequenceAt(omittedTop, 0)).toBe(
      sequenceValue({ enabled: true, field: "打印序号", mode: "numeric", start: 7, step: 1 }, 0),
    );
    expect(evaluateSequenceAt(omittedTop, 0)).toBe("7");

    // Explicit numeric segment omitting digits also evaluates as 0 (no zero-padding).
    const omittedSeg = normalizeSequenceDraft({
      enabled: true,
      mode: "segments",
      segments: [
        { kind: "string", text: "ID-" },
        // Intentionally omit `digits` to simulate raw v1 / partial segment payload.
        { kind: "numeric", radix: 10, start: 5, step: 1 } as never,
      ],
    });
    expect(omittedSeg.segments[1]?.kind === "numeric" && omittedSeg.segments[1].digits).toBe(0);
    expect(evaluateSequenceAt(omittedSeg, 0)).toBe("ID-5");
    expect(evaluateSequenceAt(omittedSeg, 0)).toBe(
      sequenceValue(
        {
          ...sequenceDefaults(),
          enabled: true,
          mode: "segments",
          segments: [
            { kind: "string", text: "ID-" },
            { kind: "numeric", radix: 10, start: 5, step: 1 },
          ],
        },
        0,
      ),
    );
  });

  it("matches legacy numeric repeat, format placeholders, limits, zero_fill and thousand_sep 100%", () => {
    const legacy = normalizeSequenceDraft({
      enabled: true,
      field: "打印序号",
      mode: "numeric",
      start: 1,
      step: 1,
      digits: 3,
      prefix: "S-",
      suffix: "",
      repeat: 2,
    });
    expect(expandSequenceValues(legacy, 4)).toEqual(["S-001", "S-001", "S-002", "S-002"]);

    // Official format placeholder examples (#, up to 9 digits).
    const fmtCases: Array<[number, string, string]> = [
      [10, "0####", "0010"],
      [1000, "$#,###", "$1,000"],
      [55, "LABEL#", "LABEL55"],
      [55, "$#,###", "$55"],
      [12345, "0####", "12345"],
    ];
    for (const [start, format, expected] of fmtCases) {
      const seq = normalizeSequenceDraft({ enabled: true, start, format });
      expect(evaluateSequenceAt(seq, 0)).toBe(expected);
      expect(evaluateSequenceAt(seq, 0)).toBe(sequenceValue(toMonoSequence(seq), 0));
    }

    for (const badFormat of ["NO-HASH", "##########", "##-##"]) {
      const bad = normalizeSequenceDraft({ enabled: true, start: 1, format: badFormat });
      const res = evaluateSequencePreview(bad, 3);
      expect(res.ok).toBe(false);
      expect(res.error).toBeTruthy();
    }

    // Wrap-around limits: ascending, descending, alphabetic, and invalid bounds.
    const wrapUp = normalizeSequenceDraft({
      enabled: true,
      start: 1,
      step: 2,
      digits: 2,
      limit: "6",
    });
    expect(evaluateSequencePreview(wrapUp, 6).items.map((p) => p.value)).toEqual([
      "01",
      "03",
      "05",
      "01",
      "03",
      "05",
    ]);

    const wrapDown = normalizeSequenceDraft({
      enabled: true,
      start: 5,
      step: -2,
      digits: 1,
      limit: "1",
    });
    expect(evaluateSequencePreview(wrapDown, 5).items.map((p) => p.value)).toEqual([
      "5",
      "3",
      "1",
      "5",
      "3",
    ]);

    const wrapAlpha = normalizeSequenceDraft({
      enabled: true,
      mode: "alphabetic",
      alpha_start: "A",
      step: 1,
      limit: "C",
    });
    expect(evaluateSequencePreview(wrapAlpha, 5).items.map((p) => p.value)).toEqual([
      "A",
      "B",
      "C",
      "A",
      "B",
    ]);

    expect(
      evaluateSequencePreview(
        normalizeSequenceDraft({ enabled: true, start: 10, step: 1, limit: "5" }),
        3,
      ).ok,
    ).toBe(false);
    expect(
      evaluateSequencePreview(
        normalizeSequenceDraft({ enabled: true, start: 1, step: -1, limit: "5" }),
        3,
      ).ok,
    ).toBe(false);

    // Thousand separator & zero_fill toggle combinations.
    expect(
      evaluateSequenceAt(
        normalizeSequenceDraft({
          enabled: true,
          start: 1000,
          digits: 3,
          zero_fill: false,
          thousand_sep: true,
        }),
        0,
      ),
    ).toBe("1,000");
    expect(
      evaluateSequenceAt(
        normalizeSequenceDraft({ enabled: true, start: 7, digits: 4, zero_fill: false }),
        0,
      ),
    ).toBe("7");
    expect(
      evaluateSequenceAt(
        normalizeSequenceDraft({
          enabled: true,
          start: 1000,
          digits: 6,
          zero_fill: true,
          thousand_sep: true,
        }),
        0,
      ),
    ).toBe("001,000");
  });

  it("matches octal, hex, multi-segment combination, progress advance/reset and substring wrap", () => {
    const octal = normalizeSequenceDraft({
      enabled: true,
      mode: "octal",
      start_text: "06",
      step: 1,
      digits: 2,
      limit: "11",
    });
    expect(evaluateSequencePreview(octal, 6).items.map((p) => p.value)).toEqual([
      "06",
      "07",
      "10",
      "11",
      "06",
      "07",
    ]);
    expect(evaluateSequencePreview({ ...octal, start_text: "08" }, 3).ok).toBe(false);

    const hex = normalizeSequenceDraft({
      enabled: true,
      mode: "hex",
      start_text: "0E",
      step: 1,
      digits: 2,
      limit: "11",
    });
    expect(evaluateSequencePreview(hex, 6).items.map((p) => p.value)).toEqual([
      "0E",
      "0F",
      "10",
      "11",
      "0E",
      "0F",
    ]);
    const hexDown = normalizeSequenceDraft({
      enabled: true,
      mode: "hex",
      start_text: "10",
      step: -1,
      digits: 2,
      limit: "0E",
    });
    expect(evaluateSequencePreview(hexDown, 5).items.map((p) => p.value)).toEqual([
      "10",
      "0F",
      "0E",
      "10",
      "0F",
    ]);
    expect(evaluateSequencePreview({ ...hex, start_text: "0G" }, 3).ok).toBe(false);

    // 4-segment mixed combination with newline and per-segment repeat/limit.
    const multi = normalizeSequenceDraft({
      enabled: true,
      mode: "segments",
      segments: [
        { kind: "string", text: "R" },
        { kind: "alphabetic", alpha_start: "A", step: 1, repeat: 2, limit: "" },
        { kind: "newline" },
        {
          ...(createSequenceSegment("numeric") as Extract<
            ReturnType<typeof createSequenceSegment>,
            { kind: "numeric" }
          >),
          start: 1,
          step: 1,
          digits: 2,
          limit: "2",
        },
      ],
    });
    const expectedMulti = previewSequence(toMonoSequence(multi), 4).map((p) => p.value);
    expect(expectedMulti).toEqual(["RA\n01", "RA\n02", "RB\n01", "RB\n02"]);
    expect(evaluateSequencePreview(multi, 4).items.map((p) => p.value)).toEqual(expectedMulti);

    // reset_after_print=false advances continue_offset; reset restores to 0.
    const cont = normalizeSequenceDraft({
      enabled: true,
      start: 1,
      step: 1,
      digits: 3,
      reset_after_print: false,
    });
    const advanced = advanceSequenceDraft(cont, 3);
    expect(advanced.continue_offset).toBe(3);
    expect(evaluateSequencePreview(advanced, 2).items.map((p) => p.value)).toEqual(["004", "005"]);
    expect(evaluateSequenceAt(resetSequenceDraftProgress(advanced), 0)).toBe("001");
    expect(advanceSequenceDraft({ ...cont, reset_after_print: true }, 3).continue_offset).toBe(0);

    // Substring wrap & surrogate-pair Unicode codepoint offsets.
    const subWrap = normalizeSequenceDraft({
      enabled: true,
      mode: "substring",
      substring_template: "P-01-X",
      substring_start: 2,
      substring_length: 2,
      substring_kind: "numeric",
      step: 1,
      limit: "3",
    });
    expect(evaluateSequencePreview(subWrap, 5).items.map((p) => p.value)).toEqual([
      "P-01-X",
      "P-02-X",
      "P-03-X",
      "P-01-X",
      "P-02-X",
    ]);

    const emojiText = "🔧-005";
    const utf16Start = emojiText.indexOf("005");
    const cp = codepointSelectionFromUtf16(emojiText, utf16Start, utf16Start + 3);
    expect(cp).toEqual({ substring_start: 2, substring_length: 3 });
    expect(utf16RangeFromCodepoints(emojiText, 2, 3)).toMatchObject({
      start: utf16Start,
      end: utf16Start + 3,
      before: "🔧-",
      selected: "005",
      after: "",
    });
  });

  it("detects dataset field collisions while still keeping preview items inspectable", () => {
    const seq = normalizeSequenceDraft({ enabled: true, field: "编号", start: 1, digits: 3 });
    const res = evaluateSequencePreview(seq, 3, ["编号", "名称"]);
    expect(res.ok).toBe(false);
    expect(res.fieldCollision).toBe(true);
    expect(res.items.map((item) => item.value)).toEqual(["001", "002", "003"]);
  });
});

describe("barcode partial sequence helpers parity with web/editor-barcode-sequence.js", () => {
  it("finds valid digit spans, excludes placeholder digits, and builds exact partial-sequence plans", () => {
    expect(findBarcodeDigitSpans("{{编号01}}-2026-009")).toEqual([
      { digits: "2026", start: 9, end: 13 },
      { digits: "009", start: 14, end: 17 },
    ]);
    expect(findBarcodeDigitSpans("9".repeat(129))).toEqual([]);
    expect(findBarcodeDigitSpans("9".repeat(128))).toHaveLength(1);

    // Plain ASCII barcode with carry-over.
    const baseSeq = normalizeSequenceDraft(null);
    const plain = buildBarcodePartialSequencePlan({
      text: "SN-0099-A",
      selectionStart: 3,
      selectionEnd: 7,
      currentSequence: baseSeq,
      previewCount: 3,
    });
    expect(plain.ok).toBe(true);
    expect(plain.field).toBe("打印序号");
    expect(plain.boundText).toBe("{{打印序号}}");
    expect(plain.preview).toEqual(["SN-0099-A", "SN-0100-A", "SN-0101-A"]);
    expect(plain.partialSequence).toEqual({
      enabled: true,
      start: 3,
      length: 4,
      field: "打印序号",
    });

    // Unicode surrogate pair prefix.
    const uText = "🔧-005";
    const uStart = uText.indexOf("005");
    const uPlan = buildBarcodePartialSequencePlan({
      text: uText,
      selectionStart: uStart,
      selectionEnd: uStart + 3,
      currentSequence: baseSeq,
      previewCount: 3,
    });
    expect(uPlan.ok).toBe(true);
    expect(uPlan.sequence?.substring_start).toBe(2);
    expect(uPlan.partialSequence?.start).toBe(2);
    expect(uPlan.preview).toEqual(["🔧-005", "🔧-006", "🔧-007"]);

    // Existing placeholder preserved + dataset column collision avoided.
    const mixedText = "{{批次}}-001";
    const mStart = mixedText.indexOf("001");
    const mPlan = buildBarcodePartialSequencePlan({
      text: mixedText,
      selectionStart: mStart,
      selectionEnd: mStart + 3,
      currentSequence: baseSeq,
      existingFields: ["批次", "打印序号"],
      step: 2,
      repeat: 2,
      previewCount: 4,
    });
    expect(mPlan.ok).toBe(true);
    expect(mPlan.field).toBe("打印序号1");
    expect(mPlan.boundText).toBe("{{批次}}-{{打印序号1}}");
    expect(mPlan.preview).toEqual(["{{批次}}-001", "{{批次}}-001", "{{批次}}-003", "{{批次}}-003"]);
    expect(
      [0, 1, 2].map((i) =>
        bindText(
          mPlan.boundText ?? "",
          { 批次: "B26" },
          mPlan.sequence ? toMonoSequence(mPlan.sequence) : null,
          i,
        ),
      ),
    ).toEqual(["B26-001", "B26-001", "B26-003"]);

    expect(suggestSequenceFieldName(baseSeq, ["打印序号", "打印序号1"])).toBe("打印序号2");

    if (plain.sequence && plain.boundText) {
      expect(getBarcodeSequenceSummary(plain.boundText, plain.sequence)).toContain(
        "SN-0099-A → SN-0100-A → SN-0101-A",
      );
    }

    // Invalid selection inside placeholder fails with reason from inspectBarcodeNumberSelection.
    const invalid = buildBarcodePartialSequencePlan({
      text: "{{编号01}}-009",
      selectionStart: 4,
      selectionEnd: 6,
      currentSequence: baseSeq,
    });
    expect(invalid.ok).toBe(false);
    expect(invalid.error).toBeTruthy();
  });

  it("resolves standalone objects and table cells for both barcode and datetime targets", () => {
    const store = createUnifiedEditorStore(createDefaultUnifiedDocument());
    const bc = createUnifiedObject("barcode", store.getState().document, {
      id: "bc_main",
      name: "主条码",
      content: "ASSET-0001",
    });
    const dt = createUnifiedObject("datetime", store.getState().document, {
      id: "dt_main",
      name: "生产日期",
    });
    store.getState().addObject(bc);
    store.getState().addObject(dt);
    const tblRes = store.getState().addTable({ rows: 1, columns: 2 });
    expect(tblRes.ok).toBe(true);
    if (!tblRes.ok) return;
    const tableId = tblRes.value.id;
    store.getState().updateTableCell(
      tableId,
      { row: 0, col: 0 },
      {
        kind: "barcode",
        text: "CELL-001",
        barcode: {
          symbology: "CODE_128",
          size_mode: "px",
          scale: 2,
          bar_height: 30,
          include_text: true,
          options: {},
        },
      },
    );
    store.getState().updateTableCell(
      tableId,
      { row: 0, col: 1 },
      {
        kind: "datetime",
        datetime: {
          dt_format: "YYYY-MM-DD",
          dt_update_mode: "at_print",
          dt_fixed_value: "",
          dt_offset: { years: 0, months: 0, weeks: 0, days: 30, hours: 0, minutes: 0 },
          dt_offset_field: "",
          dt_offset_field_unit: "days",
          dt_offset_field_sign: 1,
          dt_half_width: true,
        },
      },
    );

    const fmt = (name: string, r: number, c: number) => `${name} (${r},${c})`;
    const doc = store.getState().document;
    const barcodes = resolveBarcodeTargets(doc, fmt, "表格");
    expect(barcodes.map((b) => [b.id, b.kind, b.content])).toEqual([
      ["bc_main", "object", "ASSET-0001"],
      [`${tableId}:0:0`, "table_cell", "CELL-001"],
    ]);

    const datetimes = resolveDateTimeTargets(doc, fmt, "表格");
    expect(datetimes.map((d) => [d.id, d.kind, d.fields.dt_offset.days])).toEqual([
      ["dt_main", "object", 0],
      [`${tableId}:0:1`, "table_cell", 30],
    ]);
  });
});
