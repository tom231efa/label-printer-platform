/**
 * Pure snapshot construction, signature hashing, and sessionStorage recovery helpers
 * extracted from `unified-draft-manager.ts`.
 */
import { t } from "../i18n/index.ts";
import { stableStringify, type UnifiedDocument, validateUnifiedDocument } from "../model/index.ts";
import {
  evaluateDataView,
  type MonoDataFilter,
  type MonoDataset,
  type MonoDataViewSpec,
} from "../shared-mono/editor-data-model.ts";
import {
  cloneUnifiedDocument,
  deserializeUnifiedDocument,
  serializeUnifiedDocument,
  type TextSizeMeasureOptions,
} from "../store/index.ts";
import { normalizeResourceName, utf8ByteLength } from "./encoding.ts";
import type * as T from "./unified-host-types.ts";

export const UNIFIED_LOCAL_RECOVERY_STORAGE_KEY = "lp.unified-editor.session-backup.v2";
export const MAX_UNIFIED_DRAFT_JSON_BYTES = 24 * 1024 * 1024;

export function isEditorKind(value: unknown): value is T.EditorKind {
  return value === "mono" || value === "color" || value === "unified";
}

export function resolveSourceEditorKind(
  recordKind: unknown,
  migratedFrom: 1 | 2 | 3,
): T.EditorKind {
  if (isEditorKind(recordKind)) return recordKind;
  return migratedFrom === 1 ? "mono" : migratedFrom === 2 ? "color" : "unified";
}

export function cloneJson<V>(value: V): V {
  return JSON.parse(JSON.stringify(value)) as V;
}

export function nonNegInt(value: unknown): number {
  return typeof value === "number" && Number.isInteger(value) && value >= 0 ? value : 0;
}

export function normalizeDatasetSnapshot(
  raw: T.UnifiedDraftDatasetSnapshot | T.ActiveDatasetSnapshot | null | undefined,
): T.ActiveDatasetSnapshot | null {
  if (!raw || typeof raw !== "object" || !raw.data || !Array.isArray(raw.data.columns)) {
    return null;
  }
  return {
    id: typeof raw.id === "string" ? raw.id : null,
    revision: typeof raw.revision === "number" ? raw.revision : null,
    name: typeof raw.name === "string" ? raw.name : "",
    data: cloneJson(raw.data),
  };
}

export function removeUnifiedStorageBackup(storage: T.StorageLike | null): void {
  if (!storage) return;
  try {
    storage.removeItem(UNIFIED_LOCAL_RECOVERY_STORAGE_KEY);
  } catch {
    // Ignore storage access failures.
  }
}

export function readUnifiedStorageBackup(
  storage: T.StorageLike | null,
): T.UnifiedLocalRecoveryPayload | null {
  if (!storage) return null;
  try {
    const raw = storage.getItem(UNIFIED_LOCAL_RECOVERY_STORAGE_KEY);
    if (!raw) return null;
    const parsed = JSON.parse(raw) as Partial<T.UnifiedLocalRecoveryPayload> & {
      readonly version?: number;
    };
    const deserialized =
      (parsed?.version === 2 || parsed?.version === 1) && typeof parsed.name === "string"
        ? deserializeUnifiedDocument(parsed.document)
        : null;
    if (!deserialized?.ok) {
      removeUnifiedStorageBackup(storage);
      return null;
    }
    const tpl =
      parsed.template &&
      typeof parsed.template.id === "string" &&
      typeof parsed.template.revision === "number"
        ? {
            id: parsed.template.id,
            revision: parsed.template.revision,
            ...(isEditorKind(parsed.template.editorKind)
              ? { editorKind: parsed.template.editorKind }
              : {}),
          }
        : null;
    return {
      version: 2,
      savedAt: typeof parsed.savedAt === "number" ? parsed.savedAt : Date.now(),
      name: normalizeResourceName(parsed.name ?? ""),
      document: deserialized.document,
      draftId: typeof parsed.draftId === "string" ? parsed.draftId : null,
      draftRevision: nonNegInt(parsed.draftRevision),
      template: tpl,
      printerId: typeof parsed.printerId === "string" ? parsed.printerId : null,
      dataset: normalizeDatasetSnapshot(parsed.dataset),
      dataView:
        parsed.dataView && typeof parsed.dataView === "object" ? cloneJson(parsed.dataView) : null,
      previewRow: nonNegInt(parsed.previewRow),
    };
  } catch {
    removeUnifiedStorageBackup(storage);
    return null;
  }
}

export function writeUnifiedStorageBackup(
  storage: T.StorageLike | null,
  payload: T.UnifiedLocalRecoveryPayload,
): boolean {
  if (!storage) return false;
  try {
    storage.setItem(UNIFIED_LOCAL_RECOVERY_STORAGE_KEY, JSON.stringify(payload));
    return true;
  } catch {
    return false;
  }
}

export function computeDraftSignature(name: string, snapshot: T.UnifiedDraftSnapshot): string {
  const { document, ...rest } = snapshot;
  return stableStringify({
    name: normalizeResourceName(name),
    documentJson: serializeUnifiedDocument(document),
    meta: rest,
  });
}

export interface BuildUnifiedDraftSnapshotParams {
  readonly document: UnifiedDocument;
  readonly documentName: string;
  readonly activeTemplate: T.UnifiedActiveTemplateRef | null;
  readonly dataset: T.ActiveDatasetSnapshot | null;
  readonly dataView: T.DatasetViewState | null;
  readonly previewRow: number;
  readonly printerId: string | null;
  readonly printOptions?: Readonly<Record<string, unknown>>;
}

export function buildUnifiedDraftSnapshot(params: BuildUnifiedDraftSnapshotParams): {
  readonly name: string;
  readonly snapshot: T.UnifiedDraftSnapshot;
  readonly signature: string;
} {
  if (!validateUnifiedDocument(params.document).valid) {
    throw new Error(t("host.error.documentInvalid"));
  }
  const name = normalizeResourceName(params.documentName);
  const tpl = params.activeTemplate;
  const dataset = params.dataset;
  const dataView = params.dataView;
  const printOptions = params.printOptions;
  const snapshot: T.UnifiedDraftSnapshot = {
    document: cloneUnifiedDocument(params.document),
    name,
    template: tpl ? { id: tpl.id, revision: tpl.revision, editor_kind: tpl.editorKind } : null,
    dataset: dataset
      ? {
          id: dataset.id,
          revision: dataset.revision,
          name: dataset.name,
          data: cloneJson(dataset.data),
        }
      : null,
    data_view: dataView ? cloneJson(dataView) : null,
    preview_row: params.previewRow,
    printer_id: params.printerId,
    ...(printOptions ? { print_options: { ...printOptions } } : {}),
  };
  if (utf8ByteLength(JSON.stringify(snapshot)) > MAX_UNIFIED_DRAFT_JSON_BYTES) {
    throw new Error(t("host.error.draftTooLarge"));
  }
  return { name, snapshot, signature: computeDraftSignature(name, snapshot) };
}

/**
 * Resolves the synchronous `TextSizeMeasureOptions` for a restored draft so data-bound text
 * measurement sees the restored dataset row before `loadDocument` runs its initial layout.
 */
export function resolveRestoredTextMeasureContext(
  doc: UnifiedDocument,
  dataset: T.ActiveDatasetSnapshot | null,
  view: T.DatasetViewState | null,
  previewRow: number,
): TextSizeMeasureOptions {
  if (!dataset?.data) {
    return { row: {}, sequence: doc.sequence, index: 0 };
  }
  const spec: MonoDataViewSpec = {
    query: view?.query ?? "",
    filters: (view?.filters ?? []) as unknown as readonly MonoDataFilter[],
    sorts: (view?.sorts ?? []) as unknown as NonNullable<MonoDataViewSpec["sorts"]>,
    ...(view?.search_match_case !== undefined ? { search_match_case: view.search_match_case } : {}),
    ...(view?.search_exact_field !== undefined
      ? { search_exact_field: view.search_exact_field }
      : {}),
  };
  const evaluated = evaluateDataView(dataset.data as unknown as MonoDataset, spec);
  const rows = evaluated.visibleRows;
  const clamped = rows.length > 0 ? Math.max(0, Math.min(previewRow, rows.length - 1)) : 0;
  const active = rows[clamped];
  return {
    row: active ? { ...active.row } : {},
    sequence: doc.sequence,
    index: clamped,
  };
}
