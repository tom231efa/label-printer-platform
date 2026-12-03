import type {
  SequenceSpec,
  UnifiedBarcodePartialSequence,
  UnifiedDateTimeFields,
  UnifiedTableCellRef,
} from "../../model/index.ts";
import type { UnifiedEditorStoreApi } from "../../store/index.ts";

export type SequenceDialogTab = "sequence" | "barcode" | "dateOffset";

export interface BarcodeTextSelection {
  readonly start: number;
  readonly end: number;
}

export interface SequenceDialogProps {
  readonly open: boolean;
  readonly onClose: () => void;
  readonly store?: UnifiedEditorStoreApi;
  /** Tab opened initially (`"sequence"` for ribbon, `"barcode"` for barcode inspector). */
  readonly initialTab?: SequenceDialogTab;
  /**
   * Target barcode id from `ExtendedInspectorEnv.onOpenBarcodeSequence(targetId, selection?)`.
   * Accepts a standalone barcode object id (`"bc_1"`) or table-cell key (`"${tableId}:${row}:${col}"`).
   */
  readonly barcodeTargetId?: string | null;
  /** Optional UTF-16 text selection range inside the target barcode content. */
  readonly barcodeSelection?: BarcodeTextSelection | null;
  /** Optional target datetime id (`object.id` or `"${tableId}:${row}:${col}"`). */
  readonly dateTimeTargetId?: string | null;
  /** Existing dataset columns and joint-field names for collision detection and field offsets. */
  readonly existingFields?: readonly string[];
  /** Current preview dataset row used to preview date offsets bound to data fields. */
  readonly previewRow?: Readonly<Record<string, string>>;
  /** Printer adapter identifier (e.g. `"epson_labelworks"`) for datetime update-mode order. */
  readonly adapter?: string;
  /** Optional deterministic reference clock for datetime previews and tests. */
  readonly referenceNow?: Date;
  readonly returnFocusTo?: HTMLElement | null;
  /** Optional callback for inserting `{{field}}` into the active text/barcode or creating one. */
  readonly onInsertSequenceField?: (fieldName: string) => void;
  /** Optional callback to open batch dataset column fill using the configured sequence. */
  readonly onBatchFillColumn?: (sequence: SequenceSpec) => void;
  readonly onNotice?: (message: string) => void;
  readonly onError?: (message: string) => void;
}

export interface BarcodeTargetOption {
  readonly id: string;
  readonly kind: "object" | "table_cell";
  readonly label: string;
  readonly symbology: string;
  readonly content: string;
  readonly locked: boolean;
  readonly editLocked: boolean;
  readonly partialSequence: UnifiedBarcodePartialSequence | null;
  readonly tableId?: string;
  readonly cellRef?: UnifiedTableCellRef;
}

export interface DateTimeTargetOption {
  readonly id: string;
  readonly kind: "object" | "table_cell";
  readonly label: string;
  readonly fields: UnifiedDateTimeFields;
  readonly locked: boolean;
  readonly editLocked: boolean;
  readonly tableId?: string;
  readonly cellRef?: UnifiedTableCellRef;
}

export interface SequencePreviewItem {
  readonly index: number;
  readonly segment: number;
  readonly repeat_position: number;
  readonly repeat: number;
  readonly value: string;
}

export interface SequencePreviewOutcome {
  readonly ok: boolean;
  readonly items: readonly SequencePreviewItem[];
  readonly error: string | null;
  readonly fieldCollision: boolean;
}

export interface BarcodeDigitSpan {
  readonly digits: string;
  readonly start: number;
  readonly end: number;
}

export interface BarcodePartialSequencePlan {
  readonly ok: boolean;
  readonly sequence?: SequenceSpec;
  readonly boundText?: string;
  readonly field?: string;
  readonly selectedDigits?: string;
  readonly partialSequence?: UnifiedBarcodePartialSequence;
  readonly preview: readonly string[];
  readonly error: string | null;
}
