import type { BarcodeDecodeResponse } from "../../host/unified-host-types.ts";

export const MAX_BARCODE_IMAGE_BYTES = 20 * 1024 * 1024;

export interface BarcodeCatalogLike {
  readonly id: string;
  readonly name: string;
  readonly two_dimensional?: boolean;
}

export interface NormalizedSymbologyResult {
  readonly symbology: string;
  readonly supported: boolean;
  readonly originalSymbology: string;
}

export interface NormalizedBarcodeDecodeItem {
  readonly id: string;
  readonly symbology: string;
  readonly originalSymbology: string;
  readonly supported: boolean;
  readonly content: string;
}

const RXING_SYMBOLOGY_ALIASES: Readonly<Record<string, string>> = {
  RSS_14: "GS1_DATABAR_OMNIDIRECTIONAL",
  RSS_EXPANDED: "GS1_DATABAR_EXPANDED",
  RECTANGULAR_MICRO_QR_CODE: "RMQR_CODE",
};

const KNOWN_BARCODE_SYMBOLOGIES = new Set<string>([
  "CODE_128",
  "GS1_128",
  "CODE_39",
  "CODE_93",
  "EAN_13",
  "EAN_8",
  "UPC_A",
  "UPC_E",
  "ITF",
  "CODABAR",
  "TELEPEN",
  "GS1_DATABAR_OMNIDIRECTIONAL",
  "GS1_DATABAR_TRUNCATED",
  "GS1_DATABAR_STACKED",
  "GS1_DATABAR_STACKED_OMNIDIRECTIONAL",
  "GS1_DATABAR_LIMITED",
  "GS1_DATABAR_EXPANDED",
  "GS1_DATABAR_EXPANDED_STACKED",
  "QR_CODE",
  "MICRO_QR_CODE",
  "RMQR_CODE",
  "QR_CODE_MODEL_1",
  "DATA_MATRIX",
  "PDF_417",
  "MICRO_PDF_417",
  "MAXICODE",
  "AZTEC",
]);

const GS1_SYMBOLOGIES = new Set<string>([
  "GS1_128",
  "GS1_DATABAR_EXPANDED",
  "GS1_DATABAR_EXPANDED_STACKED",
]);

export const FALLBACK_BARCODE_CATALOG: readonly BarcodeCatalogLike[] = Object.freeze([
  { id: "CODE_128", name: "Code 128", two_dimensional: false },
  { id: "GS1_128", name: "GS1-128", two_dimensional: false },
  { id: "CODE_39", name: "Code 39", two_dimensional: false },
  { id: "CODE_93", name: "Code 93", two_dimensional: false },
  { id: "EAN_13", name: "EAN-13", two_dimensional: false },
  { id: "EAN_8", name: "EAN-8", two_dimensional: false },
  { id: "UPC_A", name: "UPC-A", two_dimensional: false },
  { id: "UPC_E", name: "UPC-E", two_dimensional: false },
  { id: "ITF", name: "ITF", two_dimensional: false },
  { id: "CODABAR", name: "NW-7 (Codabar)", two_dimensional: false },
  { id: "QR_CODE", name: "QR Code", two_dimensional: true },
  { id: "MICRO_QR_CODE", name: "Micro QR Code", two_dimensional: true },
  { id: "RMQR_CODE", name: "rMQR Code", two_dimensional: true },
  { id: "DATA_MATRIX", name: "Data Matrix", two_dimensional: true },
  { id: "PDF_417", name: "PDF417", two_dimensional: true },
  { id: "AZTEC", name: "Aztec", two_dimensional: true },
]);

/** Maps backend/rxing symbology identifiers onto the platform's supported barcode catalog. */
export function normalizeDecodedSymbology(
  rawSymbology: string,
  catalog?: readonly BarcodeCatalogLike[],
): NormalizedSymbologyResult {
  const original = String(rawSymbology || "").trim();
  const upper = original.toUpperCase();
  const aliased = RXING_SYMBOLOGY_ALIASES[upper] ?? upper;
  const catalogIds = catalog && catalog.length > 0 ? new Set(catalog.map((item) => item.id)) : null;

  if (catalogIds) {
    if (catalogIds.has(aliased)) {
      return { symbology: aliased, supported: true, originalSymbology: original || aliased };
    }
    const fallback = catalogIds.has("CODE_128") ? "CODE_128" : (catalog?.[0]?.id ?? "CODE_128");
    return { symbology: fallback, supported: false, originalSymbology: original || fallback };
  }

  if (KNOWN_BARCODE_SYMBOLOGIES.has(aliased)) {
    return { symbology: aliased, supported: true, originalSymbology: original || aliased };
  }
  return { symbology: "CODE_128", supported: false, originalSymbology: original || "CODE_128" };
}

/** Formats decoded barcode content so GS1 group separators use the `<GS>` input syntax. */
export function normalizeDecodedBarcodeText(
  text: string,
  symbology: string,
  displayText?: string,
): string {
  const raw = typeof text === "string" ? text : "";
  if (GS1_SYMBOLOGIES.has(symbology)) {
    if (typeof displayText === "string" && displayText.length > 0) {
      return displayText;
    }
    return raw.replaceAll("\u001d", "<GS>");
  }
  return raw;
}

/** Converts `/api/barcodes/decode` output into normalized selectable items for the modal. */
export function normalizeBarcodeDecodeResults(
  response: BarcodeDecodeResponse,
  catalog?: readonly BarcodeCatalogLike[],
): NormalizedBarcodeDecodeItem[] {
  const rawResults = Array.isArray(response?.results) ? response.results : [];
  const items: NormalizedBarcodeDecodeItem[] = [];
  for (let i = 0; i < rawResults.length; i += 1) {
    const entry = rawResults[i] as
      | (BarcodeDecodeResponse["results"] extends readonly (infer E)[] | undefined
          ? E & { readonly display_text?: string }
          : never)
      | undefined;
    if (!entry) continue;
    const mapped = normalizeDecodedSymbology(entry.symbology, catalog);
    const content = normalizeDecodedBarcodeText(entry.text, mapped.symbology, entry.display_text);
    items.push({
      id: `decoded_${String(i)}`,
      symbology: mapped.symbology,
      originalSymbology: mapped.originalSymbology,
      supported: mapped.supported,
      content,
    });
  }
  return items;
}

export function extractBase64FromDataUrl(dataUrl: string): string | null {
  const idx = dataUrl.indexOf(",");
  if (idx < 0) return null;
  const payload = dataUrl.slice(idx + 1).trim();
  return payload.length > 0 ? payload : null;
}

/** Converts a Blob or File into a base64 payload without the `data:...;base64,` prefix. */
export async function blobToBase64(blob: Blob): Promise<string> {
  const bytes = new Uint8Array(await blob.arrayBuffer());
  if (bytes.length === 0) return "";
  const chunkSize = 0x8000;
  let binary = "";
  for (let i = 0; i < bytes.length; i += chunkSize) {
    binary += String.fromCharCode(...bytes.subarray(i, i + chunkSize));
  }
  return btoa(binary);
}

/** Extracts the first image File from a ClipboardEvent's `clipboardData`. */
export function extractImageFileFromClipboard(data: DataTransfer | null | undefined): File | null {
  if (!data) return null;
  const items = data.items;
  if (items) {
    for (let i = 0; i < items.length; i += 1) {
      const item = items[i];
      if (item && item.kind === "file" && item.type.startsWith("image/")) {
        const file = item.getAsFile();
        if (file) return file;
      }
    }
  }
  const files = data.files;
  if (files) {
    for (let i = 0; i < files.length; i += 1) {
      const file = files[i];
      if (file && (!file.type || file.type.startsWith("image/"))) {
        return file;
      }
    }
  }
  return null;
}

export function isEditableElement(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) return false;
  const tag = target.tagName;
  if (tag === "INPUT" || tag === "TEXTAREA" || tag === "SELECT") return true;
  return target.isContentEditable;
}
