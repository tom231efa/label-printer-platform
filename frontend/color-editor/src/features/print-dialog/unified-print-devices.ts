/**
 * Print-dialog device status, blocking reason, and preview-error normalization helpers.
 *
 * Keeps `unified-print-settings.ts` and `unified-print-dialog-hooks.ts` concise while
 * ensuring dropdown labels, diagnostic items, and preview error messages report one
 * unified, non-contradictory state for every printer.
 */
import {
  type DeviceStatusTagInfo,
  type DeviceStatusTone,
  extractSupplyRemainingInfo,
  formatPrinterDropdownStatus,
  isEditorUsablePrinter,
  isPrinterNoMediaLoaded,
  resolvePrinterBlockingReason,
  resolvePrinterStatusTag,
  type StructuredDeviceState,
  type SupplyRemainingInfo,
  sortPrintablePrinters,
} from "../../host/printer-status.ts";
import { t } from "../../i18n/index.ts";
import {
  ceilToDecimals,
  formatDisplayLength,
  formatDisplayLengthCeil,
  formatUnitizedMmText,
  type UnifiedDocument,
} from "../../model/index.ts";
import type { LengthUnit } from "../../shared-mono/editor-page.ts";
import { asRecord } from "./unified-mono-adapters.ts";
import type {
  UnifiedOriginalPrinterRecovery,
  UnifiedPrintCapabilities,
  UnifiedPrintNoticeError,
  UnifiedPrintPrinter,
} from "./unified-print-types.ts";

export type PrintDeviceStateInfo = StructuredDeviceState;

export {
  type DeviceStatusTagInfo,
  type DeviceStatusTone,
  extractSupplyRemainingInfo,
  formatDisplayLength as formatPrintDisplayLength,
  formatDisplayLengthCeil as formatPrintDisplayLengthCeil,
  formatPrinterDropdownStatus,
  formatUnitizedMmText as formatPrintUnitizedMmText,
  isEditorUsablePrinter as isPrintableInDialog,
  isPrinterNoMediaLoaded as isNoMediaLoaded,
  resolvePrinterBlockingReason,
  resolvePrinterStatusTag,
  type SupplyRemainingInfo,
  sortPrintablePrinters,
};

/**
 * Extracts structured error metadata (`category`, `http`/`status`, `occurredAt`) from a caught
 * host exception so print-dialog `NoticeBanner` components keep explicit categories and timestamps.
 */
export function toPrintNoticeError(
  error: unknown,
  fallback: string,
  messageOverride?: string | null,
): UnifiedPrintNoticeError {
  const rawMessage =
    typeof messageOverride === "string" && messageOverride.trim()
      ? messageOverride.trim()
      : error instanceof Error && error.message.trim()
        ? error.message.trim()
        : typeof error === "string" && error.trim()
          ? error.trim()
          : fallback;
  if (typeof error === "object" && error !== null) {
    const tagged = error as {
      category?: unknown;
      http?: unknown;
      status?: unknown;
      occurredAt?: unknown;
    };
    const category =
      typeof tagged.category === "string" && tagged.category.trim()
        ? tagged.category.trim()
        : undefined;
    const http =
      typeof tagged.http === "number" && Number.isInteger(tagged.http)
        ? tagged.http
        : typeof tagged.status === "number" && Number.isInteger(tagged.status)
          ? tagged.status
          : undefined;
    const occurredAt =
      (typeof tagged.occurredAt === "number" && Number.isFinite(tagged.occurredAt)) ||
      (typeof tagged.occurredAt === "string" && tagged.occurredAt.trim().length > 0) ||
      tagged.occurredAt instanceof Date
        ? tagged.occurredAt
        : undefined;
    return { message: rawMessage, category, http, occurredAt };
  }
  return { message: rawMessage };
}

/**
 * Normalizes backend preview errors so a no-media/stopped printer never shows misleading
 * low-level media-type rejection text (e.g. "不支持该耗材类型") when the real cause is
 * missing media or a blocking hardware state.
 */
export function normalizePreviewErrorMessage(
  rawError: string | null,
  printer: UnifiedPrintPrinter | null | undefined,
  capabilities?: UnifiedPrintCapabilities | null,
): string | null {
  if (!rawError) return null;
  if (rawError.includes("不支持该耗材类型")) {
    const blocking = resolvePrinterBlockingReason(printer, capabilities);
    if (blocking) return blocking;
    if (isPrinterNoMediaLoaded(printer, capabilities)) return t("uPrint.warn.noMedia");
  }
  return rawError;
}

function firstFiniteNonNegative(values: readonly unknown[]): number | null {
  for (const v of values) {
    if (typeof v === "number" && Number.isFinite(v) && v >= 0) return v;
  }
  return null;
}

/** Formats multi-page total tape/roll consumption in metric (`mm`/`cm`/`m`) or inches (`in`). */
export function formatEstimatedUsageLength(
  totalMm: number,
  unit: LengthUnit = "mm",
  ceil = false,
): string {
  if (!Number.isFinite(totalMm) || totalMm <= 0) return `0 ${unit === "in" ? "in" : "mm"}`;
  const round = (val: number, decimals: number): number =>
    Number((ceil ? ceilToDecimals(val, decimals) : val).toFixed(decimals));
  if (unit === "in") {
    return `${round(totalMm / 25.4, 2)} in`;
  }
  if (totalMm >= 1000) return `${round(totalMm / 1000, 2)} m`;
  if (totalMm >= 100) return `${round(totalMm / 10, 1)} cm`;
  return `${round(totalMm, 1)} mm`;
}

function getPrinterNominalWidthMm(
  printer: UnifiedPrintPrinter,
  capabilities?: UnifiedPrintCapabilities | null,
): number | null {
  const loadedRoll = asRecord(capabilities?.loaded_roll);
  const loadedMedia = asRecord(capabilities?.loaded_media);
  const printerCaps = asRecord(printer.capabilities);
  return firstFiniteNonNegative([
    loadedRoll?.nominal_width_mm,
    loadedMedia?.width_mm,
    asRecord(printerCaps?.loaded_roll)?.nominal_width_mm,
    asRecord(printerCaps?.loaded_media)?.width_mm,
    printer.media_width_mm,
  ]);
}

/**
 * Returns true when the document's cross-tape dimension diverges significantly (> 1.5 mm)
 * from the printer's nominal loaded tape/roll width (e.g., 50 mm full-color doc on a 24 mm tape).
 */
export function hasNominalWidthConflict(
  doc: UnifiedDocument,
  printer: UnifiedPrintPrinter | null | undefined,
  capabilities: UnifiedPrintCapabilities | null | undefined,
): boolean {
  if (!printer) return false;
  const loadedWidth = getPrinterNominalWidthMm(printer, capabilities);
  if (loadedWidth === null || loadedWidth <= 0) return false;
  const docCross =
    doc.canvas.orientation === "portrait" ? doc.canvas.width_mm : doc.canvas.height_mm;
  return Math.abs(loadedWidth - docCross) > 1.5;
}

const RECOVERY_REASON_PREFIX_RE = /^(?:设备未就绪|耗材不满足|设置不兼容)[：:]\s*/;

/** Strips redundant category prefixes and deduplicates overlapping recovery reasons (UF-24). */
export function dedupeRecoveryReasons(reasons: readonly string[] | undefined): readonly string[] {
  const result: string[] = [];
  for (const raw of reasons ?? []) {
    const cleaned = String(raw || "")
      .trim()
      .replace(RECOVERY_REASON_PREFIX_RE, "")
      .trim();
    if (!cleaned) continue;
    const dupIdx = result.findIndex(
      (item) => item === cleaned || item.includes(cleaned) || cleaned.includes(item),
    );
    if (dupIdx >= 0) {
      const existing = result[dupIdx];
      if (existing && cleaned.length < existing.length) result[dupIdx] = cleaned;
    } else {
      result.push(cleaned);
    }
  }
  return result;
}

/** Formats concise original-printer retry status aligned with `web/job-recovery.js` (UF-24). */
export function formatOriginalPrinterRecoveryNote(
  orig: UnifiedOriginalPrinterRecovery | null | undefined,
): { readonly note: string; readonly tooltip: string } {
  if (!orig) return { note: "", tooltip: "" };
  if (orig.can_retry) {
    return { note: t("uPrint.resume.origRetryable"), tooltip: "" };
  }
  const unique = dedupeRecoveryReasons(orig.reasons);
  if (unique.length === 0) {
    return { note: t("uPrint.resume.origBlocked"), tooltip: "" };
  }
  const first = unique[0] ?? "";
  const lead = first.length > 14 ? `${first.slice(0, 13)}…` : first;
  return {
    note: t("uPrint.resume.origBlockedReason", { reason: lead }),
    tooltip: unique.join(" / "),
  };
}
