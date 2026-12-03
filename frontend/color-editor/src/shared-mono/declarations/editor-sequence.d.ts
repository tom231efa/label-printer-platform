import type {
  MonoSequence,
  MonoSequenceSegment,
  MonoSequenceSegmentKind,
} from "../types/document.ts";

export declare const MAX_EXPAND_SEQUENCE_COUNT: number;

/** Validates a sequence definition; throws an Error when invalid. */
export declare function validateSequence(sequence: Partial<MonoSequence> | null | undefined): void;
export declare function defaultSegment(kind?: MonoSequenceSegmentKind): MonoSequenceSegment;
export declare function sequenceDefaults(): MonoSequence;
/** Evaluates the sequence value at `index`; throws an Error if `sequence` is invalid or overflows limits. */
export declare function sequenceValue(sequence: MonoSequence, index?: number): string;
/** Expands `count` sequence values starting at `startIndex`; throws an Error when `count` or `sequence` is invalid. */
export declare function expandSequence(
  sequence: MonoSequence,
  count: number,
  startIndex?: number,
): string[];
export declare function previewSequence(
  sequence: MonoSequence,
  count?: number,
  startIndex?: number,
): Array<{
  index: number;
  segment: number;
  repeat_position: number;
  repeat: number;
  value: string;
}>;
export declare function advanceSequence(
  sequence: MonoSequence,
  consumedCount: number,
): MonoSequence;
export declare function resetSequenceProgress(sequence: MonoSequence): MonoSequence;
/** Computes substring start/length in code points from UTF-16 offsets; throws an Error on empty/invalid selection. */
export declare function selectionFromOffsets(
  text: string,
  start: number,
  end: number,
): { substring_start: number; substring_length: number };
