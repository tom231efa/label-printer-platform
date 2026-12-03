/**
 * Shared types and pure utility helpers for the unified `"耗材"` catalog and editing-media
 * profile modules.
 */
import type * as M from "../model/index.ts";
import type { PrintCapabilities, PrintModeProfile } from "../shared-mono/index.ts";

export const CUSTOM_MEDIA_OPTION_ID = "custom";
export const LOADED_FALLBACK_OPTION_ID = "__loaded__";

export const MEDIA_WIDTH_EPS_MM = 0.15;

export interface MediaCatalogPrinterLike {
  readonly id?: string;
  readonly name?: string;
  readonly adapter?: string | null;
  readonly model?: string | null;
  readonly color_capability?: string | null;
  readonly media_width_mm?: number | null;
  readonly tape_width_mm?: number | null;
  readonly roll_media_kind?: string | null;
  readonly supply?: Readonly<Record<string, unknown>> | null;
  readonly capabilities?: Readonly<Record<string, unknown>> | null;
}

export interface UnifiedMediaOption {
  readonly id: string;
  readonly label: string;
  readonly group: string;
  readonly adapter: string;
  readonly kind: string;
  readonly widthMm: number | null;
  readonly lengthMm: number | null;
  readonly mediaType: number | null;
  readonly mediaCode: string | null;
  readonly shape: string | null;
  readonly centerHoleNoPrintMm: number | null;
  readonly isLoaded: boolean;
  readonly isCustom: boolean;
  readonly rfid?: boolean;
  readonly spec: Readonly<Record<string, unknown>> | null;
}

export interface UnifiedMediaGroup {
  readonly key: string;
  readonly label: string;
  readonly options: readonly UnifiedMediaOption[];
}

export interface UnifiedMediaCatalogModel {
  readonly bound: boolean;
  readonly adapter: string;
  readonly model: string;
  readonly loadedOptionId: string | null;
  readonly loadedLabel: string | null;
  readonly selectedOptionId: string;
  readonly isManual: boolean;
  readonly isCustom: boolean;
  readonly options: readonly UnifiedMediaOption[];
  readonly groups: readonly UnifiedMediaGroup[];
}

export interface BuildUnifiedMediaCatalogInput {
  readonly printer: MediaCatalogPrinterLike | null;
  readonly capabilities: PrintCapabilities | null;
  readonly media?: Readonly<Record<string, unknown>> | null;
  readonly supplyCatalog: unknown;
  readonly colorMode: M.UnifiedColorMode;
  readonly loadedProfile?: PrintModeProfile | null;
  readonly doc?: M.UnifiedDocument | null;
}

export interface ResolvedEditingMedia {
  readonly editingProfile: PrintModeProfile | null;
  readonly editingCapabilities: PrintCapabilities | null;
  readonly selectedOption: UnifiedMediaOption | null;
  readonly isManual: boolean;
  readonly isCustom: boolean;
}

export function asMediaRec(v: unknown): Record<string, unknown> | null {
  return typeof v === "object" && v !== null && !Array.isArray(v)
    ? (v as Record<string, unknown>)
    : null;
}

export function asMediaPosNum(v: unknown): number | null {
  return typeof v === "number" && Number.isFinite(v) && v > 0 ? v : null;
}

export function asMediaNonNegNum(v: unknown): number | null {
  return typeof v === "number" && Number.isFinite(v) && v >= 0 ? v : null;
}

export function asMediaStr(v: unknown): string | null {
  return typeof v === "string" && v.trim().length > 0 ? v.trim() : null;
}

export function closeMediaMm(a: number | null | undefined, b: number | null | undefined): boolean {
  return (
    typeof a === "number" &&
    typeof b === "number" &&
    Number.isFinite(a) &&
    Number.isFinite(b) &&
    Math.abs(a - b) <= MEDIA_WIDTH_EPS_MM
  );
}

export function fmtMediaNum(n: number): string {
  return String(Number(n.toFixed(2)));
}

/** Returns true while the document automatically tracks the bound device's loaded media. */
export function isFollowingLoadedMedia(doc: M.UnifiedDocument | null | undefined): boolean {
  return doc?.canvas.media_selection?.mode !== "manual";
}

/** Returns true when the document is explicitly in free-size custom mode. */
export function isCustomMediaSelection(doc: M.UnifiedDocument | null | undefined): boolean {
  return (
    doc?.canvas.media_selection?.mode === "manual" && doc.canvas.media_selection.custom === true
  );
}

/** Concise label of the document's edited media (for Print Dialog & quick panel). */
export function formatDocumentMediaLabel(
  doc: M.UnifiedDocument,
  loadedLabel?: string | null,
): string {
  const sel = doc.canvas.media_selection;
  if (sel?.mode === "manual") {
    if (sel.custom) {
      return `自定义 ${fmtMediaNum(doc.canvas.width_mm)} × ${fmtMediaNum(doc.canvas.height_mm)} mm`;
    }
    if (sel.label) return sel.label;
    if (typeof sel.width_mm === "number") {
      return typeof sel.length_mm === "number"
        ? `${fmtMediaNum(sel.width_mm)} × ${fmtMediaNum(sel.length_mm)} mm`
        : `${fmtMediaNum(sel.width_mm)} mm`;
    }
  }
  if (loadedLabel) return loadedLabel;
  return `${fmtMediaNum(doc.canvas.width_mm)} × ${fmtMediaNum(doc.canvas.height_mm)} mm`;
}
