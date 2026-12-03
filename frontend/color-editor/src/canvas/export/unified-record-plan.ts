/**
 * Single canonical single-record plan & resolve-once object freezer shared across single-page
 * PNG export, selected-only PNG export, single-page renderers, and preview/batch fallback paths
 * (Principles 3 & 4 — Blocker 4 & Blocker 5).
 */
import type {
  SequenceSpec,
  UnifiedDocument,
  UnifiedObject,
  UnifiedTextObject,
} from "../../model/index.ts";
import { editorDatetime, type MonoObject, type PrintPlan } from "../../shared-mono/index.ts";
import { resolveUnifiedObjectBoundText } from "../../store/index.ts";
import type { UnifiedPageDataContext } from "./types.ts";

export interface SingleRecordPlanInput {
  readonly row?: Record<string, string>;
  readonly index?: number;
  readonly sequence?: SequenceSpec | null;
  readonly now?: Date;
  readonly sourceIndex?: number;
  readonly displayRowNumber?: number;
}

export interface NormalizedSingleRecordContext {
  readonly row: Record<string, string>;
  readonly index: number;
  readonly sequence: SequenceSpec;
  readonly now: Date;
}

export interface SingleRecordPlanResult {
  readonly plan: PrintPlan;
  readonly dataContext: NormalizedSingleRecordContext;
}

/**
 * Constructs a canonical 1-page `PrintPlan` + normalized data context bound to an explicit
 * `(row, index, sequence, now)` tuple. Never drops `row` or resets `index` to `0`, even when
 * `sequence.enabled === true`.
 */
export function buildSingleRecordPrintPlan(
  doc: UnifiedDocument,
  input: SingleRecordPlanInput | UnifiedPageDataContext = {},
): SingleRecordPlanResult {
  const sequence: SequenceSpec =
    input.sequence !== undefined && input.sequence !== null ? input.sequence : doc.sequence;
  const row: Record<string, string> = input.row ?? {};
  const rawIndex = input.index;
  const index =
    typeof rawIndex === "number" && Number.isInteger(rawIndex) && rawIndex >= 0 ? rawIndex : 0;
  const rawSourceIndex = "sourceIndex" in input ? input.sourceIndex : undefined;
  const sourceIndex =
    typeof rawSourceIndex === "number" && Number.isInteger(rawSourceIndex) ? rawSourceIndex : -1;
  const rawDisplayRow = "displayRowNumber" in input ? input.displayRowNumber : undefined;
  const displayRowNumber =
    typeof rawDisplayRow === "number" && Number.isInteger(rawDisplayRow) && rawDisplayRow >= 1
      ? rawDisplayRow
      : index + 1;
  const now =
    input.now instanceof Date && !Number.isNaN(input.now.getTime()) ? input.now : new Date();

  const plan: PrintPlan = {
    usesCopiesColumn: false,
    copiesColumn: "",
    uniformCopies: 1,
    recordCount: 1,
    uniqueEntries: [
      {
        uniqueIndex: 0,
        row,
        sourceIndex,
        displayRowNumber,
        serialIndex: index,
        copies: 1,
      },
    ],
    sourceSlots: [
      {
        uniqueIndex: 0,
        row,
        sourceIndex,
        displayRowNumber,
        serialIndex: index,
        copyNumber: 1,
        totalRecordCopies: 1,
      },
    ],
    totalSourcePages: 1,
    totalOutputPages: 1,
    serialStepsConsumed: sequence.enabled ? 1 : 0,
    resetAfterPrint: sequence.reset_after_print !== false,
    resetPerRecord: Boolean(sequence.reset_per_record),
  };

  return {
    plan,
    dataContext: { row, index, sequence, now },
  };
}

/**
 * Evaluates a single dynamic object ONCE against `dataContext` and returns an immutable static
 * copy for cropped selection export:
 * - `datetime` -> converted into a static `UnifiedTextObject` holding the formatted display text
 *   (never written back into `dt_fixed_value`, preventing double offsets and invalid-date errors);
 * - `text` -> resolved content with `auto_fit: false` and cleared `link_id`;
 * - `barcode` -> resolved content with cleared `partial_sequence` and `link_id`.
 */
export function freezeObjectForSingleRecord(
  obj: UnifiedObject,
  dataContext: NormalizedSingleRecordContext,
  options: { readonly strict?: boolean } = {},
): UnifiedObject {
  const frozen = structuredClone(obj);
  const { row, sequence, index, now } = dataContext;

  if (frozen.type === "text") {
    frozen.auto_fit = false;
    delete frozen.auto_fit_anchor;
    frozen.link_id = null;
    frozen.content = resolveUnifiedObjectBoundText(frozen, { row, sequence, index });
    frozen.content_literal = true;
    return frozen;
  }

  if (frozen.type === "datetime") {
    const resolved = editorDatetime.resolveDateTimeText(frozen as unknown as Partial<MonoObject>, {
      now,
      row,
      strict: Boolean(options.strict),
    });
    const {
      dt_format: _dtFormat,
      dt_update_mode: _dtUpdateMode,
      dt_fixed_value: _dtFixedValue,
      dt_offset: _dtOffset,
      dt_offset_field: _dtOffsetField,
      dt_offset_field_unit: _dtOffsetFieldUnit,
      dt_offset_field_sign: _dtOffsetFieldSign,
      dt_half_width: _dtHalfWidth,
      ...textCommon
    } = frozen;
    const staticText: UnifiedTextObject = {
      ...textCommon,
      type: "text",
      content: resolved.text || frozen.dt_format,
      content_literal: true,
      auto_fit: false,
      link_id: null,
    };
    delete staticText.auto_fit_anchor;
    return staticText;
  }

  if (frozen.type === "barcode") {
    frozen.content = resolveUnifiedObjectBoundText(frozen, { row, sequence, index });
    frozen.content_literal = true;
    frozen.partial_sequence = null;
    frozen.link_id = null;
    return frozen;
  }

  return frozen;
}
