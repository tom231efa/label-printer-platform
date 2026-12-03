/**
 * Unified editor draft lifecycle manager.
 *
 * - Reads v1/v2/v3 drafts via `?editor_kind=all` and auto-migrates via store `loadDocument`.
 * - Opening legacy drafts with `inline_source` triggers zero writes; first save lazily uploads
 *   `inline_source` -> `asset_id` and clears inline strings.
 * - Restoring legacy (`mono`/`color`) drafts detaches the legacy draft ID so edits save as a fresh
 *   `unified` draft (backend `src/drafts.rs` rejects cross-`editor_kind` draft overwrites with 409).
 */
import { t } from "../i18n/index.ts";
import { type UnifiedDocument, validateUnifiedDocument } from "../model/index.ts";
import {
  cloneUnifiedDocument,
  deserializeUnifiedDocument,
  selectUnifiedIsDirty,
  type UnifiedEditorStoreApi,
} from "../store/index.ts";
import {
  formatErrorMessage,
  isAuthError,
  isClientValidationError,
  isConflictError,
} from "./bridge.ts";
import { generateUuid, normalizeResourceName } from "./encoding.ts";
import {
  applyInlineMigrationToStore,
  createInlineAssetMigrator,
  hasInlineImages,
  type InlineAssetMigrator,
} from "./inline-asset-migrator.ts";
import type { UnifiedHostApiClient } from "./unified-api-client.ts";
import {
  buildUnifiedDraftSnapshot,
  cloneJson,
  isEditorKind,
  MAX_UNIFIED_DRAFT_JSON_BYTES,
  nonNegInt,
  normalizeDatasetSnapshot,
  readUnifiedStorageBackup,
  removeUnifiedStorageBackup,
  resolveRestoredTextMeasureContext,
  resolveSourceEditorKind,
  UNIFIED_LOCAL_RECOVERY_STORAGE_KEY,
  writeUnifiedStorageBackup,
} from "./unified-draft-storage.ts";
import type * as T from "./unified-host-types.ts";

export {
  type OpenUnifiedTemplateOptions,
  type OpenUnifiedTemplateResult,
  openUnifiedTemplate,
  type SaveUnifiedTemplateOptions,
  type SaveUnifiedTemplateResult,
  saveUnifiedTemplate,
} from "./inline-asset-migrator.ts";
export { MAX_UNIFIED_DRAFT_JSON_BYTES, UNIFIED_LOCAL_RECOVERY_STORAGE_KEY };

export const UNIFIED_DEFAULT_AUTOSAVE_DELAY_MS = 1500;

interface PendingUnifiedDraftRequest {
  readonly id: string;
  readonly name: string;
  readonly snapshot: T.UnifiedDraftSnapshot;
  readonly revision: number;
  readonly signature: string;
}

export interface UnifiedDraftRestoreResult {
  readonly record: T.UnifiedDraftRecord<T.RawUnifiedDraftSnapshot>;
  readonly document: UnifiedDocument;
  readonly migratedFrom: 1 | 2 | 3;
  readonly sourceEditorKind: T.EditorKind;
  readonly detachedFromLegacyDraft: boolean;
  readonly hasInlineImages: boolean;
}

export interface UnifiedDraftManagerDeps {
  readonly apiClient: UnifiedHostApiClient;
  readonly store: UnifiedEditorStoreApi;
  readonly inlineMigrator?: InlineAssetMigrator;
  readonly eventBus?: T.UnifiedHostEventBus;
  readonly getDocumentName?: () => string;
  readonly setDocumentName?: (name: string) => void;
  readonly getActiveTemplate: () => T.UnifiedActiveTemplateRef | null;
  readonly setActiveTemplate: (tpl: T.UnifiedActiveTemplateRef | null) => void;
  readonly getSelectedPrinterId?: () => string | null;
  readonly setSelectedPrinterId?: (printerId: string | null) => void;
  readonly getActiveDataset?: () => T.ActiveDatasetSnapshot | null;
  readonly setActiveDataset?: (
    dataset: T.ActiveDatasetSnapshot | null,
    view?: T.DatasetViewState | null,
    previewRow?: number,
  ) => void;
  readonly getDatasetView?: () => T.DatasetViewState | null;
  readonly getPreviewRow?: () => number;
  readonly getPrintOptions?: () => Readonly<Record<string, unknown>> | undefined;
  readonly setPrintOptions?: (options: Readonly<Record<string, unknown>>) => void;
  readonly isMetadataDirty?: () => boolean;
  readonly storage: T.StorageLike | null;
  readonly autoSaveDelayMs?: number;
  readonly idFactory?: () => string;
  readonly now?: () => number;
  readonly onStateChange?: () => void;
  readonly onDraftMutated?: () => void;
  readonly onLocalBackupRestored?: () => void;
}

export interface UnifiedDraftManager {
  getState(): T.DraftSyncState;
  isCurrentSaved(): boolean;
  hasUnsavedWork(): boolean;
  setActive(active: boolean): void;
  schedule(): void;
  saveNow(options?: {
    readonly manual?: boolean;
    readonly force?: boolean;
  }): Promise<T.UnifiedDraftRecord<T.UnifiedDraftSnapshot> | { readonly unchanged: true }>;
  restoreDraft(
    id: string,
    options?: { readonly preservePrinter?: boolean },
  ): Promise<UnifiedDraftRestoreResult>;
  deleteDraft(id: string, revision: number, editorKind?: T.EditorKind): Promise<void>;
  forkAndSave(): Promise<
    T.UnifiedDraftRecord<T.UnifiedDraftSnapshot> | { readonly unchanged: true }
  >;
  detachForNewDocument(): void;
  setAutoSaveEnabled(enabled: boolean): void;
  onSessionExpired(): void;
  recoverAfterLogin(): void;
  recoverLocalBackup(): boolean;
  discardLocalBackup(): void;
  preserve(): Promise<void>;
  disconnect(): void;
  dispose(): void;
}

export function createUnifiedDraftManager(deps: UnifiedDraftManagerDeps): UnifiedDraftManager {
  const delayMs = deps.autoSaveDelayMs ?? UNIFIED_DEFAULT_AUTOSAVE_DELAY_MS;
  const idFactory = deps.idFactory ?? generateUuid;
  const now = deps.now ?? (() => Date.now());
  const inlineMigrator =
    deps.inlineMigrator ??
    createInlineAssetMigrator({
      uploadAsset: (file, opts) => deps.apiClient.uploadAsset(file, opts),
    });

  const getDocumentName = (): string =>
    deps.getDocumentName ? deps.getDocumentName() : deps.store.getState().documentName;
  const setDocumentName = (name: string): void => {
    if (deps.setDocumentName) deps.setDocumentName(name);
    else deps.store.getState().setDocumentName(name);
  };
  const getPrinterId = (): string | null =>
    deps.getSelectedPrinterId
      ? deps.getSelectedPrinterId()
      : (deps.eventBus?.getSelectedPrinterId() ?? null);
  const setPrinterId = (printerId: string | null): void => {
    if (deps.setSelectedPrinterId) deps.setSelectedPrinterId(printerId);
    else deps.eventBus?.selectPrinter(printerId, "host");
  };
  const getDataset = (): T.ActiveDatasetSnapshot | null =>
    deps.getActiveDataset ? deps.getActiveDataset() : (deps.eventBus?.getActiveDataset() ?? null);
  const getDataView = (): T.DatasetViewState | null =>
    deps.getDatasetView ? deps.getDatasetView() : (deps.eventBus?.getDatasetView() ?? null);
  const getPreviewRow = (): number =>
    deps.getPreviewRow ? deps.getPreviewRow() : (deps.eventBus?.getPreviewRow() ?? 0);
  const applyRestoredDataset = (
    dataset: T.ActiveDatasetSnapshot | null,
    view: T.DatasetViewState | null,
    previewRow: number,
  ): void => {
    if (deps.setActiveDataset) {
      deps.setActiveDataset(dataset, view, previewRow);
    } else if (deps.eventBus) {
      deps.eventBus.setActiveDataset(dataset, { view, source: "host" });
      deps.eventBus.setPreviewRow(previewRow, "host");
    }
  };

  let active = false;
  let autoSaveEnabled = true;
  let restoring = false;
  let sessionExpired = false;
  let timer: ReturnType<typeof setTimeout> | null = null;

  let draftId: string | null = null;
  let revision = 0;
  let updatedAt: number | null = null;
  let savedSignature: string | null = null;
  let pending: PendingUnifiedDraftRequest | null = null;
  let conflict = false;
  let inFlight: Promise<
    T.UnifiedDraftRecord<T.UnifiedDraftSnapshot> | { readonly unchanged: true }
  > | null = null;
  let status: T.DraftSyncState["status"] = "idle";
  let message: string | null = null;
  let hasLocalBackup = readUnifiedStorageBackup(deps.storage) !== null;

  function getState(): T.DraftSyncState {
    return {
      status,
      draftId,
      revision,
      updatedAt,
      message,
      autoSaveEnabled,
      hasPending: pending !== null,
      hasConflict: conflict,
      hasLocalBackup,
    };
  }

  function emit(): void {
    deps.onStateChange?.();
    deps.eventBus?.emit("draft:status", { state: getState(), source: "host" });
  }

  function setStatus(
    nextStatus: T.DraftSyncState["status"],
    nextMessage: string | null = null,
  ): void {
    status = nextStatus;
    message = nextMessage;
    emit();
  }

  function clearTimer(): void {
    if (timer !== null) {
      clearTimeout(timer);
      timer = null;
    }
  }

  function resetDraftSlot(): void {
    clearTimer();
    draftId = null;
    revision = 0;
    updatedAt = null;
    savedSignature = null;
    pending = null;
    conflict = false;
  }

  function buildSnapshotFromDocument(doc: UnifiedDocument): {
    readonly name: string;
    readonly snapshot: T.UnifiedDraftSnapshot;
    readonly signature: string;
  } {
    return buildUnifiedDraftSnapshot({
      document: doc,
      documentName: getDocumentName(),
      activeTemplate: deps.getActiveTemplate(),
      dataset: getDataset(),
      dataView: getDataView(),
      previewRow: getPreviewRow(),
      printerId: getPrinterId(),
      printOptions: deps.getPrintOptions?.(),
    });
  }

  function isCurrentSaved(): boolean {
    if (pending !== null || conflict || hasLocalBackup || savedSignature === null) return false;
    try {
      return buildSnapshotFromDocument(deps.store.getState().document).signature === savedSignature;
    } catch {
      return false;
    }
  }

  function hasUnsavedWork(): boolean {
    if (hasLocalBackup || pending !== null || conflict) return true;
    const dirty = selectUnifiedIsDirty(deps.store.getState()) || Boolean(deps.isMetadataDirty?.());
    return dirty && !isCurrentSaved();
  }

  function backupToLocal(): boolean {
    const doc = deps.store.getState().document;
    if (!validateUnifiedDocument(doc).valid) return false;
    const tpl = deps.getActiveTemplate();
    const stored = writeUnifiedStorageBackup(deps.storage, {
      version: 2,
      savedAt: now(),
      name: normalizeResourceName(getDocumentName()),
      document: cloneUnifiedDocument(doc),
      draftId,
      draftRevision: revision,
      template: tpl ? { id: tpl.id, revision: tpl.revision, editorKind: tpl.editorKind } : null,
      printerId: getPrinterId(),
      dataset: getDataset(),
      dataView: getDataView(),
      previewRow: getPreviewRow(),
    });
    if (stored) hasLocalBackup = true;
    return stored;
  }

  function clearLocalBackup(): void {
    removeUnifiedStorageBackup(deps.storage);
    hasLocalBackup = false;
  }

  function handleAuthFailure(): void {
    sessionExpired = true;
    clearTimer();
    backupToLocal();
    setStatus("session_expired", t("host.error.sessionExpired"));
    deps.eventBus?.emit("session:expired", { source: "host" });
  }

  async function saveOnce(): Promise<
    T.UnifiedDraftRecord<T.UnifiedDraftSnapshot> | { readonly unchanged: true }
  > {
    if (conflict) throw new Error(t("host.error.draftConflict"));

    if (!pending) {
      let currentDoc = deps.store.getState().document;
      const docHasInline = hasInlineImages(currentDoc);
      if (!docHasInline) {
        const preCheck = buildSnapshotFromDocument(currentDoc);
        if (preCheck.signature === savedSignature && !hasLocalBackup) {
          return { unchanged: true };
        }
      } else {
        setStatus("saving");
        try {
          const migrated = await inlineMigrator.migrateDocument(currentDoc);
          if (migrated.migratedCount > 0) {
            applyInlineMigrationToStore(deps.store, migrated);
            currentDoc = migrated.document;
          }
        } catch (error) {
          if (isAuthError(error)) {
            handleAuthFailure();
            throw error;
          }
          setStatus("error", formatErrorMessage(error, t("host.error.requestFailed")));
          throw error;
        }
      }

      const built = buildSnapshotFromDocument(currentDoc);
      if (built.signature === savedSignature && !hasLocalBackup) {
        setStatus("saved");
        return { unchanged: true };
      }
      draftId ??= idFactory();
      pending = {
        id: draftId,
        name: built.name,
        snapshot: built.snapshot,
        revision,
        signature: built.signature,
      };
    }

    const request = pending;
    setStatus("saving");

    try {
      const saved = await deps.apiClient.saveDraft(request.id, {
        name: request.name,
        snapshot: request.snapshot,
        revision: request.revision,
      });
      draftId = typeof saved?.id === "string" && saved.id ? saved.id : request.id;
      revision = typeof saved?.revision === "number" ? saved.revision : request.revision + 1;
      updatedAt =
        typeof saved?.updated_at === "number" ? saved.updated_at : Math.floor(now() / 1000);
      savedSignature = request.signature;
      pending = null;
      conflict = false;
      sessionExpired = false;
      clearLocalBackup();
      setStatus("saved");
      deps.onDraftMutated?.();
      return saved;
    } catch (error) {
      if (isAuthError(error)) {
        handleAuthFailure();
        throw error;
      }
      if (isConflictError(error)) {
        conflict = true;
        setStatus("conflict", formatErrorMessage(error, t("host.error.draftConflict")));
        throw error;
      }
      if (isClientValidationError(error)) pending = null;
      setStatus("error", formatErrorMessage(error, t("host.error.requestFailed")));
      throw error;
    }
  }

  function saveNow(options?: {
    readonly manual?: boolean;
    readonly force?: boolean;
  }): Promise<T.UnifiedDraftRecord<T.UnifiedDraftSnapshot> | { readonly unchanged: true }> {
    const manual = options?.manual ?? true;
    const force = options?.force ?? false;
    if (restoring || (!autoSaveEnabled && !manual) || (sessionExpired && !manual)) {
      return Promise.resolve({ unchanged: true });
    }
    if (!manual && !force && !hasUnsavedWork() && draftId === null && pending === null) {
      clearTimer();
      return Promise.resolve({ unchanged: true });
    }
    clearTimer();
    if (inFlight) return inFlight;
    const run = saveOnce().finally(() => {
      inFlight = null;
    });
    inFlight = run;
    return run;
  }

  function schedule(): void {
    if (!active || !autoSaveEnabled || restoring || conflict || sessionExpired) return;
    if (!hasUnsavedWork() && draftId === null && pending === null) return;
    clearTimer();
    timer = setTimeout(() => {
      timer = null;
      if (!active || !autoSaveEnabled || restoring || conflict || sessionExpired) return;
      if (!hasUnsavedWork() && draftId === null && pending === null) return;
      saveNow({ manual: false })
        .then(() => {
          if (
            (hasUnsavedWork() || (draftId !== null && !isCurrentSaved())) &&
            autoSaveEnabled &&
            !conflict &&
            !sessionExpired
          ) {
            schedule();
          }
        })
        .catch(() => {
          // Error status already projected to DraftSyncState.
        });
    }, delayMs);
  }

  async function restoreDraft(
    id: string,
    options?: { readonly preservePrinter?: boolean },
  ): Promise<UnifiedDraftRestoreResult> {
    if (inFlight) throw new Error(t("host.error.draftSavingBusy"));
    const record = await deps.apiClient.getDraft<T.RawUnifiedDraftSnapshot>(id, "all");
    const snapshot = record.snapshot;
    if (!snapshot || typeof snapshot !== "object" || !snapshot.document) {
      throw new Error(t("host.error.draftRestoreInvalid"));
    }
    const previewParsed = deserializeUnifiedDocument(snapshot.document);
    if (!previewParsed.ok) throw new Error(t("host.error.draftRestoreInvalid"));

    clearTimer();
    restoring = true;
    try {
      const hasSnapshotDataset = snapshot.dataset !== undefined || snapshot.data_view !== undefined;
      if (hasSnapshotDataset) {
        const view =
          snapshot.data_view && typeof snapshot.data_view === "object"
            ? cloneJson(snapshot.data_view)
            : null;
        const normalizedDs = normalizeDatasetSnapshot(snapshot.dataset);
        const restoredRow = nonNegInt(snapshot.preview_row);
        applyRestoredDataset(normalizedDs, view, restoredRow);
        deps.store
          .getState()
          .setTextMeasureContext(
            resolveRestoredTextMeasureContext(
              previewParsed.document,
              normalizedDs,
              view,
              restoredRow,
            ),
          );
      }
      const loaded = deps.store.getState().loadDocument(snapshot.document);
      if (!loaded.ok) throw new Error(t("host.error.draftRestoreInvalid"));
      const sourceEditorKind = resolveSourceEditorKind(
        record.editor_kind,
        previewParsed.migratedFrom,
      );
      const restoredName = normalizeResourceName(snapshot.name || record.name);
      setDocumentName(restoredName);
      deps.setActiveTemplate(
        snapshot.template && typeof snapshot.template.id === "string"
          ? {
              id: snapshot.template.id,
              name: restoredName,
              revision:
                typeof snapshot.template.revision === "number" ? snapshot.template.revision : 0,
              editorKind: isEditorKind(snapshot.template.editor_kind)
                ? snapshot.template.editor_kind
                : sourceEditorKind,
              schemaVersion: previewParsed.migratedFrom,
            }
          : null,
      );
      if (!options?.preservePrinter && snapshot.printer_id !== undefined) {
        setPrinterId(typeof snapshot.printer_id === "string" ? snapshot.printer_id : null);
      }
      if (snapshot.print_options && typeof snapshot.print_options === "object") {
        deps.setPrintOptions?.(snapshot.print_options);
      }

      const detachedFromLegacyDraft = sourceEditorKind !== "unified";
      draftId = detachedFromLegacyDraft ? null : record.id;
      revision = detachedFromLegacyDraft ? 0 : record.revision;
      updatedAt = record.updated_at;
      savedSignature = buildSnapshotFromDocument(loaded.value).signature;
      pending = null;
      conflict = false;
      sessionExpired = false;
      autoSaveEnabled = true;
      clearLocalBackup();
      setStatus("saved");

      return {
        record,
        document: loaded.value,
        migratedFrom: previewParsed.migratedFrom,
        sourceEditorKind,
        detachedFromLegacyDraft,
        hasInlineImages: hasInlineImages(loaded.value),
      };
    } finally {
      restoring = false;
    }
  }

  async function deleteDraft(
    id: string,
    rev: number,
    editorKind: T.EditorKind = "unified",
  ): Promise<void> {
    if (id === draftId && inFlight) throw new Error(t("host.error.draftSavingBusy"));
    await deps.apiClient.deleteDraft(id, rev, editorKind);
    if (id === draftId) {
      resetDraftSlot();
      autoSaveEnabled = false;
      setStatus("paused", t("shell.state.paused"));
    }
    deps.onDraftMutated?.();
  }

  async function forkAndSave(): Promise<
    T.UnifiedDraftRecord<T.UnifiedDraftSnapshot> | { readonly unchanged: true }
  > {
    if (inFlight) throw new Error(t("host.error.draftSavingBusy"));
    resetDraftSlot();
    emit();
    return saveNow({ manual: true });
  }

  function detachForNewDocument(): void {
    resetDraftSlot();
    autoSaveEnabled = true;
    clearLocalBackup();
    setStatus("idle");
  }

  function setAutoSaveEnabled(enabled: boolean): void {
    autoSaveEnabled = enabled;
    clearTimer();
    if (!enabled) {
      setStatus("paused", t("shell.state.paused"));
    } else if (status === "paused") {
      setStatus(savedSignature ? "saved" : "idle");
      schedule();
    } else {
      emit();
    }
  }

  function onSessionExpired(): void {
    clearTimer();
    sessionExpired = true;
    if (hasUnsavedWork() || draftId !== null || pending !== null) backupToLocal();
    setStatus("session_expired", t("host.error.sessionExpired"));
    deps.eventBus?.emit("session:expired", { source: "host" });
  }

  function recoverLocalBackup(): boolean {
    const backup = readUnifiedStorageBackup(deps.storage);
    if (!backup) {
      hasLocalBackup = false;
      emit();
      return false;
    }
    clearTimer();
    restoring = true;
    try {
      if (backup.dataset !== undefined || backup.dataView !== undefined) {
        const ds = backup.dataset ?? null;
        const vw = backup.dataView ?? null;
        const rowIdx = backup.previewRow ?? 0;
        applyRestoredDataset(ds, vw, rowIdx);
        deps.store
          .getState()
          .setTextMeasureContext(
            resolveRestoredTextMeasureContext(backup.document, ds, vw, rowIdx),
          );
      }
      if (!deps.store.getState().loadDocument(backup.document).ok) {
        clearLocalBackup();
        emit();
        return false;
      }
      setDocumentName(backup.name);
      deps.setActiveTemplate(
        backup.template
          ? {
              id: backup.template.id,
              name: backup.name,
              revision: backup.template.revision,
              editorKind: backup.template.editorKind ?? "unified",
            }
          : null,
      );
      if (backup.printerId !== null) setPrinterId(backup.printerId);
      draftId = backup.draftId;
      revision = backup.draftRevision;
      savedSignature = null;
      pending = null;
      conflict = false;
      sessionExpired = false;
      hasLocalBackup = true;
      setStatus("idle");
      deps.onLocalBackupRestored?.();
      schedule();
      return true;
    } finally {
      restoring = false;
    }
  }

  function discardLocalBackup(): void {
    clearLocalBackup();
    if (status === "session_expired") setStatus("idle");
    else emit();
  }

  function recoverAfterLogin(): void {
    const wasExpired = sessionExpired;
    sessionExpired = false;
    const backup = readUnifiedStorageBackup(deps.storage);
    const state = deps.store.getState();
    const isPristineCanvas =
      !selectUnifiedIsDirty(state) &&
      state.document.objects.length === 0 &&
      state.document.table_groups.length === 0 &&
      draftId === null &&
      pending === null;

    if (backup && isPristineCanvas) {
      recoverLocalBackup();
      if (wasExpired) deps.eventBus?.emit("session:restored", { source: "host" });
      return;
    }

    if (wasExpired) {
      if (pending !== null || hasUnsavedWork()) {
        setStatus("idle");
        schedule();
      } else {
        clearLocalBackup();
        setStatus(savedSignature ? "saved" : "idle");
      }
      deps.eventBus?.emit("session:restored", { source: "host" });
    }
  }

  async function preserve(): Promise<void> {
    clearTimer();
    if (!hasUnsavedWork() && pending === null) return;
    if (conflict) throw new Error(t("host.error.draftConflict"));
    await saveNow({ manual: true });
    if (!isCurrentSaved()) throw new Error(t("host.error.requestFailed"));
  }

  function disconnect(): void {
    resetDraftSlot();
    active = false;
    sessionExpired = false;
    restoring = false;
    clearLocalBackup();
    setStatus("idle");
  }

  return {
    getState,
    isCurrentSaved,
    hasUnsavedWork,
    setActive(nextActive) {
      active = nextActive;
      if (!active) clearTimer();
    },
    schedule,
    saveNow,
    restoreDraft,
    deleteDraft,
    forkAndSave,
    detachForNewDocument,
    setAutoSaveEnabled,
    onSessionExpired,
    recoverAfterLogin,
    recoverLocalBackup,
    discardLocalBackup,
    preserve,
    disconnect,
    dispose() {
      clearTimer();
      active = false;
    },
  };
}
