/**
 * Preview & monochrome compare side-effect hook extracted from `unified-print-dialog-hooks.ts`.
 */
import { useEffect, useMemo, useRef, useState } from "react";
import type { UnifiedExportServices } from "../../canvas/export/index.ts";
import { t } from "../../i18n/index.ts";
import type { UnifiedColorMode, UnifiedDocument } from "../../model/index.ts";
import { isNativePrinter } from "./unified-mono-adapters.ts";
import { normalizePreviewErrorMessage, toPrintNoticeError } from "./unified-print-devices.ts";
import { buildUnifiedSourceRef } from "./unified-print-diagnostics.ts";
import { prepareUnifiedPreview } from "./unified-print-engine.ts";
import type { PrintMediaMismatchResult } from "./unified-print-media-check.ts";
import { renderMonochromeComparePair } from "./unified-print-submit.ts";
import type {
  UnifiedActiveResumeState,
  UnifiedPoolState,
  UnifiedPreparedPreview,
  UnifiedPrintCapabilities,
  UnifiedPrintDataInput,
  UnifiedPrintDraftSettings,
  UnifiedPrintHostServices,
  UnifiedPrintNoticeError,
  UnifiedPrintPrinter,
  UnifiedPrintRangeState,
  UnifiedPrintSequenceInput,
  UnifiedTilingState,
} from "./unified-print-types.ts";

type PreviewPrintBody = Parameters<UnifiedPrintHostServices["previewPrint"]>[0];
type PreviewPrintResult = Awaited<ReturnType<UnifiedPrintHostServices["previewPrint"]>>;
type ConvertMonoFn = NonNullable<UnifiedPrintHostServices["convertMonochromeImage"]>;
type ConvertMonoBody = Parameters<ConvertMonoFn>[0];
type ConvertMonoResult = Awaited<ReturnType<ConvertMonoFn>>;
type ExportConvertMonoFn = NonNullable<UnifiedExportServices["convertMonochromeImage"]>;
type ExportConvertMonoResult = Awaited<ReturnType<ExportConvertMonoFn>>;

function stableSerializePreviewValue(value: unknown): string {
  if (value === null || typeof value !== "object") {
    return JSON.stringify(value) ?? "undefined";
  }
  if (Array.isArray(value)) {
    return `[${value.map((item) => stableSerializePreviewValue(item)).join(",")}]`;
  }
  const entries = Object.entries(value as Record<string, unknown>)
    .filter(([, v]) => v !== undefined)
    .sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0));
  return `{${entries
    .map(([k, v]) => `${JSON.stringify(k)}:${stableSerializePreviewValue(v)}`)
    .join(",")}}`;
}

type PreviewSettledOutcome =
  | { readonly ok: true; readonly response: PreviewPrintResult }
  | { readonly ok: false; readonly error: unknown };

interface PreviewRequestCacheState {
  nonce: number;
  inFlight: {
    readonly key: string;
    readonly promise: Promise<PreviewPrintResult>;
  } | null;
  lastSettled: {
    readonly key: string;
    readonly outcome: PreviewSettledOutcome;
  } | null;
  monoHostCache: Map<string, Promise<ConvertMonoResult>>;
  monoExportCache: Map<string, Promise<ExportConvertMonoResult>>;
}

function createEmptyPreviewCache(nonce: number): PreviewRequestCacheState {
  return {
    nonce,
    inFlight: null,
    lastSettled: null,
    monoHostCache: new Map(),
    monoExportCache: new Map(),
  };
}

export interface UseUnifiedPrintPreviewParams {
  readonly open: boolean;
  readonly doc: UnifiedDocument;
  readonly selectedPrinter: UnifiedPrintPrinter | null;
  readonly printers: readonly UnifiedPrintPrinter[];
  readonly capabilities: UnifiedPrintCapabilities | null;
  readonly capsById: ReadonlyMap<string, UnifiedPrintCapabilities>;
  readonly loadingCaps: boolean;
  readonly validationErrors: readonly string[];
  readonly settings: UnifiedPrintDraftSettings;
  readonly range: UnifiedPrintRangeState;
  readonly tiling: UnifiedTilingState;
  readonly tilingSupported: boolean;
  readonly pool: UnifiedPoolState;
  readonly dataInput: UnifiedPrintDataInput | null;
  readonly sequenceInput: UnifiedPrintSequenceInput | null;
  readonly activeResume: UnifiedActiveResumeState | null;
  readonly host: UnifiedPrintHostServices;
  readonly exportServices?: UnifiedExportServices;
  readonly templateId: string | null;
  readonly draftId: string | null;
  readonly downgradeTargetMode: UnifiedColorMode | null;
  readonly mediaMismatch?: PrintMediaMismatchResult | null;
  readonly previewNonce: number;
  readonly monoCompareEnabled: boolean;
  readonly onPreviewFailure: () => void;
}

export function useUnifiedPrintPreview(params: UseUnifiedPrintPreviewParams) {
  const {
    open,
    doc,
    selectedPrinter,
    printers,
    capabilities,
    capsById,
    loadingCaps,
    validationErrors,
    settings,
    range,
    tiling,
    tilingSupported,
    pool,
    dataInput,
    sequenceInput,
    activeResume,
    host,
    exportServices,
    templateId,
    draftId,
    downgradeTargetMode,
    mediaMismatch = null,
    previewNonce,
    monoCompareEnabled,
    onPreviewFailure,
  } = params;

  const [preview, setPreview] = useState<UnifiedPreparedPreview | null>(null);
  const [previewedDoc, setPreviewedDoc] = useState<UnifiedDocument | null>(null);
  const [previewLoading, setPreviewLoading] = useState(false);
  const [previewErrorDetail, setPreviewErrorDetail] = useState<UnifiedPrintNoticeError | null>(
    null,
  );
  const previewError = previewErrorDetail?.message ?? null;
  const [monoComparePair, setMonoComparePair] = useState<{
    readonly originalPngBase64: string;
    readonly monoPngBase64: string;
  } | null>(null);
  const previewCacheRef = useRef<PreviewRequestCacheState>(createEmptyPreviewCache(previewNonce));
  // Keep draft/template identifiers in refs so background autosave assigning a `draftId` while
  // the print dialog is open never aborts preview, disables Submit, or re-exports Canvas pages.
  const templateIdRef = useRef(templateId);
  templateIdRef.current = templateId;
  const draftIdRef = useRef(draftId);
  draftIdRef.current = draftId;

  useEffect(() => {
    if (!open) {
      previewCacheRef.current = createEmptyPreviewCache(previewNonce);
    } else if (previewCacheRef.current.nonce !== previewNonce) {
      previewCacheRef.current = createEmptyPreviewCache(previewNonce);
    }

    if (previewNonce < 0 || !open || !selectedPrinter || downgradeTargetMode) {
      setPreview(null);
      setPreviewedDoc(null);
      setPreviewErrorDetail(null);
      setPreviewLoading(false);
      return;
    }
    if (isNativePrinter(selectedPrinter) && (!capabilities || loadingCaps)) {
      setPreview(null);
      setPreviewedDoc(null);
      setPreviewErrorDetail(null);
      setPreviewLoading(false);
      return;
    }
    if (!mediaMismatch?.mismatch && validationErrors.length > 0) {
      setPreview(null);
      setPreviewedDoc(null);
      setPreviewLoading(false);
      setPreviewErrorDetail({ message: validationErrors[0] ?? t("uPrint.err.settingsInvalid") });
      return;
    }
    const controller = new AbortController();
    let active = true;
    setPreviewLoading(true);
    setPreviewErrorDetail(null);

    const sessionCache = previewCacheRef.current;
    const rawConvertMono = host.convertMonochromeImage;
    const dedupedConvertMono: ConvertMonoFn | undefined = rawConvertMono
      ? (body: ConvertMonoBody) => {
          const key = stableSerializePreviewValue(body);
          const cached = sessionCache.monoHostCache.get(key);
          if (cached) return cached;
          const promise = rawConvertMono(body).catch((err) => {
            if (previewCacheRef.current === sessionCache) {
              sessionCache.monoHostCache.delete(key);
            }
            throw err;
          });
          sessionCache.monoHostCache.set(key, promise);
          return promise;
        }
      : undefined;
    const dedupedHost: UnifiedPrintHostServices = {
      ...host,
      ...(dedupedConvertMono ? { convertMonochromeImage: dedupedConvertMono } : {}),
      previewPrint: (body: PreviewPrintBody) => {
        const key = stableSerializePreviewValue(body);
        if (sessionCache.lastSettled && sessionCache.lastSettled.key === key) {
          return sessionCache.lastSettled.outcome.ok
            ? Promise.resolve(sessionCache.lastSettled.outcome.response)
            : Promise.reject(sessionCache.lastSettled.outcome.error);
        }
        if (sessionCache.inFlight && sessionCache.inFlight.key === key) {
          return sessionCache.inFlight.promise;
        }
        const promise = host.previewPrint(body).then(
          (response) => {
            if (previewCacheRef.current === sessionCache) {
              sessionCache.lastSettled = { key, outcome: { ok: true, response } };
              if (sessionCache.inFlight?.key === key) sessionCache.inFlight = null;
            }
            return response;
          },
          (error) => {
            if (previewCacheRef.current === sessionCache) {
              sessionCache.lastSettled = { key, outcome: { ok: false, error } };
              if (sessionCache.inFlight?.key === key) sessionCache.inFlight = null;
            }
            throw error;
          },
        );
        sessionCache.inFlight = { key, promise };
        return promise;
      },
    };
    const rawExportConvertMono = exportServices?.convertMonochromeImage;
    const dedupedExportServices: UnifiedExportServices | undefined =
      exportServices && rawExportConvertMono
        ? {
            ...exportServices,
            convertMonochromeImage: (payloadBase64, monoSettings) => {
              const key = stableSerializePreviewValue({
                payload_base64: payloadBase64,
                ...(monoSettings ? { settings: monoSettings } : {}),
              });
              const cached = sessionCache.monoExportCache.get(key);
              if (cached) return cached;
              const promise = rawExportConvertMono(payloadBase64, monoSettings).catch((err) => {
                if (previewCacheRef.current === sessionCache) {
                  sessionCache.monoExportCache.delete(key);
                }
                throw err;
              });
              sessionCache.monoExportCache.set(key, promise);
              return promise;
            },
          }
        : exportServices;

    const timer = window.setTimeout(() => {
      prepareUnifiedPreview({
        doc,
        printer: selectedPrinter,
        printers,
        capabilities,
        capabilitiesById: capsById,
        settings,
        range,
        tiling: tilingSupported ? tiling : { ...tiling, enabled: false },
        pool,
        dataInput,
        sequenceInput,
        resumeState: activeResume,
        host: dedupedHost,
        exportServices: dedupedExportServices,
        templateId: templateIdRef.current,
        draftId: draftIdRef.current,
        mediaMismatch,
        signal: controller.signal,
      })
        .then((prepared) => {
          if (!active) return;
          setPreview(prepared);
          setPreviewedDoc(doc);
          setPreviewErrorDetail(null);
        })
        .catch((err) => {
          if (!active || controller.signal.aborted) return;
          setPreview(null);
          setPreviewedDoc(null);
          const rawMsg = err instanceof Error ? err.message : t("uPrint.preview.failed");
          const normalizedMsg = normalizePreviewErrorMessage(rawMsg, selectedPrinter, capabilities);
          const noticeErr = toPrintNoticeError(err, t("uPrint.preview.failed"), normalizedMsg);
          // If the raw message was replaced by a hardware/no-media state, drop any stale raw category.
          const sanitized: UnifiedPrintNoticeError =
            normalizedMsg && normalizedMsg !== rawMsg
              ? { message: normalizedMsg, http: noticeErr.http, occurredAt: noticeErr.occurredAt }
              : noticeErr;
          setPreviewErrorDetail(sanitized);
          onPreviewFailure();
        })
        .finally(() => {
          if (active) setPreviewLoading(false);
        });
    }, 60);

    return () => {
      active = false;
      window.clearTimeout(timer);
      controller.abort();
    };
  }, [
    open,
    selectedPrinter,
    printers,
    capabilities,
    capsById,
    loadingCaps,
    validationErrors,
    doc,
    settings,
    range,
    tiling,
    tilingSupported,
    pool,
    dataInput,
    sequenceInput,
    activeResume,
    host,
    exportServices,
    downgradeTargetMode,
    mediaMismatch,
    previewNonce,
    onPreviewFailure,
  ]);

  useEffect(() => {
    if (!open || !monoCompareEnabled || doc.color_mode !== "monochrome") {
      setMonoComparePair(null);
      return;
    }
    let active = true;
    renderMonochromeComparePair({
      doc,
      printer: selectedPrinter,
      capabilities,
      settings,
      dataInput,
      sequenceInput,
      host,
      exportServices,
    })
      .then((pair) => {
        if (active) setMonoComparePair(pair);
      })
      .catch(() => {
        if (active) setMonoComparePair(null);
      });
    return () => {
      active = false;
    };
  }, [
    open,
    monoCompareEnabled,
    doc,
    selectedPrinter,
    capabilities,
    settings,
    dataInput,
    sequenceInput,
    host,
    exportServices,
  ]);

  const previewWithSourceRef = useMemo<UnifiedPreparedPreview | null>(() => {
    if (!preview?.nativeRequest) return preview;
    const nextSourceRef = buildUnifiedSourceRef({ templateId, draftId });
    const prevSourceRef = preview.nativeRequest.source_ref;
    if (
      prevSourceRef?.template_id === nextSourceRef.template_id &&
      prevSourceRef?.draft_id === nextSourceRef.draft_id &&
      prevSourceRef?.source_kind === nextSourceRef.source_kind &&
      prevSourceRef?.editor_kind === nextSourceRef.editor_kind
    ) {
      return preview;
    }
    return {
      ...preview,
      nativeRequest: {
        ...preview.nativeRequest,
        source_ref: nextSourceRef,
      },
    };
  }, [preview, templateId, draftId]);

  return {
    preview: previewWithSourceRef,
    previewedDoc,
    previewLoading,
    previewError,
    previewErrorDetail,
    monoComparePair,
  };
}
