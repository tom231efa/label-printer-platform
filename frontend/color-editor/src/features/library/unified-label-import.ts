import { t } from "../../i18n/index.ts";
import type { UnifiedDocument } from "../../model/index.ts";
import { deserializeUnifiedDocument } from "../../store/index.ts";
import { fileToBase64, formatErrorText, type UnifiedLabelImportHost } from "./library-types.ts";

export { UNIFIED_LABEL_IMPORT_ACCEPT } from "./unified-label-import-constants.ts";

export const MAX_UNIFIED_IMPORT_BYTES = 20 * 1024 * 1024;

export interface UnifiedParsedImportState {
  readonly filename: string;
  readonly format: string;
  readonly formatLabel: string;
  readonly identification?: string;
  readonly document: UnifiedDocument | null;
  readonly migratedFrom: 1 | 2 | 3;
  readonly supported: boolean;
  readonly editable: boolean;
  readonly warnings: readonly string[];
}

export type UnifiedIdentifyImportResult =
  | { readonly ok: true; readonly parsed: UnifiedParsedImportState }
  | { readonly ok: false; readonly errorMessage: string };

export function formatPlatformJsonLabel(version: 1 | 2 | 3): string {
  if (version === 1) return t("uPolish.import.formatJsonV1");
  if (version === 2) return t("uPolish.import.formatJsonV2");
  return t("uPolish.import.formatJsonV3");
}

const IMAGE_FORMAT_LABELS: Readonly<Record<string, string>> = {
  png: "PNG",
  jpeg: "JPEG",
  jpg: "JPEG",
  webp: "WebP",
  bmp: "BMP",
  gif: "GIF",
  tiff: "TIFF",
  ico: "ICO",
  avif: "AVIF",
};

/** Maps raw backend `/api/labels/identify` format codes into user-facing Chinese labels. */
export function formatImportFormatLabel(rawFormat: string, migratedFrom?: 1 | 2 | 3): string {
  const normalized = rawFormat.trim().toLowerCase();
  if (!normalized || normalized === "unknown") {
    return t("uLib.import.fmt.unknown");
  }
  if (normalized === "platform_json") {
    return migratedFrom ? formatPlatformJsonLabel(migratedFrom) : t("uLib.import.formatJson");
  }
  if (normalized === "brother_lbx" || normalized === "brother_lbx_subset") {
    return t("uLib.import.fmt.brother_lbx");
  }
  if (normalized === "brother_lbl") {
    return t("uLib.import.fmt.brother_lbl");
  }
  if (normalized === "epson_leb") {
    return t("uLib.import.fmt.epson_leb");
  }
  if (normalized === "epson_lea") {
    return t("uLib.import.fmt.epson_lea");
  }
  if (normalized === "epson_layout_xml") {
    return t("uLib.import.fmt.epson_layout_xml");
  }
  if (normalized === "epson_dt3") {
    return t("uLib.import.fmt.epson_dt3");
  }
  if (normalized === "zip") {
    return t("uLib.import.fmt.zip");
  }
  if (normalized === "pdf") {
    return t("uLib.import.fmt.pdf");
  }
  const imgExt = IMAGE_FORMAT_LABELS[normalized];
  if (imgExt) {
    return t("uLib.import.fmt.image", { ext: imgExt });
  }
  if (/^[a-z0-9_]+$/.test(normalized)) {
    return t("uLib.import.fmt.unknown");
  }
  return rawFormat.trim();
}

function stripUtf8Bom(text: string): string {
  return text.charCodeAt(0) === 0xfeff ? text.slice(1) : text;
}

function looksLikeJsonFile(filename: string, cleanedText: string): boolean {
  if (filename.toLowerCase().endsWith(".json")) return true;
  const trimmed = cleanedText.trimStart();
  return trimmed.startsWith("{");
}

/**
 * Shared identification pipeline used by both "File -> Import" and "Templates -> Import":
 * validates size, decodes platform JSON (v1, v2, v3, including UTF-8 BOM), and falls back
 * to `/api/labels/identify` for official label files (LBX/LBL/LEB/LEA/XML/DT3) or server validation.
 */
export async function identifyUnifiedLabelFile(
  file: File,
  importHost: UnifiedLabelImportHost | null,
): Promise<UnifiedIdentifyImportResult> {
  if (file.size === 0) {
    return { ok: false, errorMessage: t("uPolish.import.emptyFile") };
  }
  if (file.size > MAX_UNIFIED_IMPORT_BYTES) {
    return { ok: false, errorMessage: t("uLib.import.fileTooLarge") };
  }

  try {
    const lower = file.name.toLowerCase();
    const isJsonCandidate = lower.endsWith(".json");
    let textCandidate: string | null = null;

    if (isJsonCandidate || !lower.includes(".")) {
      try {
        textCandidate = stripUtf8Bom(await file.text());
      } catch {
        textCandidate = null;
      }
    }

    if (textCandidate !== null && looksLikeJsonFile(file.name, textCandidate)) {
      try {
        const raw: unknown = JSON.parse(textCandidate);
        if (raw !== null && typeof raw === "object" && !Array.isArray(raw)) {
          const converted = deserializeUnifiedDocument(raw);
          if (converted.ok) {
            return {
              ok: true,
              parsed: {
                filename: file.name,
                format: "platform_json",
                formatLabel: formatPlatformJsonLabel(converted.migratedFrom),
                document: converted.document,
                migratedFrom: converted.migratedFrom,
                supported: true,
                editable: true,
                warnings: [],
              },
            };
          }
        }
      } catch {
        // Fall through to backend identify if available so server diagnostics apply uniformly.
      }
    }

    if (!importHost) {
      return {
        ok: false,
        errorMessage: isJsonCandidate ? t("uLib.import.invalidFile") : t("uLib.import.noHandler"),
      };
    }

    const payload_base64 = await fileToBase64(file);
    const res = await importHost.identifyLabelFile({
      filename: file.name,
      payload_base64,
    });

    let v3Doc: UnifiedDocument | null = null;
    let migratedFrom: 1 | 2 | 3 = 3;
    const warnings = [...(res.warnings ?? [])];

    if (res.document !== null && res.document !== undefined) {
      const converted = deserializeUnifiedDocument(res.document);
      if (converted.ok) {
        v3Doc = converted.document;
        migratedFrom = converted.migratedFrom;
      } else {
        warnings.push(t("uLib.import.invalidFile"));
      }
    }

    const rawFormat = res.format || "unknown";
    const formatLabel = formatImportFormatLabel(
      rawFormat,
      rawFormat === "platform_json" && v3Doc !== null ? migratedFrom : undefined,
    );

    return {
      ok: true,
      parsed: {
        filename: file.name,
        format: rawFormat,
        formatLabel,
        identification: res.identification,
        document: v3Doc,
        migratedFrom,
        supported: Boolean(res.supported),
        editable: Boolean(res.editable && v3Doc !== null),
        warnings,
      },
    };
  } catch (err: unknown) {
    return {
      ok: false,
      errorMessage: formatErrorText(err, "uLib.import.invalidFile"),
    };
  }
}
