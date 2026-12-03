/**
 * Lazy migration of legacy v1 inline base64 data-URL images (`inline_source` / `inline_original`)
 * to content-addressed backend image assets (`POST /api/editor/assets` -> `asset_id`).
 *
 * Opening legacy monochrome templates performs zero writes; migration runs only on the first
 * explicit save, draft save, or image edit, replacing `inline_source` with `asset_id`,
 * populating `natural_width`/`natural_height`, and clearing inline strings.
 */
import { t } from "../i18n/index.ts";
import {
  type UnifiedDocument,
  type UnifiedImageObject,
  type UnifiedTableCellImage,
  validateUnifiedDocument,
} from "../model/index.ts";
import {
  cloneUnifiedDocument,
  deserializeUnifiedDocument,
  type UnifiedEditorStoreApi,
} from "../store/index.ts";
import type { UploadedAssetSummary } from "./bridge.ts";
import {
  base64ToBytes,
  isValidAssetId,
  MAX_ASSET_UPLOAD_BYTES,
  normalizeResourceName,
} from "./encoding.ts";
import type { UnifiedHostApiClient } from "./unified-api-client.ts";
import type {
  EditorKind,
  UnifiedActiveTemplateRef,
  UnifiedTemplateRecord,
} from "./unified-host-types.ts";

const INLINE_IMAGE_DATA_URL_RE =
  /^data:(image\/(?:png|jpeg|webp|gif|bmp|tiff));base64,([A-Za-z0-9+/=\s]+)$/i;

export type AssetBlobUploader = (
  file: Blob,
  options?: { readonly signal?: AbortSignal },
) => Promise<UploadedAssetSummary>;

export interface MigratedObjectImagePatch {
  readonly objectId: string;
  readonly expectedInlineSource: string | null;
  readonly assetId: string;
  readonly naturalWidth: number;
  readonly naturalHeight: number;
}

export interface MigratedTableCellImagePatch {
  readonly tableId: string;
  readonly row: number;
  readonly col: number;
  readonly expectedInlineSource: string | null;
  readonly assetId: string;
}

export interface InlineAssetMigrationResult {
  readonly document: UnifiedDocument;
  readonly migratedCount: number;
  readonly uploadedCount: number;
  readonly objectPatches: readonly MigratedObjectImagePatch[];
  readonly tableCellPatches: readonly MigratedTableCellImagePatch[];
}

export interface InlineAssetMigratorOptions {
  readonly uploadAsset: AssetBlobUploader;
  /** Optional upper bound for decoded image bytes (defaults to backend 10 MiB limit). */
  readonly maxBytes?: number;
}

export interface InlineAssetMigrator {
  hasInlineImages(doc: UnifiedDocument): boolean;
  countInlineImages(doc: UnifiedDocument): number;
  migrateDocument(
    doc: UnifiedDocument,
    options?: { readonly signal?: AbortSignal },
  ): Promise<InlineAssetMigrationResult>;
  migrateObject(
    doc: UnifiedDocument,
    objectId: string,
    options?: { readonly signal?: AbortSignal },
  ): Promise<InlineAssetMigrationResult>;
  clearCache(): void;
}

export interface DecodedInlineImage {
  readonly mimeType: string;
  readonly blob: Blob;
  readonly byteLength: number;
}

function hasNonEmptyString(value: string | null | undefined): value is string {
  return typeof value === "string" && value.length > 0;
}

function objectNeedsMigration(obj: UnifiedImageObject): boolean {
  return hasNonEmptyString(obj.inline_source) || hasNonEmptyString(obj.inline_original);
}

function cellImageNeedsMigration(img: UnifiedTableCellImage | undefined): boolean {
  if (!img) return false;
  return hasNonEmptyString(img.inline_source) || hasNonEmptyString(img.inline_original);
}

/** Pure check: whether a unified document still carries any inline base64 image payloads. */
export function hasInlineImages(doc: UnifiedDocument): boolean {
  for (const obj of doc.objects) {
    if (obj.type === "image" && objectNeedsMigration(obj)) {
      return true;
    }
  }
  for (const table of doc.table_groups) {
    for (const cell of table.cells) {
      if (cell.kind === "image" && cellImageNeedsMigration(cell.image)) {
        return true;
      }
    }
  }
  return false;
}

/** Counts image objects and image table cells containing inline base64 data. */
export function countInlineImages(doc: UnifiedDocument): number {
  let count = 0;
  for (const obj of doc.objects) {
    if (obj.type === "image" && objectNeedsMigration(obj)) {
      count += 1;
    }
  }
  for (const table of doc.table_groups) {
    for (const cell of table.cells) {
      if (cell.kind === "image" && cellImageNeedsMigration(cell.image)) {
        count += 1;
      }
    }
  }
  return count;
}

/**
 * Decodes a validated `data:image/...;base64,...` inline string into a binary `Blob`
 * suitable for `POST /api/editor/assets`.
 */
export function decodeInlineImageDataUrl(
  dataUrl: string,
  maxBytes: number = MAX_ASSET_UPLOAD_BYTES,
): DecodedInlineImage {
  const match = INLINE_IMAGE_DATA_URL_RE.exec(dataUrl.trim());
  if (!match?.[1] || !match[2]) {
    throw new Error(t("host.error.assetIdInvalid"));
  }
  const mimeType = match[1].toLowerCase();
  const base64Body = match[2].replace(/\s+/g, "");
  if (base64Body.length === 0) {
    throw new Error(t("host.error.assetEmpty"));
  }
  let bytes: Uint8Array<ArrayBuffer>;
  try {
    bytes = base64ToBytes(base64Body);
  } catch {
    throw new Error(t("host.error.assetIdInvalid"));
  }
  if (bytes.byteLength === 0) {
    throw new Error(t("host.error.assetEmpty"));
  }
  if (bytes.byteLength > maxBytes) {
    throw new Error(t("host.error.assetTooLarge"));
  }
  return {
    mimeType,
    blob: new Blob([bytes], { type: mimeType }),
    byteLength: bytes.byteLength,
  };
}

/**
 * Applies completed lazy inline-asset patches back to the live unified store without adding
 * an extra undo history entry or triggering another autosave cycle. Guards against stale
 * writes if the user replaced an image while its upload was in flight.
 */
export function applyInlineMigrationToStore(
  store: UnifiedEditorStoreApi,
  result: InlineAssetMigrationResult,
): boolean {
  if (result.objectPatches.length === 0 && result.tableCellPatches.length === 0) {
    return false;
  }

  const current = store.getState().document;
  const objPatchMap = new Map(result.objectPatches.map((p) => [p.objectId, p]));
  const cellPatchMap = new Map(
    result.tableCellPatches.map((p) => [`${p.tableId}:${String(p.row)}:${String(p.col)}`, p]),
  );

  let changed = false;
  const nextObjects = current.objects.map((obj) => {
    if (obj.type !== "image") return obj;
    const patch = objPatchMap.get(obj.id);
    if (!patch) return obj;
    const currentInline = obj.inline_source ?? null;
    if (currentInline !== patch.expectedInlineSource) return obj;
    if (
      obj.asset_id === patch.assetId &&
      obj.inline_source == null &&
      obj.inline_original == null &&
      obj.natural_width === patch.naturalWidth &&
      obj.natural_height === patch.naturalHeight
    ) {
      return obj;
    }
    changed = true;
    return {
      ...obj,
      asset_id: patch.assetId,
      inline_source: null,
      inline_original: null,
      natural_width: patch.naturalWidth,
      natural_height: patch.naturalHeight,
    };
  });

  const nextTables = current.table_groups.map((table) => {
    let tableChanged = false;
    const nextCells = table.cells.map((cell) => {
      if (cell.kind !== "image" || !cell.image) return cell;
      const patch = cellPatchMap.get(`${table.id}:${String(cell.row)}:${String(cell.col)}`);
      if (!patch) return cell;
      const currentInline = cell.image.inline_source ?? null;
      if (currentInline !== patch.expectedInlineSource) return cell;
      if (
        cell.image.asset_id === patch.assetId &&
        cell.image.inline_source == null &&
        cell.image.inline_original == null
      ) {
        return cell;
      }
      tableChanged = true;
      changed = true;
      return {
        ...cell,
        image: {
          ...cell.image,
          asset_id: patch.assetId,
          inline_source: null,
          inline_original: null,
        },
      };
    });
    return tableChanged ? { ...table, cells: nextCells } : table;
  });

  if (!changed) return false;

  const nextDocument: UnifiedDocument = {
    ...current,
    objects: nextObjects,
    table_groups: nextTables,
  };
  store.setState({ document: nextDocument });
  return true;
}

/**
 * Creates a reusable lazy inline-asset migrator with in-memory deduplication for identical
 * data URLs so repeated copies or retries do not re-upload the same payload.
 */
export function createInlineAssetMigrator(
  options: InlineAssetMigratorOptions,
): InlineAssetMigrator {
  const maxBytes = options.maxBytes ?? MAX_ASSET_UPLOAD_BYTES;
  const uploadedCache = new Map<string, UploadedAssetSummary>();
  const inflightUploads = new Map<string, Promise<UploadedAssetSummary>>();

  async function ensureUploaded(
    inlineSource: string,
    signal?: AbortSignal,
  ): Promise<{ readonly summary: UploadedAssetSummary; readonly freshlyUploaded: boolean }> {
    const cached = uploadedCache.get(inlineSource);
    if (cached) {
      return { summary: cached, freshlyUploaded: false };
    }

    const decoded = decodeInlineImageDataUrl(inlineSource, maxBytes);
    let pending = inflightUploads.get(inlineSource);
    let created = false;
    if (!pending) {
      created = true;
      pending = options
        .uploadAsset(decoded.blob, signal ? { signal } : undefined)
        .then((summary) => {
          if (!summary || !isValidAssetId(summary.asset_id)) {
            throw new Error(t("host.error.assetIdInvalid"));
          }
          uploadedCache.set(inlineSource, summary);
          return summary;
        })
        .finally(() => {
          inflightUploads.delete(inlineSource);
        });
      inflightUploads.set(inlineSource, pending);
    }

    const summary = await pending;
    return { summary, freshlyUploaded: created };
  }

  async function migrateTargets(
    doc: UnifiedDocument,
    targetObjectId: string | null,
    signal?: AbortSignal,
  ): Promise<InlineAssetMigrationResult> {
    if (!hasInlineImages(doc)) {
      return {
        document: doc,
        migratedCount: 0,
        uploadedCount: 0,
        objectPatches: [],
        tableCellPatches: [],
      };
    }

    const nextDoc = cloneUnifiedDocument(doc);
    const objectPatches: MigratedObjectImagePatch[] = [];
    const tableCellPatches: MigratedTableCellImagePatch[] = [];
    let uploadedCount = 0;

    for (const obj of nextDoc.objects) {
      if (obj.type !== "image") continue;
      if (targetObjectId !== null && obj.id !== targetObjectId) continue;
      if (!objectNeedsMigration(obj)) continue;

      const expectedInlineSource = obj.inline_source ?? null;
      if (obj.asset_id && isValidAssetId(obj.asset_id)) {
        obj.inline_source = null;
        obj.inline_original = null;
        objectPatches.push({
          objectId: obj.id,
          expectedInlineSource,
          assetId: obj.asset_id,
          naturalWidth: obj.natural_width > 0 ? obj.natural_width : 1,
          naturalHeight: obj.natural_height > 0 ? obj.natural_height : 1,
        });
        continue;
      }

      const rawInline = hasNonEmptyString(obj.inline_source)
        ? obj.inline_source
        : hasNonEmptyString(obj.inline_original)
          ? obj.inline_original
          : null;
      if (!rawInline) {
        throw new Error(t("host.error.assetIdInvalid"));
      }

      const { summary, freshlyUploaded } = await ensureUploaded(rawInline, signal);
      if (freshlyUploaded) uploadedCount += 1;

      const naturalWidth =
        summary.width > 0 ? summary.width : obj.natural_width > 0 ? obj.natural_width : 1;
      const naturalHeight =
        summary.height > 0 ? summary.height : obj.natural_height > 0 ? obj.natural_height : 1;

      obj.asset_id = summary.asset_id;
      obj.inline_source = null;
      obj.inline_original = null;
      obj.natural_width = naturalWidth;
      obj.natural_height = naturalHeight;

      objectPatches.push({
        objectId: obj.id,
        expectedInlineSource,
        assetId: summary.asset_id,
        naturalWidth,
        naturalHeight,
      });
    }

    if (targetObjectId === null) {
      for (const table of nextDoc.table_groups) {
        for (const cell of table.cells) {
          if (cell.kind !== "image" || !cell.image || !cellImageNeedsMigration(cell.image)) {
            continue;
          }
          const img = cell.image;
          const expectedInlineSource = img.inline_source ?? null;
          if (img.asset_id && isValidAssetId(img.asset_id)) {
            img.inline_source = null;
            img.inline_original = null;
            tableCellPatches.push({
              tableId: table.id,
              row: cell.row,
              col: cell.col,
              expectedInlineSource,
              assetId: img.asset_id,
            });
            continue;
          }

          const rawInline = hasNonEmptyString(img.inline_source)
            ? img.inline_source
            : hasNonEmptyString(img.inline_original)
              ? img.inline_original
              : null;
          if (!rawInline) {
            throw new Error(t("host.error.assetIdInvalid"));
          }

          const { summary, freshlyUploaded } = await ensureUploaded(rawInline, signal);
          if (freshlyUploaded) uploadedCount += 1;

          img.asset_id = summary.asset_id;
          img.inline_source = null;
          img.inline_original = null;

          tableCellPatches.push({
            tableId: table.id,
            row: cell.row,
            col: cell.col,
            expectedInlineSource,
            assetId: summary.asset_id,
          });
        }
      }
    }

    const migratedCount = objectPatches.length + tableCellPatches.length;
    return {
      document: migratedCount > 0 ? nextDoc : doc,
      migratedCount,
      uploadedCount,
      objectPatches,
      tableCellPatches,
    };
  }

  return {
    hasInlineImages,
    countInlineImages,
    migrateDocument(doc, migrateOptions) {
      return migrateTargets(doc, null, migrateOptions?.signal);
    },
    migrateObject(doc, objectId, migrateOptions) {
      return migrateTargets(doc, objectId, migrateOptions?.signal);
    },
    clearCache() {
      uploadedCache.clear();
      inflightUploads.clear();
    },
  };
}

function resolveTemplateEditorKind(rawKind: unknown, migratedFrom: 1 | 2 | 3): EditorKind {
  if (rawKind === "mono" || rawKind === "color" || rawKind === "unified") {
    return rawKind;
  }
  if (migratedFrom === 1) return "mono";
  if (migratedFrom === 2) return "color";
  return "unified";
}

export interface OpenUnifiedTemplateOptions {
  readonly apiClient: UnifiedHostApiClient;
  readonly store: UnifiedEditorStoreApi;
  readonly id: string;
  readonly setDocumentName?: (name: string) => void;
  readonly setActiveTemplate?: (tpl: UnifiedActiveTemplateRef | null) => void;
  readonly onOpened?: () => void;
}

export interface OpenUnifiedTemplateResult {
  readonly record: UnifiedTemplateRecord<unknown>;
  readonly document: UnifiedDocument;
  readonly activeTemplate: UnifiedActiveTemplateRef;
  readonly migratedFrom: 1 | 2 | 3;
  readonly hasInlineImages: boolean;
}

/**
 * Opens a v1/v2/v3 template via `GET /api/templates/{id}?editor_kind=all` and loads it via
 * store `loadDocument`. Performs zero write requests even when `inline_source` exists.
 */
export async function openUnifiedTemplate(
  options: OpenUnifiedTemplateOptions,
): Promise<OpenUnifiedTemplateResult> {
  const record = await options.apiClient.getTemplate<unknown>(options.id, "all");
  const parsed = deserializeUnifiedDocument(record.document);
  if (!parsed.ok) {
    throw new Error(t("host.error.templateRestoreInvalid"));
  }
  const loaded = options.store.getState().loadDocument(record.document);
  if (!loaded.ok) {
    throw new Error(t("host.error.templateRestoreInvalid"));
  }
  const name = normalizeResourceName(record.name);
  const activeTemplate: UnifiedActiveTemplateRef = {
    id: record.id,
    name,
    revision: record.revision,
    editorKind: resolveTemplateEditorKind(record.editor_kind, parsed.migratedFrom),
    schemaVersion: parsed.migratedFrom,
  };
  if (options.setDocumentName) {
    options.setDocumentName(name);
  } else {
    options.store.getState().setDocumentName(name);
  }
  options.setActiveTemplate?.(activeTemplate);
  options.onOpened?.();
  return {
    record,
    document: loaded.value,
    activeTemplate,
    migratedFrom: parsed.migratedFrom,
    hasInlineImages: hasInlineImages(loaded.value),
  };
}

export interface SaveUnifiedTemplateOptions {
  readonly apiClient: UnifiedHostApiClient;
  readonly store: UnifiedEditorStoreApi;
  readonly inlineMigrator?: InlineAssetMigrator;
  readonly name?: string;
  readonly activeTemplate?: UnifiedActiveTemplateRef | null;
  readonly saveAsCopy?: boolean;
  readonly setDocumentName?: (name: string) => void;
  readonly setActiveTemplate?: (tpl: UnifiedActiveTemplateRef | null) => void;
  readonly signal?: AbortSignal;
}

export interface SaveUnifiedTemplateResult {
  readonly record: UnifiedTemplateRecord<UnifiedDocument>;
  readonly document: UnifiedDocument;
  readonly activeTemplate: UnifiedActiveTemplateRef;
  readonly migration: InlineAssetMigrationResult;
  readonly upgradedFromLegacy: boolean;
}

/**
 * Lazily uploads `inline_source` images to `/api/editor/assets`, clears inline strings, and saves
 * the v3 template via `PUT /api/templates/{id}?editor_kind=unified` (including atomic in-place
 * upgrade of legacy templates) or `POST /api/templates?editor_kind=unified`.
 */
export async function saveUnifiedTemplate(
  options: SaveUnifiedTemplateOptions,
): Promise<SaveUnifiedTemplateResult> {
  const migrator =
    options.inlineMigrator ??
    createInlineAssetMigrator({
      uploadAsset: (file, opts) => options.apiClient.uploadAsset(file, opts),
    });

  const migration = await migrator.migrateDocument(
    options.store.getState().document,
    options.signal ? { signal: options.signal } : undefined,
  );
  if (migration.migratedCount > 0) {
    applyInlineMigrationToStore(options.store, migration);
  }

  const docToSave = cloneUnifiedDocument(migration.document);
  if (!validateUnifiedDocument(docToSave).valid) {
    throw new Error(t("host.error.documentInvalid"));
  }

  const targetName = normalizeResourceName(options.name ?? options.store.getState().documentName);
  const targetTemplate = options.saveAsCopy ? null : (options.activeTemplate ?? null);
  const upgradedFromLegacy = targetTemplate !== null && targetTemplate.editorKind !== "unified";

  const record = targetTemplate
    ? await options.apiClient.updateTemplate(
        targetTemplate.id,
        targetName,
        docToSave,
        targetTemplate.revision,
      )
    : await options.apiClient.createTemplate(targetName, docToSave);

  const nextActiveTemplate: UnifiedActiveTemplateRef = {
    id: record.id,
    name: normalizeResourceName(record.name),
    revision: record.revision,
    editorKind: "unified",
    schemaVersion: 3,
  };

  if (options.setDocumentName) {
    options.setDocumentName(nextActiveTemplate.name);
  } else {
    options.store.getState().setDocumentName(nextActiveTemplate.name);
  }
  options.setActiveTemplate?.(nextActiveTemplate);
  options.store.getState().markSaved();

  return {
    record,
    document: docToSave,
    activeTemplate: nextActiveTemplate,
    migration,
    upgradedFromLegacy,
  };
}
