import type { BarcodeSelectionInfo, BarcodeSequenceApplyResult } from "../types/data.ts";
import type { MonoSequence } from "../types/document.ts";

export declare function inspectBarcodeNumberSelection(
  text: string,
  selectionStart: number,
  selectionEnd: number,
): BarcodeSelectionInfo;

export declare function pickSequenceFieldName(
  currentSequence?: MonoSequence | null,
  existingFields?: string[],
): string;

/** Builds a partial sequence binding from the selected digit span; throws an Error when the selection is invalid. */
export declare function applyBarcodePartialSequence(options: {
  text: string;
  selectionStart: number;
  selectionEnd: number;
  currentSequence?: MonoSequence | null;
  existingFields?: string[];
}): BarcodeSequenceApplyResult;

export declare function barcodeSequencePreviewSummary(
  text: string,
  sequence: MonoSequence | null | undefined,
): string;

export declare function renderBarcodePartialSeqButtonHtml(options?: { attr?: string }): string;

export declare function bindBarcodeSequenceControl(
  container: Element | null,
  options?: {
    onApply?: (payload: {
      textarea: HTMLTextAreaElement;
      start: number;
      end: number;
      text: string;
    }) => void;
  },
): () => void;
