/**
 * Unified editor host API client, static asset text fetcher, and font catalog facade.
 *
 * All network access (`bridge.api`, `bridge.apiBinary`, `fetch`) is confined to `host/`.
 * Endpoints match Rust routes (`src/api.rs`, `src/editor_api.rs`, `src/drafts.rs`,
 * `src/editor_assets.rs`, `src/web_assets.rs`, `src/native_api.rs`, `src/print_configuration.rs`,
 * `src/design_match.rs`, `src/job_recovery.rs`, `src/supplies.rs`).
 */
import { t } from "../i18n/index.ts";
import type { UnifiedDocument } from "../model/index.ts";
import {
  fontCategory,
  fontDisplayName,
  getAvailablePresetFonts,
  getRecentFonts,
  isLocalFontAccessSupported,
  querySystemFonts,
} from "../shared-mono/editor-fonts.ts";
import { isAuthError, type PrinterSummary } from "./bridge.ts";
import { createPlatformFontsApi } from "./editor-fonts-api.ts";
import { isValidAssetId, isValidUuid, MAX_ASSET_UPLOAD_BYTES } from "./encoding.ts";
import {
  createStaticAssetTextFetcher,
  type FetchLike,
  resolveStaticAssetBasePath,
} from "./static-asset-fetcher.ts";
import type * as T from "./unified-host-types.ts";

export {
  createStaticAssetTextFetcher,
  createUnifiedAssetLoaders,
  type FetchLike,
  normalizeStaticAssetPath,
  resolveStaticAssetBasePath,
  type StaticAssetFetcherOptions,
  type UnifiedAssetLoaders,
  type UnifiedAssetLoadersOptions,
} from "./static-asset-fetcher.ts";

const ALLOWED_UPLOAD_CONTENT_TYPES = new Set([
  "image/png",
  "image/jpeg",
  "image/webp",
  "image/gif",
  "image/bmp",
  "image/tiff",
  "application/octet-stream",
]);
const MUTABLE_EDITOR_KINDS = new Set<T.EditorKind>(["mono", "color", "unified"]);
const FILTER_EDITOR_KINDS = new Set<T.EditorKindFilter>(["mono", "color", "unified", "all"]);

export interface UnifiedHostApiClientOptions {
  readonly onUnauthorized?: () => void;
  readonly staticAssetBasePath?: string;
  readonly moduleUrl?: string;
  readonly fetchImpl?: FetchLike;
}

export interface UnifiedHostApiClient extends T.PlatformFontsApi {
  readonly staticAssetBasePath: string;
  readonly fetchStaticAssetText: T.StaticAssetTextFetcher;
  readonly prepareReplaceDocument?: (
    reason: "new" | "template" | "draft" | "import" | "route",
    targetDraftId?: string | null,
  ) => Promise<boolean>;
  clearCatalogCaches(): void;

  uploadAsset(
    file: Blob,
    options?: { readonly signal?: AbortSignal },
  ): Promise<T.UploadedAssetSummary>;
  fetchAssetBlob(assetId: string, signal?: AbortSignal): Promise<Blob>;
  deleteAsset(assetId: string): Promise<void>;

  listTemplates(editorKind?: T.EditorKindFilter): Promise<T.UnifiedTemplateListItem[]>;
  getTemplate<TDoc = unknown>(
    id: string,
    editorKind?: T.EditorKindFilter,
  ): Promise<T.UnifiedTemplateRecord<TDoc>>;
  createTemplate(
    name: string,
    document: UnifiedDocument,
  ): Promise<T.UnifiedTemplateRecord<UnifiedDocument>>;
  updateTemplate(
    id: string,
    name: string,
    document: UnifiedDocument,
    revision: number,
  ): Promise<T.UnifiedTemplateRecord<UnifiedDocument>>;
  deleteTemplate(id: string, revision: number, editorKind?: T.EditorKind): Promise<void>;

  listDrafts(editorKind?: T.EditorKindFilter): Promise<T.UnifiedDraftListItem[]>;
  getDraft<TSnapshot = T.RawUnifiedDraftSnapshot>(
    id: string,
    editorKind?: T.EditorKindFilter,
  ): Promise<T.UnifiedDraftRecord<TSnapshot>>;
  saveDraft(
    id: string,
    input: {
      readonly name: string;
      readonly snapshot: T.UnifiedDraftSnapshot;
      readonly revision: number;
    },
  ): Promise<T.UnifiedDraftRecord<T.UnifiedDraftSnapshot>>;
  deleteDraft(id: string, revision: number, editorKind?: T.EditorKind): Promise<void>;

  getBarcodeCatalog(options?: { readonly force?: boolean }): Promise<T.BarcodeCatalogResponse>;
  generateBarcode(
    input: T.BarcodeGenerateRequest,
    options?: { readonly signal?: AbortSignal },
  ): Promise<T.BarcodeGenerateResponse>;
  decodeBarcode(
    payloadBase64: string,
    options?: { readonly signal?: AbortSignal },
  ): Promise<T.BarcodeDecodeResponse>;

  getLabelTypeCatalog(options?: { readonly force?: boolean }): Promise<T.LabelTypeCatalogResponse>;
  getSupplyCatalog(options?: { readonly force?: boolean }): Promise<T.SupplyCatalogResponse>;
  getPrinterMedia(printerId: string): Promise<T.PrinterMediaResponse>;

  listDatasets(): Promise<T.UnifiedDatasetListItem[]>;
  getDataset(id: string): Promise<T.UnifiedDatasetRecord>;
  createDataset(name: string, data: T.UnifiedDatasetData): Promise<T.UnifiedDatasetRecord>;
  updateDataset(
    id: string,
    name: string,
    data: T.UnifiedDatasetData,
    revision: number,
  ): Promise<T.UnifiedDatasetRecord>;
  deleteDataset(id: string, revision: number): Promise<void>;
  importDataFile(
    input: T.DataImportRequest,
    options?: { readonly signal?: AbortSignal },
  ): Promise<T.DataImportResponse>;
  exportDatasetXlsx(input: T.ExportXlsxRequest): Promise<T.ExportXlsxResponse>;
  exportDatasetCsv(input: T.ExportCsvRequest): Promise<T.ExportCsvResponse>;

  identifyLabelFile(
    input: T.LabelIdentifyRequest,
    options?: { readonly signal?: AbortSignal },
  ): Promise<T.LabelIdentifyResponse>;
  convertMonochromeImage(
    input: T.MonochromeConvertRequest,
    options?: { readonly signal?: AbortSignal },
  ): Promise<T.MonochromeConvertResponse>;
  exportPdf(input: T.UnifiedExportPdfRequest): Promise<T.ExportPdfResponse>;

  listPrinters(): Promise<PrinterSummary[]>;
  getPrintCapabilities(printerId: string): Promise<T.PrinterPrintCapabilities>;
  setPrinterRollMediaKind(
    printerId: string,
    rollMediaKind: T.RollMediaKindInput,
  ): Promise<PrinterSummary>;
  proposePrintConfiguration(
    printerId: string,
    input: T.PrintConfigurationRequest,
  ): Promise<T.PrintConfigurationProposal>;
  matchDesign(input: T.MatchDesignRequest): Promise<T.MatchDesignResponse>;
  previewPrint(input: T.UnifiedPrintPreviewRequest): Promise<T.UnifiedPrintPreviewResponse>;
  submitNativeJob(input: T.UnifiedNativePrintJobRequest): Promise<T.UnifiedNativePrintJobResponse>;
  submitBatchJobs(input: T.BatchPrintJobRequest): Promise<T.BatchPrintJobResponse>;
  getJobRecoveryOptions(
    jobId: string,
    resumeFromPage?: number,
  ): Promise<T.JobRecoveryOptionsResponse>;
  recoverJob(jobId: string, input: T.RecoverJobRequest): Promise<T.RecoverJobResponse>;
  resolveJob(jobId: string, input: T.ResolveJobRequest): Promise<T.UnifiedJobRecord>;

  getFontCatalog(): T.UnifiedFontCatalog;
  queryLocalSystemFonts(): Promise<T.UnifiedFontDescriptor[]>;
}

function resolveUploadContentType(blob: Blob): string {
  const raw = (blob.type || "").split(";")[0]?.trim().toLowerCase() ?? "";
  return ALLOWED_UPLOAD_CONTENT_TYPES.has(raw) ? raw : "application/octet-stream";
}

function jsonRequest(method: "POST" | "PUT", payload: unknown, signal?: AbortSignal): RequestInit {
  return {
    method,
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(payload),
    ...(signal ? { signal } : {}),
  };
}

function assertMutableEditorKind(kind: T.EditorKind): T.EditorKind {
  if (!MUTABLE_EDITOR_KINDS.has(kind)) throw new Error(t("host.error.requestFailed"));
  return kind;
}

function assertFilterEditorKind(kind: T.EditorKindFilter): T.EditorKindFilter {
  if (!FILTER_EDITOR_KINDS.has(kind)) throw new Error(t("host.error.requestFailed"));
  return kind;
}

function assertNonEmptyId(id: string, errorKey: string): string {
  const trimmed = id.trim();
  if (!trimmed) throw new Error(t(errorKey));
  return trimmed;
}

/** Creates the full API client for the unified editor host layer. */
export function createUnifiedHostApiClient(
  bridge: T.UnifiedEditorHostBridge,
  options: UnifiedHostApiClientOptions = {},
): UnifiedHostApiClient {
  const staticAssetBasePath = resolveStaticAssetBasePath(
    options.staticAssetBasePath ?? bridge.staticAssetBasePath,
    options.moduleUrl,
  );
  const fetchStaticAssetText = createStaticAssetTextFetcher({
    bridge,
    ...(options.fetchImpl ? { fetchImpl: options.fetchImpl } : {}),
    ...(options.onUnauthorized ? { onUnauthorized: options.onUnauthorized } : {}),
  });

  let barcodeCatalogPromise: Promise<T.BarcodeCatalogResponse> | null = null;
  let labelTypeCatalogPromise: Promise<T.LabelTypeCatalogResponse> | null = null;
  let supplyCatalogPromise: Promise<T.SupplyCatalogResponse> | null = null;

  async function requestJson<R>(path: string, init?: RequestInit): Promise<R> {
    try {
      return await bridge.api<R>(path, init);
    } catch (error) {
      if (isAuthError(error)) options.onUnauthorized?.();
      throw error;
    }
  }

  async function requestBinary(path: string, init?: RequestInit): Promise<Blob> {
    try {
      return await bridge.apiBinary(path, init);
    } catch (error) {
      if (isAuthError(error)) options.onUnauthorized?.();
      throw error;
    }
  }

  function cachedGet<R>(
    current: Promise<R> | null,
    assign: (next: Promise<R> | null) => void,
    path: string,
    force?: boolean,
  ): Promise<R> {
    if (!force && current) return current;
    const req = requestJson<R>(path).catch((error) => {
      assign(null);
      throw error;
    });
    assign(req);
    return req;
  }

  const platformFontsApi = createPlatformFontsApi({ requestJson, requestBinary });

  return {
    staticAssetBasePath,
    fetchStaticAssetText,
    ...platformFontsApi,

    clearCatalogCaches() {
      barcodeCatalogPromise = null;
      labelTypeCatalogPromise = null;
      supplyCatalogPromise = null;
    },

    async uploadAsset(file, reqOptions) {
      if (file.size <= 0) throw new Error(t("host.error.assetEmpty"));
      if (file.size > MAX_ASSET_UPLOAD_BYTES) throw new Error(t("host.error.assetTooLarge"));
      return requestJson<T.UploadedAssetSummary>("/api/editor/assets", {
        method: "POST",
        headers: { "Content-Type": resolveUploadContentType(file) },
        body: file,
        ...(reqOptions?.signal ? { signal: reqOptions.signal } : {}),
      });
    },

    async fetchAssetBlob(assetId, signal) {
      if (!isValidAssetId(assetId)) throw new Error(t("host.error.assetIdInvalid"));
      return requestBinary(
        `/api/editor/assets/${encodeURIComponent(assetId)}`,
        signal ? { signal } : undefined,
      );
    },

    async deleteAsset(assetId) {
      if (!isValidAssetId(assetId)) throw new Error(t("host.error.assetIdInvalid"));
      await requestJson<null>(`/api/editor/assets/${encodeURIComponent(assetId)}`, {
        method: "DELETE",
      });
    },

    async listTemplates(editorKind = "all") {
      const filter = assertFilterEditorKind(editorKind);
      const list = await requestJson<T.UnifiedTemplateListItem[]>(
        `/api/templates?editor_kind=${encodeURIComponent(filter)}`,
      );
      return Array.isArray(list) ? list : [];
    },

    async getTemplate<TDoc = unknown>(id: string, editorKind: T.EditorKindFilter = "all") {
      const validId = assertNonEmptyId(id, "host.error.templateIdInvalid");
      const filter = assertFilterEditorKind(editorKind);
      return requestJson<T.UnifiedTemplateRecord<TDoc>>(
        `/api/templates/${encodeURIComponent(validId)}?editor_kind=${encodeURIComponent(filter)}`,
      );
    },

    async createTemplate(name, document) {
      return requestJson<T.UnifiedTemplateRecord<UnifiedDocument>>(
        "/api/templates?editor_kind=unified",
        jsonRequest("POST", { name, document, editor_kind: "unified" }),
      );
    },

    async updateTemplate(id, name, document, revision) {
      const validId = assertNonEmptyId(id, "host.error.templateIdInvalid");
      return requestJson<T.UnifiedTemplateRecord<UnifiedDocument>>(
        `/api/templates/${encodeURIComponent(validId)}?editor_kind=unified`,
        jsonRequest("PUT", { name, document, revision, editor_kind: "unified" }),
      );
    },

    async deleteTemplate(id, revision, editorKind = "unified") {
      const validId = assertNonEmptyId(id, "host.error.templateIdInvalid");
      const kind = assertMutableEditorKind(editorKind);
      await requestJson<null>(
        `/api/templates/${encodeURIComponent(validId)}?revision=${encodeURIComponent(String(revision))}&editor_kind=${encodeURIComponent(kind)}`,
        { method: "DELETE" },
      );
    },

    async listDrafts(editorKind = "all") {
      const filter = assertFilterEditorKind(editorKind);
      const list = await requestJson<T.UnifiedDraftListItem[]>(
        `/api/drafts?editor_kind=${encodeURIComponent(filter)}`,
      );
      return Array.isArray(list) ? list : [];
    },

    async getDraft<TSnapshot = T.RawUnifiedDraftSnapshot>(
      id: string,
      editorKind: T.EditorKindFilter = "all",
    ) {
      if (!isValidUuid(id)) throw new Error(t("host.error.draftIdInvalid"));
      const filter = assertFilterEditorKind(editorKind);
      return requestJson<T.UnifiedDraftRecord<TSnapshot>>(
        `/api/drafts/${encodeURIComponent(id)}?editor_kind=${encodeURIComponent(filter)}`,
      );
    },

    async saveDraft(id, input) {
      if (!isValidUuid(id)) throw new Error(t("host.error.draftIdInvalid"));
      return requestJson<T.UnifiedDraftRecord<T.UnifiedDraftSnapshot>>(
        `/api/drafts/${encodeURIComponent(id)}?editor_kind=unified`,
        jsonRequest("PUT", {
          name: input.name,
          snapshot: input.snapshot,
          revision: input.revision,
          editor_kind: "unified",
        }),
      );
    },

    async deleteDraft(id, revision, editorKind = "unified") {
      if (!isValidUuid(id)) throw new Error(t("host.error.draftIdInvalid"));
      const kind = assertMutableEditorKind(editorKind);
      await requestJson<null>(
        `/api/drafts/${encodeURIComponent(id)}?revision=${encodeURIComponent(String(revision))}&editor_kind=${encodeURIComponent(kind)}`,
        { method: "DELETE" },
      );
    },

    getBarcodeCatalog(reqOptions) {
      return cachedGet(
        barcodeCatalogPromise,
        (next) => {
          barcodeCatalogPromise = next;
        },
        "/api/barcodes",
        reqOptions?.force,
      );
    },

    generateBarcode(input, reqOptions) {
      return requestJson<T.BarcodeGenerateResponse>(
        "/api/barcodes",
        jsonRequest("POST", input, reqOptions?.signal),
      );
    },

    decodeBarcode(payloadBase64, reqOptions) {
      return requestJson<T.BarcodeDecodeResponse>(
        "/api/barcodes/decode",
        jsonRequest("POST", { payload_base64: payloadBase64 }, reqOptions?.signal),
      );
    },

    getLabelTypeCatalog(reqOptions) {
      return cachedGet(
        labelTypeCatalogPromise,
        (next) => {
          labelTypeCatalogPromise = next;
        },
        "/api/label-types",
        reqOptions?.force,
      );
    },

    getSupplyCatalog(reqOptions) {
      return cachedGet(
        supplyCatalogPromise,
        (next) => {
          supplyCatalogPromise = next;
        },
        "/api/supplies",
        reqOptions?.force,
      );
    },

    getPrinterMedia(printerId) {
      const validId = assertNonEmptyId(printerId, "host.error.printerRequired");
      return requestJson<T.PrinterMediaResponse>(
        `/api/printers/${encodeURIComponent(validId)}/media`,
      );
    },

    async listDatasets() {
      const list = await requestJson<T.UnifiedDatasetListItem[]>("/api/datasets");
      return Array.isArray(list) ? list : [];
    },

    getDataset(id) {
      const validId = assertNonEmptyId(id, "host.error.requestFailed");
      return requestJson<T.UnifiedDatasetRecord>(`/api/datasets/${encodeURIComponent(validId)}`);
    },

    createDataset(name, data) {
      return requestJson<T.UnifiedDatasetRecord>(
        "/api/datasets",
        jsonRequest("POST", { name, data }),
      );
    },

    updateDataset(id, name, data, revision) {
      const validId = assertNonEmptyId(id, "host.error.requestFailed");
      return requestJson<T.UnifiedDatasetRecord>(
        `/api/datasets/${encodeURIComponent(validId)}`,
        jsonRequest("PUT", { name, data, revision }),
      );
    },

    async deleteDataset(id, revision) {
      const validId = assertNonEmptyId(id, "host.error.requestFailed");
      await requestJson<null>(
        `/api/datasets/${encodeURIComponent(validId)}?revision=${encodeURIComponent(String(revision))}`,
        { method: "DELETE" },
      );
    },

    importDataFile(input, reqOptions) {
      return requestJson<T.DataImportResponse>(
        "/api/data/import",
        jsonRequest("POST", input, reqOptions?.signal),
      );
    },

    exportDatasetXlsx(input) {
      return requestJson<T.ExportXlsxResponse>("/api/data/export-xlsx", jsonRequest("POST", input));
    },

    exportDatasetCsv(input) {
      return requestJson<T.ExportCsvResponse>("/api/data/export-csv", jsonRequest("POST", input));
    },

    identifyLabelFile(input, reqOptions) {
      return requestJson<T.LabelIdentifyResponse>(
        "/api/labels/identify",
        jsonRequest("POST", input, reqOptions?.signal),
      );
    },

    convertMonochromeImage(input, reqOptions) {
      return requestJson<T.MonochromeConvertResponse>(
        "/api/images/monochrome",
        jsonRequest("POST", input, reqOptions?.signal),
      );
    },

    exportPdf(input) {
      return requestJson<T.ExportPdfResponse>(
        "/api/export/pdf",
        jsonRequest("POST", {
          pages: input.pages,
          title: input.title ?? "",
          color_mode: input.color_mode ?? "color",
          ...(input.label_shape !== undefined ? { label_shape: input.label_shape } : {}),
          ...(input.orientation !== undefined ? { orientation: input.orientation } : {}),
          ...(input.upright_bitmap !== undefined ? { upright_bitmap: input.upright_bitmap } : {}),
          ...(input.clip_to_shape !== undefined ? { clip_to_shape: input.clip_to_shape } : {}),
          ...(input.draw_outline !== undefined ? { draw_outline: input.draw_outline } : {}),
        }),
      );
    },

    async listPrinters() {
      const list = await requestJson<PrinterSummary[]>("/api/printers");
      return Array.isArray(list) ? list : [];
    },

    getPrintCapabilities(printerId) {
      const validId = assertNonEmptyId(printerId, "host.error.printerRequired");
      return requestJson<T.PrinterPrintCapabilities>(
        `/api/printers/${encodeURIComponent(validId)}/print-capabilities`,
      );
    },

    setPrinterRollMediaKind(printerId, rollMediaKind) {
      const validId = assertNonEmptyId(printerId, "host.error.printerRequired");
      return requestJson<PrinterSummary>(
        `/api/printers/${encodeURIComponent(validId)}/roll-kind`,
        jsonRequest("PUT", { roll_media_kind: rollMediaKind }),
      );
    },

    proposePrintConfiguration(printerId, input) {
      const validId = assertNonEmptyId(printerId, "host.error.printerRequired");
      return requestJson<T.PrintConfigurationProposal>(
        `/api/printers/${encodeURIComponent(validId)}/print-configuration`,
        jsonRequest("POST", input),
      );
    },

    matchDesign(input) {
      return requestJson<T.MatchDesignResponse>(
        "/api/print/match-design",
        jsonRequest("POST", input),
      );
    },

    previewPrint(input) {
      return requestJson<T.UnifiedPrintPreviewResponse>(
        "/api/print/preview",
        jsonRequest("POST", input),
      );
    },

    submitNativeJob(input) {
      return requestJson<T.UnifiedNativePrintJobResponse>(
        "/api/jobs/native",
        jsonRequest("POST", input),
      );
    },

    submitBatchJobs(input) {
      return requestJson<T.BatchPrintJobResponse>("/api/jobs/batch", jsonRequest("POST", input));
    },

    getJobRecoveryOptions(jobId, resumeFromPage) {
      const validId = assertNonEmptyId(jobId, "host.error.requestFailed");
      const query =
        typeof resumeFromPage === "number" &&
        Number.isSafeInteger(resumeFromPage) &&
        resumeFromPage >= 1
          ? `?resume_from_page=${encodeURIComponent(String(resumeFromPage))}`
          : "";
      return requestJson<T.JobRecoveryOptionsResponse>(
        `/api/jobs/${encodeURIComponent(validId)}/recovery${query}`,
      );
    },

    recoverJob(jobId, input) {
      const validId = assertNonEmptyId(jobId, "host.error.requestFailed");
      return requestJson<T.RecoverJobResponse>(
        `/api/jobs/${encodeURIComponent(validId)}/recover`,
        jsonRequest("POST", input),
      );
    },

    resolveJob(jobId, input) {
      const validId = assertNonEmptyId(jobId, "host.error.requestFailed");
      return requestJson<T.UnifiedJobRecord>(
        `/api/jobs/${encodeURIComponent(validId)}/resolve`,
        jsonRequest("POST", input),
      );
    },

    getFontCatalog() {
      const presets: T.UnifiedFontDescriptor[] = getAvailablePresetFonts().map((preset) => ({
        family: preset.family,
        label: preset.label,
        category: preset.category,
        source: "preset",
      }));
      const custom: T.UnifiedFontDescriptor[] = (bridge.getCustomFonts?.() ?? []).map((item) => ({
        ...item,
        source: item.source ?? "custom",
      }));
      return {
        presets,
        recent: getRecentFonts(),
        custom,
        localFontAccessSupported: isLocalFontAccessSupported(),
      };
    },

    async queryLocalSystemFonts() {
      const families = await querySystemFonts();
      return families.map((family) => ({
        family,
        label: fontDisplayName(family),
        category: fontCategory(family),
        source: "local",
      }));
    },
  };
}
