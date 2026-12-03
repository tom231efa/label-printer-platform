import {
  createDefaultDateTimeOffset,
  isEffectivelyLocked,
  type SequenceSegmentSpec,
  type SequenceSpec,
  UNIFIED_SEQUENCE_MODES,
  UNIFIED_SEQUENCE_SUBSTRING_KINDS,
  type UnifiedDocument,
  type UnifiedSequenceMode,
  type UnifiedSequenceRadix,
  type UnifiedSequenceSegmentKind,
  type UnifiedSequenceSubstringKind,
} from "../../model/index.ts";
import {
  applyBarcodePartialSequence,
  barcodeSequencePreviewSummary,
  inspectBarcodeNumberSelection,
  pickSequenceFieldName,
} from "../../shared-mono/editor-barcode-sequence.ts";
import {
  advanceSequence,
  defaultSegment,
  expandSequence,
  previewSequence,
  resetSequenceProgress,
  selectionFromOffsets,
  sequenceDefaults,
  sequenceValue,
  validateSequence,
} from "../../shared-mono/editor-sequence.ts";
import type { MonoSequence } from "../../shared-mono/index.ts";
import type { UnifiedEditorStoreApi } from "../../store/index.ts";
import type {
  BarcodeDigitSpan,
  BarcodePartialSequencePlan,
  BarcodeTargetOption,
  DateTimeTargetOption,
  SequencePreviewOutcome,
} from "./sequence-types.ts";

export const MAX_SEQUENCE_SEGMENTS = 4;
export const DEFAULT_PREVIEW_COUNT = 6;

const MIN_START = -999_999_999;
const MAX_START = 999_999_999;
const MIN_STEP = -999_999;
const MAX_STEP = 999_999;
const MAX_REPEAT = 10_000;
const MAX_DIGITS = 16;

function clampSafeInt(value: unknown, fallback: number, min: number, max: number): number {
  const num = typeof value === "number" ? value : Number(value);
  if (!Number.isFinite(num)) return fallback;
  return Math.max(min, Math.min(max, Math.trunc(num)));
}

function asRadix(value: unknown, fallback: UnifiedSequenceRadix = 10): UnifiedSequenceRadix {
  const num = Number(value);
  return num === 8 || num === 10 || num === 16 ? num : fallback;
}

/** Narrow adapter bridging v3 `SequenceSpec` to `shared-mono` `MonoSequence` without mutating rules. */
export function toMonoSequence(seq: SequenceSpec): MonoSequence {
  return seq as unknown as MonoSequence;
}

/** Creates a fresh default segment directly from `shared-mono/editor-sequence.ts`. */
export function createSequenceSegment(
  kind: UnifiedSequenceSegmentKind = "numeric",
): SequenceSegmentSpec {
  const raw = defaultSegment(kind) as Record<string, unknown>;
  return normalizeSegment(raw, true);
}

/**
 * Normalizes a segment into strict v3 `SequenceSegmentSpec`.
 * When `useCreatorDefaults` is `false` (loading an existing/legacy segment), omitted `digits`
 * resolves to `0` (no zero-padding) to match `web/editor-sequence.js:237` (`numericSegmentValue`).
 */
export function normalizeSegment(
  raw: Record<string, unknown>,
  useCreatorDefaults = false,
): SequenceSegmentSpec {
  const kind = raw.kind;
  if (kind === "string") {
    return { kind: "string", text: typeof raw.text === "string" ? raw.text.slice(0, 255) : "" };
  }
  if (kind === "newline") {
    return { kind: "newline" };
  }
  if (kind === "alphabetic") {
    return {
      kind: "alphabetic",
      alpha_start: typeof raw.alpha_start === "string" ? raw.alpha_start.slice(0, 32) : "A",
      step: clampSafeInt(raw.step, 1, MIN_STEP, MAX_STEP),
      repeat: clampSafeInt(raw.repeat, 1, 1, MAX_REPEAT),
      limit: typeof raw.limit === "string" ? raw.limit.slice(0, 32) : "",
    };
  }
  const radix = asRadix(raw.radix, 10);
  const start = clampSafeInt(raw.start, 1, MIN_START, MAX_START);
  const fallbackDigits = useCreatorDefaults ? 3 : 0;
  return {
    kind: "numeric",
    radix,
    start,
    start_text: typeof raw.start_text === "string" ? raw.start_text.slice(0, 18) : String(start),
    step: clampSafeInt(raw.step, 1, MIN_STEP, MAX_STEP),
    repeat: clampSafeInt(raw.repeat, 1, 1, MAX_REPEAT),
    digits:
      raw.digits === undefined || raw.digits === null
        ? fallbackDigits
        : clampSafeInt(raw.digits, fallbackDigits, 0, MAX_DIGITS),
    zero_fill: raw.zero_fill !== false,
    thousand_sep: raw.thousand_sep === true,
    limit: typeof raw.limit === "string" ? raw.limit.slice(0, 32) : "",
    format: typeof raw.format === "string" ? raw.format.slice(0, 255) : "",
  };
}

/**
 * Normalizes an arbitrary sequence object (or null/undefined) into a valid v3 `SequenceSpec`,
 * delegating defaults to `sequenceDefaults()` from `shared-mono/editor-sequence.ts` and preserving
 * `web/editor-sequence.js:237` omitted-`digits` semantics (`0` when explicitly provided object omits `digits`).
 */
export function normalizeSequenceDraft(
  raw: Partial<SequenceSpec> | MonoSequence | null | undefined,
): SequenceSpec {
  const base = sequenceDefaults() as Record<string, unknown>;
  if (!raw || typeof raw !== "object") {
    return normalizeSequenceFromRecord(base, true);
  }
  return normalizeSequenceFromRecord(raw as Record<string, unknown>, false, base);
}

function normalizeSequenceFromRecord(
  src: Record<string, unknown>,
  isFreshDefault: boolean,
  base: Record<string, unknown> = src,
): SequenceSpec {
  const modeRaw = src.mode ?? base.mode;
  const mode: UnifiedSequenceMode = UNIFIED_SEQUENCE_MODES.includes(modeRaw as UnifiedSequenceMode)
    ? (modeRaw as UnifiedSequenceMode)
    : "numeric";
  const radix: UnifiedSequenceRadix =
    mode === "octal" ? 8 : mode === "hex" ? 16 : asRadix(src.radix ?? base.radix, 10);
  const start = clampSafeInt(src.start ?? base.start, 1, MIN_START, MAX_START);
  const defaultDigits = isFreshDefault ? 3 : 0;
  const digits =
    src.digits === undefined || src.digits === null
      ? defaultDigits
      : clampSafeInt(src.digits, defaultDigits, 0, MAX_DIGITS);
  const subKindRaw = src.substring_kind ?? base.substring_kind;
  const substring_kind: UnifiedSequenceSubstringKind = UNIFIED_SEQUENCE_SUBSTRING_KINDS.includes(
    subKindRaw as UnifiedSequenceSubstringKind,
  )
    ? (subKindRaw as UnifiedSequenceSubstringKind)
    : "numeric";

  const rawSegments = Array.isArray(src.segments) ? src.segments : (base.segments as unknown[]);
  const segments: SequenceSegmentSpec[] = [];
  if (Array.isArray(rawSegments)) {
    for (const item of rawSegments.slice(0, MAX_SEQUENCE_SEGMENTS)) {
      if (item && typeof item === "object") {
        segments.push(normalizeSegment(item as Record<string, unknown>, isFreshDefault));
      }
    }
  }
  if (segments.length === 0) {
    segments.push({ kind: "string", text: "A-" }, createSequenceSegment("numeric"));
  }

  return {
    enabled: Boolean(src.enabled ?? base.enabled),
    field:
      typeof src.field === "string"
        ? src.field.slice(0, 50)
        : String(base.field ?? "打印序号").slice(0, 50),
    mode,
    radix,
    start,
    start_text:
      typeof src.start_text === "string" ? src.start_text.slice(0, 18) : String(start).slice(0, 18),
    step: clampSafeInt(src.step ?? base.step, 1, MIN_STEP, MAX_STEP),
    digits,
    zero_fill: src.zero_fill !== false,
    thousand_sep: src.thousand_sep === true,
    limit: typeof src.limit === "string" ? src.limit.slice(0, 32) : "",
    format: typeof src.format === "string" ? src.format.slice(0, 255) : "",
    prefix: typeof src.prefix === "string" ? src.prefix.slice(0, 500) : "",
    suffix: typeof src.suffix === "string" ? src.suffix.slice(0, 500) : "",
    repeat: clampSafeInt(src.repeat ?? base.repeat, 1, 1, MAX_REPEAT),
    alpha_start:
      typeof src.alpha_start === "string"
        ? src.alpha_start.slice(0, 32)
        : String(base.alpha_start ?? "A").slice(0, 32),
    substring_template:
      typeof src.substring_template === "string"
        ? src.substring_template.slice(0, 500)
        : String(base.substring_template ?? "设备-001-A").slice(0, 500),
    substring_start: clampSafeInt(src.substring_start ?? base.substring_start, 0, 0, 500),
    substring_length: clampSafeInt(src.substring_length ?? base.substring_length, 1, 1, 500),
    substring_kind,
    segments,
    continue_offset: clampSafeInt(
      src.continue_offset ?? base.continue_offset,
      0,
      0,
      Number.MAX_SAFE_INTEGER,
    ),
    reset_after_print: src.reset_after_print !== false,
    reset_per_record: src.reset_per_record === true,
  };
}

/** Evaluates live preview via `shared-mono/editor-sequence.ts` (`validateSequence` + `previewSequence`). */
export function evaluateSequencePreview(
  seq: SequenceSpec,
  count: number = DEFAULT_PREVIEW_COUNT,
  existingFields: readonly string[] = [],
  startIndex = 0,
): SequencePreviewOutcome {
  const fieldName = seq.field.trim();
  const fieldCollision =
    fieldName.length > 0 && existingFields.some((item) => item.trim() === fieldName);
  try {
    const mono = toMonoSequence(seq);
    validateSequence(mono);
    const items = previewSequence(mono, count, startIndex);
    return {
      ok: !fieldCollision,
      items,
      error: null,
      fieldCollision,
    };
  } catch (err: unknown) {
    return {
      ok: false,
      items: [],
      error: err instanceof Error ? err.message : String(err),
      fieldCollision,
    };
  }
}

/** Resets sequence `continue_offset` using `resetSequenceProgress` from `shared-mono/editor-sequence.ts`. */
export function resetSequenceDraftProgress(seq: SequenceSpec): SequenceSpec {
  return normalizeSequenceDraft(resetSequenceProgress(toMonoSequence(seq)));
}

/** Advances sequence progress using `advanceSequence` from `shared-mono/editor-sequence.ts`. */
export function advanceSequenceDraft(seq: SequenceSpec, consumedCount: number): SequenceSpec {
  return normalizeSequenceDraft(advanceSequence(toMonoSequence(seq), consumedCount));
}

/** Expands sequence values directly via `shared-mono/editor-sequence.ts::expandSequence`. */
export function expandSequenceValues(
  seq: SequenceSpec,
  count: number,
  startIndex = 0,
): readonly string[] {
  return expandSequence(toMonoSequence(seq), count, startIndex);
}

/** Evaluates a single sequence value directly via `shared-mono/editor-sequence.ts::sequenceValue`. */
export function evaluateSequenceAt(seq: SequenceSpec, index = 0): string {
  return sequenceValue(toMonoSequence(seq), index);
}

/** Maps a Unicode codepoint slice (`substring_start`, `substring_length`) to UTF-16 offsets for UI display. */
export function utf16RangeFromCodepoints(
  text: string,
  cpStart: number,
  cpLength: number,
): { start: number; end: number; before: string; selected: string; after: string } {
  const chars = [...text];
  const safeStart = Math.max(0, Math.min(chars.length, Math.trunc(cpStart)));
  const safeEnd = Math.max(
    safeStart,
    Math.min(chars.length, safeStart + Math.max(0, Math.trunc(cpLength))),
  );
  const before = chars.slice(0, safeStart).join("");
  const selected = chars.slice(safeStart, safeEnd).join("");
  const after = chars.slice(safeEnd).join("");
  return {
    start: before.length,
    end: before.length + selected.length,
    before,
    selected,
    after,
  };
}

/** Converts UTF-16 selection offsets to codepoint indices via `shared-mono/editor-sequence.ts::selectionFromOffsets`. */
export function codepointSelectionFromUtf16(
  text: string,
  utf16Start: number,
  utf16End: number,
): { substring_start: number; substring_length: number } {
  return selectionFromOffsets(text, utf16Start, utf16End);
}

/**
 * Finds all valid contiguous ASCII digit spans inside `text` that satisfy
 * `inspectBarcodeNumberSelection` from `shared-mono/editor-barcode-sequence.ts`.
 */
export function findBarcodeDigitSpans(text: string): BarcodeDigitSpan[] {
  const spans: BarcodeDigitSpan[] = [];
  const digitRe = /\d+/g;
  for (const match of text.matchAll(digitRe)) {
    const start = match.index ?? 0;
    const end = start + match[0].length;
    const check = inspectBarcodeNumberSelection(text, start, end);
    if (
      check.valid &&
      check.digits !== undefined &&
      check.start !== undefined &&
      check.end !== undefined
    ) {
      spans.push({ digits: check.digits, start: check.start, end: check.end });
    }
  }
  return spans;
}

export interface BuildBarcodePartialOptions {
  readonly text: string;
  readonly selectionStart: number;
  readonly selectionEnd: number;
  readonly currentSequence: SequenceSpec;
  readonly existingFields?: readonly string[];
  readonly preferredField?: string;
  readonly step?: number;
  readonly repeat?: number;
  readonly limit?: string;
  readonly thousandSep?: boolean;
  readonly resetAfterPrint?: boolean;
  readonly resetPerRecord?: boolean;
  readonly previewCount?: number;
}

/**
 * Builds and previews a barcode partial sequence plan strictly via
 * `applyBarcodePartialSequence`, `validateSequence`, and `previewSequence` from `shared-mono`.
 */
export function buildBarcodePartialSequencePlan(
  options: BuildBarcodePartialOptions,
): BarcodePartialSequencePlan {
  const {
    text,
    selectionStart,
    selectionEnd,
    currentSequence,
    existingFields = [],
    preferredField,
    step,
    repeat,
    limit,
    thousandSep,
    resetAfterPrint,
    resetPerRecord,
    previewCount = DEFAULT_PREVIEW_COUNT,
  } = options;

  const check = inspectBarcodeNumberSelection(text, selectionStart, selectionEnd);
  if (!check.valid) {
    return {
      ok: false,
      preview: [],
      error: check.reason ?? "",
    };
  }

  try {
    const seedSeq: MonoSequence = toMonoSequence({
      ...currentSequence,
      ...(preferredField !== undefined ? { field: preferredField } : {}),
    });
    const applied = applyBarcodePartialSequence({
      text,
      selectionStart,
      selectionEnd,
      currentSequence: seedSeq,
      existingFields: [...existingFields],
    });
    const merged: SequenceSpec = normalizeSequenceDraft({
      ...(applied.sequence as unknown as SequenceSpec),
      ...(step !== undefined ? { step } : {}),
      ...(repeat !== undefined ? { repeat } : {}),
      ...(limit !== undefined ? { limit } : {}),
      ...(thousandSep !== undefined ? { thousand_sep: thousandSep } : {}),
      ...(resetAfterPrint !== undefined ? { reset_after_print: resetAfterPrint } : {}),
      ...(resetPerRecord !== undefined ? { reset_per_record: resetPerRecord } : {}),
    });
    const monoMerged = toMonoSequence(merged);
    validateSequence(monoMerged);
    const items = previewSequence(monoMerged, previewCount, 0);
    const token = `{{${applied.field}}}`;
    const preview = items.map((item) => applied.boundText.replaceAll(token, item.value));
    const cp = selectionFromOffsets(text, selectionStart, selectionEnd);
    return {
      ok: true,
      sequence: merged,
      boundText: applied.boundText,
      field: applied.field,
      selectedDigits: applied.selectedDigits,
      partialSequence: {
        enabled: true,
        start: Math.min(1000, cp.substring_start),
        length: Math.max(1, Math.min(1000, cp.substring_length)),
        field: applied.field,
      },
      preview,
      error: null,
    };
  } catch (err: unknown) {
    return {
      ok: false,
      preview: [],
      error: err instanceof Error ? err.message : String(err),
    };
  }
}

/** Delegates barcode sequence preview summary directly to `shared-mono/editor-barcode-sequence.ts`. */
export function getBarcodeSequenceSummary(text: string, sequence: SequenceSpec): string {
  return barcodeSequencePreviewSummary(text, toMonoSequence(sequence));
}

/** Picks a non-colliding field name directly via `shared-mono/editor-barcode-sequence.ts`. */
export function suggestSequenceFieldName(
  currentSequence: SequenceSpec | null | undefined,
  existingFields: readonly string[] = [],
): string {
  return pickSequenceFieldName(currentSequence ? toMonoSequence(currentSequence) : null, [
    ...existingFields,
  ]);
}

/** Collects standalone barcode objects and barcode table cells from a `UnifiedDocument`. */
export function resolveBarcodeTargets(
  doc: UnifiedDocument,
  formatTableCellLabel: (tableName: string, row: number, col: number) => string,
  defaultTableName: string,
): BarcodeTargetOption[] {
  const out: BarcodeTargetOption[] = [];
  for (const obj of doc.objects) {
    if (obj.type !== "barcode" || obj.table_group) continue;
    out.push({
      id: obj.id,
      kind: "object",
      label: obj.name || obj.id,
      symbology: obj.symbology,
      content: obj.content,
      locked: isEffectivelyLocked(doc, obj),
      editLocked: Boolean(obj.edit_locked),
      partialSequence: obj.partial_sequence ?? null,
    });
  }
  for (const table of doc.table_groups) {
    const tableLocked = doc.objects.some(
      (o) => o.table_group === table.id && isEffectivelyLocked(doc, o),
    );
    const tableName = table.name || defaultTableName;
    for (const cell of table.cells) {
      if (cell.kind !== "barcode") continue;
      out.push({
        id: `${table.id}:${String(cell.row)}:${String(cell.col)}`,
        kind: "table_cell",
        label: formatTableCellLabel(tableName, cell.row + 1, cell.col + 1),
        symbology: cell.barcode?.symbology ?? "CODE_128",
        content: cell.text,
        locked: tableLocked,
        editLocked: false,
        partialSequence: null,
        tableId: table.id,
        cellRef: { row: cell.row, col: cell.col },
      });
    }
  }
  return out;
}

/** Collects standalone datetime objects and datetime table cells from a `UnifiedDocument`. */
export function resolveDateTimeTargets(
  doc: UnifiedDocument,
  formatTableCellLabel: (tableName: string, row: number, col: number) => string,
  defaultTableName: string,
): DateTimeTargetOption[] {
  const out: DateTimeTargetOption[] = [];
  for (const obj of doc.objects) {
    if (obj.type !== "datetime" || obj.table_group) continue;
    out.push({
      id: obj.id,
      kind: "object",
      label: obj.name || obj.id,
      fields: {
        dt_format: obj.dt_format,
        dt_update_mode: obj.dt_update_mode,
        dt_fixed_value: obj.dt_fixed_value,
        dt_offset: { ...createDefaultDateTimeOffset(), ...obj.dt_offset },
        dt_offset_field: obj.dt_offset_field,
        dt_offset_field_unit: obj.dt_offset_field_unit,
        dt_offset_field_sign: obj.dt_offset_field_sign,
        dt_half_width: obj.dt_half_width,
      },
      locked: isEffectivelyLocked(doc, obj),
      editLocked: Boolean(obj.edit_locked),
    });
  }
  for (const table of doc.table_groups) {
    const tableLocked = doc.objects.some(
      (o) => o.table_group === table.id && isEffectivelyLocked(doc, o),
    );
    const tableName = table.name || defaultTableName;
    for (const cell of table.cells) {
      if (cell.kind !== "datetime") continue;
      const dt = cell.datetime;
      out.push({
        id: `${table.id}:${String(cell.row)}:${String(cell.col)}`,
        kind: "table_cell",
        label: formatTableCellLabel(tableName, cell.row + 1, cell.col + 1),
        fields: {
          dt_format: dt?.dt_format || "YYYY-MM-DD",
          dt_update_mode: dt?.dt_update_mode ?? "at_print",
          dt_fixed_value: dt?.dt_fixed_value ?? "",
          dt_offset: { ...createDefaultDateTimeOffset(), ...(dt?.dt_offset ?? {}) },
          dt_offset_field: dt?.dt_offset_field ?? "",
          dt_offset_field_unit: dt?.dt_offset_field_unit ?? "days",
          dt_offset_field_sign: dt?.dt_offset_field_sign === -1 ? -1 : 1,
          dt_half_width: dt?.dt_half_width !== false,
        },
        locked: tableLocked,
        editLocked: false,
        tableId: table.id,
        cellRef: { row: cell.row, col: cell.col },
      });
    }
  }
  return out;
}

/** Inserts `{{field}}` into the single selected text/barcode object, or creates a new text object. */
export function insertSequenceFieldIntoStore(
  store: UnifiedEditorStoreApi,
  fieldName: string,
): boolean {
  const clean = fieldName.trim();
  if (!clean) return false;
  const token = `{{${clean}}}`;
  const state = store.getState();
  const selected =
    state.selectedIds.length === 1
      ? state.document.objects.find((o) => o.id === state.selectedIds[0])
      : undefined;
  if (
    selected &&
    (selected.type === "text" || selected.type === "barcode") &&
    !isEffectivelyLocked(state.document, selected) &&
    !selected.edit_locked
  ) {
    return state.updateObject(selected.id, { content: `${selected.content}${token}` }).ok;
  }
  return state.createAndAddObject("text", { content: token }, { select: true }).ok;
}
