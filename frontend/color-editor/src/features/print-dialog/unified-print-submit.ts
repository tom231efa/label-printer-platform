/**
 * Idempotent print submission controller & monochrome 1-bit comparison helper.
 */
import { exportUnifiedPage, type UnifiedExportServices } from "../../canvas/export/index.ts";
import type {
  BatchPrintJobRequest,
  BatchPrintJobResponse,
  NativePrintJobResponse,
  UnifiedNativePrintJobRequest,
  UnifiedNativePrintJobResponse,
} from "../../host/unified-host-types.ts";
import type { SequenceSpec, UnifiedDocument } from "../../model/index.ts";
import { editorOutputRange } from "../../shared-mono/index.ts";
import { toMonoCapabilities } from "./unified-mono-adapters.ts";
import { resolveActiveProfile, resolveEffectivePrintSettings } from "./unified-print-settings.ts";
import type {
  UnifiedPreparedPreview,
  UnifiedPrintCapabilities,
  UnifiedPrintDataInput,
  UnifiedPrintDraftSettings,
  UnifiedPrintHostServices,
  UnifiedPrintPrinter,
  UnifiedPrintSequenceInput,
} from "./unified-print-types.ts";

export function generateIdempotencyKey(): string {
  if (typeof globalThis.crypto?.randomUUID === "function") {
    return globalThis.crypto.randomUUID();
  }
  const bytes = new Uint8Array(16);
  if (typeof globalThis.crypto?.getRandomValues === "function") {
    globalThis.crypto.getRandomValues(bytes);
  } else {
    for (let i = 0; i < bytes.length; i += 1) {
      bytes[i] = Math.floor(Math.random() * 256);
    }
  }
  const hex = Array.from(bytes, (b) => b.toString(16).padStart(2, "0")).join("");
  return `${hex.slice(0, 8)}-${hex.slice(8, 12)}-4${hex.slice(13, 16)}-a${hex.slice(17, 20)}-${hex.slice(20, 32)}`;
}

export function buildExportServicesBridge(
  host: UnifiedPrintHostServices,
  exportServices?: UnifiedExportServices,
): UnifiedExportServices {
  const convertMono = host.convertMonochromeImage;
  const exportPdfFn = host.exportPdf;
  return {
    ...exportServices,
    convertMonochromeImage:
      exportServices?.convertMonochromeImage ??
      (convertMono
        ? (payloadBase64, settings) =>
            convertMono({
              payload_base64: payloadBase64,
              ...(settings ? { settings } : {}),
            })
        : undefined),
    exportPdf:
      exportServices?.exportPdf ??
      (exportPdfFn
        ? (input) =>
            exportPdfFn({
              pages: input.pages.map((p) => ({
                png_base64: p.png_base64,
                width_mm: p.width_mm,
                height_mm: p.height_mm,
                ...(p.label_shape !== undefined ? { label_shape: p.label_shape } : {}),
                ...(p.orientation !== undefined ? { orientation: p.orientation } : {}),
                ...(p.upright_bitmap !== undefined ? { upright_bitmap: p.upright_bitmap } : {}),
                ...(p.clip_to_shape !== undefined ? { clip_to_shape: p.clip_to_shape } : {}),
                ...(p.draw_outline !== undefined ? { draw_outline: p.draw_outline } : {}),
              })),
              title: input.title,
              color_mode: input.color_mode,
              ...(input.label_shape !== undefined ? { label_shape: input.label_shape } : {}),
              ...(input.orientation !== undefined ? { orientation: input.orientation } : {}),
              ...(input.upright_bitmap !== undefined
                ? { upright_bitmap: input.upright_bitmap }
                : {}),
              ...(input.clip_to_shape !== undefined ? { clip_to_shape: input.clip_to_shape } : {}),
              ...(input.draw_outline !== undefined ? { draw_outline: input.draw_outline } : {}),
            })
        : undefined),
  };
}

/**
 * Renders the before/after image pair for monochrome 1-bit preview comparison using P5-1.
 */
export async function renderMonochromeComparePair(params: {
  readonly doc: UnifiedDocument;
  readonly printer: UnifiedPrintPrinter | null;
  readonly capabilities: UnifiedPrintCapabilities | null;
  readonly settings: UnifiedPrintDraftSettings;
  readonly dataInput?: UnifiedPrintDataInput | null;
  readonly sequenceInput?: UnifiedPrintSequenceInput | null;
  readonly host: UnifiedPrintHostServices;
  readonly exportServices?: UnifiedExportServices;
}): Promise<{ readonly originalPngBase64: string; readonly monoPngBase64: string } | null> {
  if (params.doc.color_mode !== "monochrome") return null;
  const services = buildExportServicesBridge(params.host, params.exportServices);
  const profile = resolveActiveProfile(params.capabilities, params.settings);
  const effective = resolveEffectivePrintSettings({
    doc: params.doc,
    draft: params.settings,
    printer: params.printer,
    capabilities: params.capabilities,
    profile,
    forceBitmapMirror: true,
  });
  const compareSequence = params.sequenceInput?.sequence ?? params.doc.sequence ?? null;
  const hasDataset = Boolean(params.dataInput?.dataView?.allRows?.length);
  const compareIndex = hasDataset
    ? editorOutputRange.resolveRecordSerialIndex(
        { viewIndex: params.dataInput?.previewRow ?? 0 },
        0,
        {
          perRecordSerialCount: 1,
          resetPerRecord: Boolean(compareSequence?.enabled && compareSequence?.reset_per_record),
        },
      )
    : (params.dataInput?.previewRow ?? 0);
  const result = await exportUnifiedPage(
    params.doc,
    {
      capabilities: params.capabilities ? toMonoCapabilities(params.capabilities) : null,
      profile,
      settingsMarginMm: effective.marginMm,
      mirrorOutput: effective.bitmapMirror,
      rasterizeMonochrome: true,
      enforceNativePadding: Boolean(profile),
    },
    {
      row: params.dataInput?.currentRow,
      sequence: compareSequence,
      index: compareIndex,
    },
    services,
  );
  const original = result.pngBase64;
  const mono = result.monochromePngBase64 ?? original;
  if (!original || !mono) return null;
  return { originalPngBase64: original, monoPngBase64: mono };
}

export interface PendingPrintJob {
  readonly kind: "native" | "ipp";
  readonly idempotencyKey: string;
  readonly nativeRequest: UnifiedNativePrintJobRequest | null;
  readonly batchRequest: BatchPrintJobRequest | null;
  readonly nextSequence: SequenceSpec | null;
}

export interface SubmitPrintOutcome {
  readonly kind: "native" | "ipp";
  readonly created: boolean;
  readonly response: UnifiedNativePrintJobResponse | NativePrintJobResponse | BatchPrintJobResponse;
  readonly nextSequence: SequenceSpec | null;
}

export interface PendingPrintController {
  getPending(): PendingPrintJob | null;
  hasPending(): boolean;
  discard(): void;
  submit(
    prepared: UnifiedPreparedPreview,
    host: UnifiedPrintHostServices,
  ): Promise<SubmitPrintOutcome>;
  retry(host: UnifiedPrintHostServices): Promise<SubmitPrintOutcome>;
}

/**
 * Idempotent print submission controller that freezes the exact payload and `idempotency_key`
 * on ambiguous network errors until retry succeeds or the operator discards it.
 */
export function createPendingPrintController(): PendingPrintController {
  let pending: PendingPrintJob | null = null;
  let inflight = false;

  async function execute(
    job: PendingPrintJob,
    host: UnifiedPrintHostServices,
  ): Promise<SubmitPrintOutcome> {
    inflight = true;
    try {
      if (job.kind === "native" && job.nativeRequest) {
        const response = await host.submitNativeJob(job.nativeRequest);
        pending = null;
        return {
          kind: "native",
          created: response.created !== false,
          response,
          nextSequence: job.nextSequence,
        };
      }
      if (job.kind === "ipp" && job.batchRequest && host.submitBatchJobs) {
        const response = await host.submitBatchJobs(job.batchRequest);
        pending = null;
        return {
          kind: "ipp",
          created: response.created !== false,
          response,
          nextSequence: job.nextSequence,
        };
      }
      throw new Error("SUBMIT_SERVICE_UNAVAILABLE");
    } catch (err) {
      if ((err as { category?: unknown } | null)?.category === "plan_changed") {
        pending = null;
      }
      throw err;
    } finally {
      inflight = false;
    }
  }

  return {
    getPending: () => pending,
    hasPending: () => pending !== null,
    discard() {
      if (inflight) throw new Error("PENDING_IN_FLIGHT");
      pending = null;
    },
    async submit(prepared, host) {
      if (inflight) throw new Error("PENDING_IN_FLIGHT");
      if (pending) return execute(pending, host);
      if (prepared.kind === "native" && prepared.nativeRequest) {
        const key = prepared.nativeRequest.idempotency_key || generateIdempotencyKey();
        pending = {
          kind: "native",
          idempotencyKey: key,
          nativeRequest: { ...prepared.nativeRequest, idempotency_key: key },
          batchRequest: null,
          nextSequence: prepared.nextSequence,
        };
        return execute(pending, host);
      }
      if (prepared.kind === "ipp" && prepared.batchRequest) {
        pending = {
          kind: "ipp",
          idempotencyKey: prepared.batchRequest.batch_id,
          nativeRequest: null,
          batchRequest: prepared.batchRequest,
          nextSequence: prepared.nextSequence,
        };
        return execute(pending, host);
      }
      throw new Error("INVALID_PREVIEW_PAYLOAD");
    },
    async retry(host) {
      if (inflight) throw new Error("PENDING_IN_FLIGHT");
      if (!pending) throw new Error("NO_PENDING_SUBMISSION");
      return execute(pending, host);
    },
  };
}
