import type {
  MonoDataView,
  MonoDataViewRow,
  OutputPlanLimits,
  OutputRangeOptions,
  PrintPlan,
  RangeModeId,
  ResolvedPlanPage,
  ResumeJobSettings,
  ResumePlanResult,
  ResumeRangeInput,
} from "../types/data.ts";
import type { MonoDocument, MonoSequence } from "../types/document.ts";
import type { LabeledItem } from "../types/layout.ts";

export declare const RANGE_MODES: readonly LabeledItem<RangeModeId>[];

/** Parses a per-record copies value; throws an Error when non-integer or out of range. */
export declare function parseRecordCopies(
  raw: unknown,
  options: { rowLabel: string; columnName: string; maxCopies?: number },
): number;

/** Selects dataset records matching `options`; throws an Error on invalid range parameters. */
export declare function selectDatasetRecords(
  dataView: MonoDataView | null | undefined,
  options?: OutputRangeOptions,
): Array<MonoDataViewRow & { viewIndex: number; displayRowNumber: number }>;

/** Resolves the canonical serial cursor index for a selected record in the active view. */
export declare function resolveRecordSerialIndex(
  record: { readonly viewIndex?: number } | null | undefined,
  serialOffset?: number,
  options?: {
    readonly perRecordSerialCount?: number;
    readonly resetPerRecord?: boolean;
  },
): number;

/** Builds a print plan from dataset/sequence/options; throws an Error when inputs violate limits or are empty. */
export declare function buildPrintPlan(options?: {
  hasDataset?: boolean;
  dataView?: MonoDataView | null;
  sequence?: MonoSequence | null;
  options?: OutputRangeOptions;
  limits?: OutputPlanLimits;
}): PrintPlan;

export declare function resolvePlanTexts(
  doc: MonoDocument,
  plan: PrintPlan,
  sequence?: MonoSequence | null,
  options?: { now?: Date },
): ResolvedPlanPage[];

export declare function nextSequenceAfterPrint(
  sequence: MonoSequence | null | undefined,
  plan: PrintPlan | null | undefined,
): MonoSequence | null | undefined;

export declare function expandOutputOrder(
  sourcePages: number,
  copies?: number,
  options?: { reverse_order?: boolean; collate?: boolean },
): number[];

export declare function continuationCutFirstGroup(
  jobSettings: Partial<ResumeJobSettings> | null | undefined,
  startPage: number,
): number | null;

export declare function planResumeFromPhysicalRange(options?: {
  fromDraft?: boolean;
  hasDataset?: boolean;
  dataView?: MonoDataView | null;
  sequence?: MonoSequence | null;
  draftOptions?: OutputRangeOptions;
  resume?: ResumeRangeInput;
  limits?: OutputPlanLimits;
}): ResumePlanResult;
