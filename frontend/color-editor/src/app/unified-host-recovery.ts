/**
 * Job recovery and entry-source fallback helpers extracted from `unified-host-controller.ts`
 * so the host controller stays compact and strictly typed against `JobRecoveryOptionsResponse`.
 */
import { resolveDeviceColorMode, resolveDowngradeOptions } from "../features/color-mode/index.ts";
import {
  formatErrorMessage,
  type HostToastOptions,
  isAuthError,
  noticeSource,
} from "../host/bridge.ts";
import type { UnifiedHostApiClient } from "../host/unified-api-client.ts";
import type {
  JobRecoveryOptionsResponse,
  PrinterMediaResponse,
  PrinterPrintCapabilities,
  PrinterSummary,
  UnifiedEditorActivateParams,
} from "../host/unified-host-types.ts";
import { t } from "../i18n/index.ts";
import type { UnifiedColorMode } from "../model/index.ts";
import type { UnifiedEditorStoreApi } from "../store/index.ts";
import { buildDeviceSupplyColorTarget, pickInitialPrinter } from "./unified-device-context.ts";
import type { ReplaceDocumentReason } from "./unified-host-draft-bridge.ts";
import { isPristineBlankUnifiedDoc } from "./unified-paper-sync-helpers.ts";

export interface UnifiedPendingRecovery {
  readonly jobId: string;
  readonly options: JobRecoveryOptionsResponse;
  readonly startPage: number | null;
  readonly nonce: number;
}

export type EntrySourceLoadOutcome =
  | "draft"
  | "template"
  | "template_fallback"
  | "blank_missing"
  | "blank_none";

export interface EntrySourceLoadDeps {
  readonly restoreDraft: (
    id: string,
    options?: {
      readonly preservePrinter?: boolean;
      readonly silentToast?: boolean;
      readonly skipReplaceGuard?: boolean;
    },
  ) => Promise<unknown>;
  readonly openTemplate: (
    id: string,
    options?: { readonly silentToast?: boolean; readonly skipReplaceGuard?: boolean },
  ) => Promise<unknown>;
  readonly openBlankDocument: () => void;
}

export interface LoadRecoveryJobRequest {
  readonly jobId: string;
  readonly preservePrinter: boolean;
  readonly fallbackDraftId?: string;
  readonly fallbackTemplateId?: string;
  readonly requestedStartPage?: number;
}

export interface LoadRecoveryJobDeps extends EntrySourceLoadDeps {
  readonly apiClient: UnifiedHostApiClient;
  readonly printers: readonly PrinterSummary[];
  readonly selectPrinter: (printerId: string | null) => Promise<void>;
}

export interface LoadRecoveryJobResult {
  readonly options: JobRecoveryOptionsResponse;
  readonly actionable: boolean;
  readonly startPage: number | null;
  readonly sourceOutcome: EntrySourceLoadOutcome;
}

/** Returns true only when the backend reports the job can still be recovered and has not been handled. */
export function isRecoveryActionable(options: JobRecoveryOptionsResponse): boolean {
  const handled = Boolean(
    options.already_handled ||
      options.job?.native?.recovery?.handled_action ||
      options.job?.recovery?.handled_action,
  );
  return Boolean(options.can_recover && !handled);
}

/** Validates an optional 1-based start page from the URL against the job's total page count. */
export function resolveEffectiveRecoveryStartPage(
  requestedStartPage: number | undefined,
  options: JobRecoveryOptionsResponse,
): number | null {
  if (
    typeof requestedStartPage !== "number" ||
    !Number.isSafeInteger(requestedStartPage) ||
    requestedStartPage < 1
  ) {
    return null;
  }
  const totalPages =
    typeof options.total_pages === "number" &&
    Number.isSafeInteger(options.total_pages) &&
    options.total_pages >= 1
      ? options.total_pages
      : null;
  if (totalPages !== null && requestedStartPage > totalPages) {
    return null;
  }
  return requestedStartPage;
}

/**
 * Loads a draft with graceful fallback to a template when the draft has been cleaned up,
 * or to a blank document when neither exists. Auth errors (401) are rethrown.
 */
export async function loadDocumentSourceWithFallback(
  source: {
    readonly draftId?: string | null;
    readonly templateId?: string | null;
    readonly preservePrinter?: boolean;
    readonly silentToast?: boolean;
  },
  deps: EntrySourceLoadDeps,
): Promise<EntrySourceLoadOutcome> {
  const draftId = source.draftId?.trim() || null;
  const templateId = source.templateId?.trim() || null;

  if (draftId) {
    try {
      await deps.restoreDraft(draftId, {
        preservePrinter: source.preservePrinter,
        silentToast: source.silentToast,
        skipReplaceGuard: true,
      });
      return "draft";
    } catch (err) {
      if (isAuthError(err)) throw err;
      if (templateId) {
        try {
          await deps.openTemplate(templateId, { silentToast: true, skipReplaceGuard: true });
          return "template_fallback";
        } catch (tplErr) {
          if (isAuthError(tplErr)) throw tplErr;
          deps.openBlankDocument();
          return "blank_missing";
        }
      }
      deps.openBlankDocument();
      return "blank_missing";
    }
  }

  if (templateId) {
    try {
      await deps.openTemplate(templateId, {
        silentToast: source.silentToast,
        skipReplaceGuard: true,
      });
      return "template";
    } catch (tplErr) {
      if (isAuthError(tplErr)) throw tplErr;
      deps.openBlankDocument();
      return "blank_missing";
    }
  }

  deps.openBlankDocument();
  return "blank_none";
}

export async function loadRecoveryJobSource(
  request: LoadRecoveryJobRequest,
  deps: LoadRecoveryJobDeps,
): Promise<LoadRecoveryJobResult> {
  const options = await deps.apiClient.getJobRecoveryOptions(request.jobId);
  const actionable = isRecoveryActionable(options);

  let selectedJobPrinter = false;
  if (!request.preservePrinter) {
    const jobPrinterId = options.job?.printer_id || options.original_printer?.printer_id || null;
    if (jobPrinterId && deps.printers.some((p) => p.id === jobPrinterId && p.enabled !== false)) {
      await deps.selectPrinter(jobPrinterId);
      selectedJobPrinter = true;
    }
  }

  const recordDraftId = options.source_ref?.draft_id?.trim() || null;
  const recordTemplateId = options.source_ref?.template_id?.trim() || null;
  const hasRecordSource = Boolean(recordDraftId || recordTemplateId);
  const draftId = hasRecordSource ? recordDraftId : request.fallbackDraftId?.trim() || null;
  const templateId = hasRecordSource
    ? recordTemplateId
    : request.fallbackTemplateId?.trim() || null;

  const sourceOutcome = await loadDocumentSourceWithFallback(
    {
      draftId,
      templateId,
      preservePrinter: request.preservePrinter || selectedJobPrinter,
      silentToast: true,
    },
    deps,
  );

  const startPage = actionable
    ? resolveEffectiveRecoveryStartPage(request.requestedStartPage, options)
    : null;
  const resolvedOptions: JobRecoveryOptionsResponse =
    startPage !== null ? { ...options, default_resume_page: startPage } : options;

  return {
    options: resolvedOptions,
    actionable,
    startPage,
    sourceOutcome,
  };
}

export interface EntryActivationDeps extends LoadRecoveryJobDeps {
  readonly store: UnifiedEditorStoreApi;
  readonly isStale: () => boolean;
  readonly hasActiveTemplate: () => boolean;
  readonly getSelectedPrinterId: () => string | null;
  readonly selectInitialPrinter: (printerId: string) => void;
  readonly fetchPrinterDetails: (
    printerId: string,
    force?: boolean,
  ) => Promise<{
    readonly capabilities: PrinterPrintCapabilities | null;
    readonly media: PrinterMediaResponse | null;
  }>;
  readonly createBlankDocument: (
    printer: PrinterSummary | null,
    capabilities: PrinterPrintCapabilities | null,
    media: PrinterMediaResponse | null,
    requestedColorMode?: UnifiedColorMode,
  ) => void;
  readonly setPendingRecovery: (
    recovery: {
      readonly jobId: string;
      readonly options: JobRecoveryOptionsResponse;
      readonly startPage: number | null;
    } | null,
  ) => void;
  readonly prepareReplaceDocument?: (
    reason: ReplaceDocumentReason,
    targetDraftId?: string | null,
  ) => Promise<boolean>;
  readonly toast: (
    message: string,
    kind?: "info" | "ok" | "error",
    options?: HostToastOptions,
  ) => void;
}

function resolveActionableRecoveryToast(outcome: EntrySourceLoadOutcome): {
  readonly message: string;
  readonly kind: "info" | "ok";
} {
  if (outcome === "template_fallback") {
    return { message: t("uEntry.toast.draftMissingOpenedTemplate"), kind: "info" };
  }
  if (outcome === "blank_missing" || outcome === "blank_none") {
    return { message: t("uEntry.toast.sourceMissingBlank"), kind: "info" };
  }
  return { message: t("uApp.toast.recoveryLoaded"), kind: "ok" };
}

function resolveNotRecoverableToast(outcome: EntrySourceLoadOutcome): string {
  if (outcome === "template" || outcome === "template_fallback") {
    return t("uEntry.toast.notRecoverableTemplate");
  }
  if (outcome === "blank_missing" || outcome === "blank_none") {
    return t("uEntry.toast.notRecoverableBlank");
  }
  return t("uEntry.toast.notRecoverable");
}

/**
 * Orchestrates unified editor route activation with deterministic precedence:
 * - Printer: URL `printer=` > recovery job `printer_id` > draft `snapshot.printer_id` > default.
 * - Source: `recovery=` (with job `source_ref` first, URL `draft=`/`template=` fallback) > `draft=` > `template=` > blank.
 * - Color mode: URL `mode=` applies directly on blank docs, or goes through unified downgrade confirmation.
 */
export async function executeUnifiedEntryActivation(
  params: UnifiedEditorActivateParams,
  deps: EntryActivationDeps,
): Promise<void> {
  deps.setPendingRecovery(null);
  deps.store.getState().dismissPendingColorDowngrade();

  const requestedPrinterId = params.printerId?.trim() || null;
  const chosen = pickInitialPrinter(
    deps.printers,
    requestedPrinterId ?? deps.getSelectedPrinterId(),
  );
  const hasExplicitUrlPrinter = Boolean(requestedPrinterId && chosen?.id === requestedPrinterId);

  let activeCaps: PrinterPrintCapabilities | null = null;
  let activeMedia: PrinterMediaResponse | null = null;
  if (chosen) {
    deps.selectInitialPrinter(chosen.id);
    const details = await deps.fetchPrinterDetails(chosen.id, false);
    if (deps.isStale()) return;
    activeCaps = details.capabilities;
    activeMedia = details.media;
  }

  const applyRouteColorMode = (targetMode: UnifiedColorMode): void => {
    deps.store.getState().requestColorModeChange(targetMode, {
      trigger: "manual",
      downgradeOptions: resolveDowngradeOptions(),
    });
  };

  const guardReplacement = async (
    reason: ReplaceDocumentReason,
    targetDraftId?: string | null,
  ): Promise<boolean> => {
    if (!deps.prepareReplaceDocument) return true;
    const allowed = await deps.prepareReplaceDocument(reason, targetDraftId);
    return allowed && !deps.isStale();
  };

  if (params.recoveryJobId) {
    const recoverySource = noticeSource("recovery", params.recoveryJobId);
    if (!(await guardReplacement("route"))) return;
    try {
      const result = await loadRecoveryJobSource(
        {
          jobId: params.recoveryJobId,
          preservePrinter: hasExplicitUrlPrinter,
          fallbackDraftId: params.draftId,
          fallbackTemplateId: params.templateId,
          requestedStartPage: params.recoveryStartPage,
        },
        deps,
      );
      if (deps.isStale()) return;
      if (result.actionable) {
        deps.setPendingRecovery({
          jobId: params.recoveryJobId,
          options: result.options,
          startPage: result.startPage,
        });
        const notice = resolveActionableRecoveryToast(result.sourceOutcome);
        deps.toast(notice.message, notice.kind, { source: recoverySource });
      } else {
        deps.setPendingRecovery(null);
        deps.toast(resolveNotRecoverableToast(result.sourceOutcome), "info", {
          source: recoverySource,
        });
      }
    } catch (err) {
      if (deps.isStale()) return;
      deps.setPendingRecovery(null);
      deps.toast(formatErrorMessage(err, t("uApp.toast.recoveryFailed")), "error", {
        source: recoverySource,
      });
    }
    if (params.colorMode && !deps.isStale()) {
      applyRouteColorMode(params.colorMode);
    }
    return;
  }

  if (params.draftId || params.templateId) {
    const reason: ReplaceDocumentReason = params.draftId ? "draft" : "template";
    const entrySource = noticeSource(
      params.draftId ? "draft-restore" : "template-open",
      params.draftId ?? params.templateId ?? "entry",
    );
    if (!(await guardReplacement(reason, params.draftId ?? null))) return;
    const outcome = await loadDocumentSourceWithFallback(
      {
        draftId: params.draftId,
        templateId: params.templateId,
        preservePrinter: hasExplicitUrlPrinter,
        silentToast: false,
      },
      deps,
    );
    if (deps.isStale()) return;
    if (outcome === "template_fallback") {
      deps.toast(t("uEntry.toast.draftMissingOpenedTemplate"), "info", { source: entrySource });
    } else if (outcome === "blank_missing") {
      deps.toast(t("uEntry.toast.sourceMissingBlank"), "info", { source: entrySource });
    }
    if (params.colorMode) {
      applyRouteColorMode(params.colorMode);
    }
    return;
  }

  let effectiveColorMode: UnifiedColorMode | undefined = params.colorMode;
  if (!effectiveColorMode && params.preferColorMode) {
    const deviceMode = resolveDeviceColorMode(
      buildDeviceSupplyColorTarget(chosen, activeCaps, activeMedia),
    );
    if (hasExplicitUrlPrinter) {
      if (deviceMode !== "monochrome") {
        effectiveColorMode = deviceMode;
      }
    } else {
      effectiveColorMode = deviceMode !== "monochrome" ? deviceMode : "full_color";
    }
  }

  if (params.startNew || isPristineBlankUnifiedDoc(deps.store, deps.hasActiveTemplate())) {
    if (params.startNew && !(await guardReplacement("new"))) return;
    deps.createBlankDocument(chosen, activeCaps, activeMedia, effectiveColorMode);
    return;
  }

  if (effectiveColorMode) {
    applyRouteColorMode(effectiveColorMode);
  }
}
