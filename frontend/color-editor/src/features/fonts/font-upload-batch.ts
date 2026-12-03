import {
  type HostToastDetailItem,
  type HostToastOptions,
  noticeSource,
} from "../../host/bridge.ts";
import { t } from "../../i18n/index.ts";
import type { CustomFontSummary, UploadCustomFontOptions } from "./font-types.ts";

/** Normalizes a font file name or family name into a canonical `font-upload:<key>` target. */
export function normalizeFontUploadKey(raw: string | null | undefined): string {
  const cleaned = String(raw ?? "")
    .trim()
    .replace(/\.[a-z0-9]{1,8}$/i, "")
    .trim()
    .toLowerCase();
  return cleaned || "file";
}

export function formatFontUploadBatchSummary(remaining: readonly HostToastDetailItem[]): {
  readonly message: string;
  readonly tone: "error";
} {
  return {
    message: t("uFonts.toast.batchUploadFailed", { count: remaining.length }),
    tone: "error",
  };
}

export interface FontUploadBatchOutcome {
  readonly succeededCount: number;
  readonly firstSummary: CustomFontSummary | null;
  readonly failed: readonly HostToastDetailItem[];
  readonly toastKind: "ok" | "error";
  readonly toastMessage: string;
  readonly toastOptions: HostToastOptions;
  readonly inlineError: string;
}

/**
 * Single source of truth for single- and multi-file font uploads across the editor quick-upload
 * input and `FontManagerDialog`, producing canonical per-object `font-upload:*` sources,
 * `clearsSources` for succeeded items (even in mixed batches), and batch summary formatting.
 */
export async function uploadFontFilesBatch(params: {
  readonly files: readonly File[];
  readonly explicitFamilyName?: string;
  readonly uploadFile: (
    file: File,
    options?: UploadCustomFontOptions,
  ) => Promise<CustomFontSummary>;
}): Promise<FontUploadBatchOutcome> {
  const { files, explicitFamilyName, uploadFile } = params;
  const trimmedExplicit = explicitFamilyName?.trim() || "";

  if (files.length === 1) {
    const file = files[0];
    if (!file) {
      return {
        succeededCount: 0,
        firstSummary: null,
        failed: [],
        toastKind: "ok",
        toastMessage: t("uFonts.toast.uploaded"),
        toastOptions: {},
        inlineError: "",
      };
    }
    const fileKey = normalizeFontUploadKey(file.name);
    const explicitKey = trimmedExplicit ? normalizeFontUploadKey(trimmedExplicit) : "";
    const source = noticeSource("font-upload", explicitKey || fileKey);
    try {
      const summary = await uploadFile(
        file,
        trimmedExplicit ? { familyName: trimmedExplicit } : {},
      );
      const familyKey = normalizeFontUploadKey(summary.family);
      const clearsSources = [
        ...new Set(
          [
            source,
            noticeSource("font-upload", fileKey),
            noticeSource("font-upload", familyKey),
          ].filter(Boolean),
        ),
      ];
      return {
        succeededCount: 1,
        firstSummary: summary,
        failed: [],
        toastKind: "ok",
        toastMessage: t("uFonts.toast.uploaded"),
        toastOptions: { source, clearsSources },
        inlineError: "",
      };
    } catch (error) {
      const msg =
        error instanceof Error && error.message ? error.message : t("uFonts.err.loadFailed");
      const detail: HostToastDetailItem = {
        source,
        title: file.name,
        detail: msg,
        tone: "error",
      };
      return {
        succeededCount: 0,
        firstSummary: null,
        failed: [detail],
        toastKind: "error",
        toastMessage: msg,
        toastOptions: {
          source,
          sources: source ? [source] : [],
          details: [detail],
          formatBatchSummary: formatFontUploadBatchSummary,
        },
        inlineError: msg,
      };
    }
  }

  let succeededCount = 0;
  let firstSummary: CustomFontSummary | null = null;
  const failedBySource = new Map<string, HostToastDetailItem>();
  const clearedSet = new Set<string>();

  for (const file of files) {
    const fileKey = normalizeFontUploadKey(file.name);
    const itemSource = noticeSource("font-upload", fileKey);
    try {
      const summary = await uploadFile(file, {});
      succeededCount += 1;
      if (!firstSummary) firstSummary = summary;
      const familySource = noticeSource("font-upload", normalizeFontUploadKey(summary.family));
      if (itemSource) {
        failedBySource.delete(itemSource);
        clearedSet.add(itemSource);
      }
      if (familySource) {
        failedBySource.delete(familySource);
        clearedSet.add(familySource);
      }
    } catch (error) {
      const msg =
        error instanceof Error && error.message ? error.message : t("uFonts.err.loadFailed");
      if (itemSource) {
        clearedSet.delete(itemSource);
        failedBySource.set(itemSource, {
          source: itemSource,
          title: file.name,
          detail: msg,
          tone: "error",
        });
      }
    }
  }

  const failed = [...failedBySource.values()];
  const clearsSources = [...clearedSet];
  if (failed.length > 0) {
    const failedSources = failed.map((item) => item.source ?? "").filter(Boolean);
    const message = t("uFonts.toast.batchUploadFailed", { count: failed.length });
    return {
      succeededCount,
      firstSummary,
      failed,
      toastKind: "error",
      toastMessage: message,
      toastOptions: {
        ...(failedSources.length === 1 ? { source: failedSources[0] } : {}),
        sources: failedSources,
        ...(clearsSources.length > 0 ? { clearsSources } : {}),
        details: failed,
        formatBatchSummary: formatFontUploadBatchSummary,
      },
      inlineError: message,
    };
  }

  return {
    succeededCount,
    firstSummary,
    failed: [],
    toastKind: "ok",
    toastMessage: t("uFonts.toast.uploaded"),
    toastOptions: {
      clearsSources,
    },
    inlineError: "",
  };
}
