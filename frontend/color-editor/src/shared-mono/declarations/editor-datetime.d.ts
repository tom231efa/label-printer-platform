import type {
  MonoDateTimeField,
  MonoDateTimeOffset,
  MonoDateTimeOffsetUnit,
  MonoDateTimeUpdateMode,
  MonoDocument,
  MonoObject,
} from "../types/document.ts";
import type { LabeledItem } from "../types/layout.ts";

export interface DateTimeFormatPreset {
  id: string;
  group: string;
  label: string;
  pattern: string;
}

export declare const DATETIME_UPDATE_MODE_IDS: readonly MonoDateTimeUpdateMode[];
export declare const DATETIME_OFFSET_UNITS: readonly LabeledItem<MonoDateTimeOffsetUnit>[];
export declare const DATETIME_FORMATS: readonly DateTimeFormatPreset[];

export declare function datetimeUpdateModesForAdapter(
  adapter?: string,
): LabeledItem<MonoDateTimeUpdateMode>[];

export declare function defaultDateTimeOffset(): MonoDateTimeOffset;
export declare function toLocalIsoString(date: Date): string;
export declare function parseLocalDateTime(value: string | null | undefined): Date | null;
export declare function daysInMonth(year: number, monthIndex: number): number;
export declare function applyDateOffset(baseDate: Date, offset?: Partial<MonoDateTimeOffset>): Date;
export declare function toFullWidthDigits(text: string): string;
export declare function formatDateTime(
  date: Date,
  pattern?: string,
  options?: { halfWidth?: boolean },
): string;

export declare function resolveFieldOffset(
  object: Partial<MonoDateTimeField> | Partial<MonoObject> | null | undefined,
  row?: Record<string, unknown> | null,
): { used: boolean; unit: MonoDateTimeOffsetUnit; delta: number; error: string };

/** Resolves formatted datetime text; throws an Error when `options.strict` is true and a field offset value is invalid. */
export declare function resolveDateTimeText(
  object: Partial<MonoDateTimeField> | Partial<MonoObject> | null | undefined,
  options?: {
    now?: Date;
    row?: Record<string, unknown> | null;
    strict?: boolean;
  },
): { text: string; warning: string; baseDate: Date; effectiveDate: Date };

/** Refreshes matching datetime objects and table cells in `doc` in place and returns the number of updated entries. */
export declare function refreshDocumentDateTimes(
  doc: MonoDocument | null | undefined,
  trigger: "at_open" | "at_save" | "at_print" | string,
  now?: Date,
): number;

/** Validates a datetime object or table cell datetime payload; throws an Error when invalid. */
export declare function validateDateTimeObject(o: MonoDateTimeField | Partial<MonoObject>): void;
