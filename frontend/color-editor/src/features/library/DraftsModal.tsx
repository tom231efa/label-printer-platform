import { useCallback, useEffect, useId, useRef, useState } from "react";
import type { EditorKind, UnifiedDraftListItem } from "../../host/unified-host-types.ts";
import { t } from "../../i18n/index.ts";
import type { UnifiedColorMode, UnifiedDocument } from "../../model/index.ts";
import {
  deserializeUnifiedDocument,
  type UnifiedEditorStoreApi,
  unifiedEditorStore,
} from "../../store/index.ts";
import { IconButton, NoticeBanner } from "../../ui/index.ts";
import { LibraryIcon } from "./LibraryIcons.tsx";
import styles from "./LibraryModals.module.css";
import {
  exceedsColorMode,
  formatErrorText,
  formatItemDimensions,
  formatShortTimestamp,
  inferItemColorMode,
  isHigherColorMode,
  type LibraryColorModeTransitionRequest,
  resolveItemEditorKind,
  resolveItemSchemaVersion,
  type UnifiedLibraryDraftHost,
} from "./library-types.ts";
import { useLibraryDialogFocus } from "./useLibraryDialogFocus.ts";

export interface DraftRestoredInfo {
  readonly id: string;
  readonly name: string;
  readonly document: UnifiedDocument;
  readonly migratedFrom: 1 | 2 | 3;
  readonly sourceEditorKind: EditorKind;
}

export interface DraftsModalProps {
  readonly open: boolean;
  readonly onClose: () => void;
  readonly store?: UnifiedEditorStoreApi;
  readonly draftHost?: UnifiedLibraryDraftHost | null;
  readonly deviceMaxColorMode?: UnifiedColorMode | null;
  readonly hasLocalBackup?: boolean;
  readonly returnFocusTo?: HTMLElement | null;
  readonly onRecoverLocalBackup?: () => boolean | Promise<boolean>;
  readonly onDiscardLocalBackup?: () => void;
  readonly onRestoreDraft?: (
    item: UnifiedDraftListItem,
  ) => Promise<UnifiedDocument | null | undefined>;
  readonly onDeleteDraft?: (item: UnifiedDraftListItem, editorKind: EditorKind) => Promise<void>;
  readonly onSaveCurrentDraft?: () => Promise<void>;
  readonly onRequestColorModeChange?: (
    request: LibraryColorModeTransitionRequest,
  ) => void | Promise<void>;
  readonly onDraftRestored?: (info: DraftRestoredInfo) => void;
  readonly onError?: (message: string) => void;
  readonly onNotice?: (message: string) => void;
}

function modeDotClass(mode: UnifiedColorMode): string {
  if (mode === "monochrome") return `${styles.modeDot} ${styles.modeDotMono}`;
  if (mode === "bicolor_black_red") return `${styles.modeDot} ${styles.modeDotBicolor}`;
  return `${styles.modeDot} ${styles.modeDotFull}`;
}

export function DraftsModal({
  open,
  onClose,
  store = unifiedEditorStore,
  draftHost = null,
  deviceMaxColorMode = null,
  hasLocalBackup = false,
  returnFocusTo = null,
  onRecoverLocalBackup,
  onDiscardLocalBackup,
  onRestoreDraft,
  onDeleteDraft,
  onSaveCurrentDraft,
  onRequestColorModeChange,
  onDraftRestored,
  onError,
  onNotice,
}: DraftsModalProps) {
  const titleId = useId();
  const dialogRef = useRef<HTMLDivElement | null>(null);
  const [drafts, setDrafts] = useState<readonly UnifiedDraftListItem[]>([]);
  const [loading, setLoading] = useState(false);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [busyId, setBusyId] = useState<string | null>(null);
  const [confirmDeleteId, setConfirmDeleteId] = useState<string | null>(null);

  useLibraryDialogFocus({
    open,
    containerRef: dialogRef,
    returnFocusTo,
    onClose,
  });

  const loadDrafts = useCallback(async () => {
    if (!draftHost) return;
    setLoading(true);
    setLoadError(null);
    try {
      const items = await draftHost.listDrafts("all");
      setDrafts(items);
    } catch (err: unknown) {
      setLoadError(formatErrorText(err, "uLib.loadFailed"));
    } finally {
      setLoading(false);
    }
  }, [draftHost]);

  useEffect(() => {
    if (open && draftHost) {
      void loadDrafts();
    }
  }, [open, draftHost, loadDrafts]);

  const handleRestore = async (item: UnifiedDraftListItem) => {
    if (busyId) return;
    setBusyId(`restore:${item.id}`);
    try {
      if (
        draftHost?.prepareReplaceDocument &&
        !(await draftHost.prepareReplaceDocument("draft", item.id))
      ) {
        return;
      }
      const previousMode = store.getState().document.color_mode;
      const sourceEditorKind = resolveItemEditorKind(item);
      let migratedFrom: 1 | 2 | 3 = resolveItemSchemaVersion(item);
      let restoredDoc: UnifiedDocument | null = null;

      let hostHandledNotice = false;
      if (onRestoreDraft) {
        const result = await onRestoreDraft(item);
        restoredDoc = result ?? store.getState().document;
        hostHandledNotice = true;
      } else if (draftHost?.getDraft) {
        const record = await draftHost.getDraft(item.id, "all");
        const snapshot = record.snapshot;
        if (!snapshot || typeof snapshot !== "object" || !snapshot.document) {
          throw new Error(t("host.error.draftRestoreInvalid"));
        }
        const parsed = deserializeUnifiedDocument(snapshot.document);
        if (!parsed.ok) {
          throw new Error(t("host.error.draftRestoreInvalid"));
        }
        const loaded = store.getState().loadDocument(snapshot.document);
        if (!loaded.ok) {
          throw new Error(t("host.error.draftRestoreInvalid"));
        }
        store.getState().setDocumentName(snapshot.name || record.name || item.name);
        restoredDoc = loaded.value;
        migratedFrom = parsed.migratedFrom;
      } else {
        throw new Error(t("uLib.draft.restoreFailed"));
      }

      const higher = isHigherColorMode(restoredDoc.color_mode, previousMode);
      const exceeds = exceedsColorMode(restoredDoc.color_mode, deviceMaxColorMode);
      if (higher || exceeds) {
        await onRequestColorModeChange?.({
          source: "draft",
          previousMode,
          targetMode: restoredDoc.color_mode,
          deviceMaxColorMode,
          exceedsDevice: exceeds,
          itemName: item.name,
        });
      }

      onDraftRestored?.({
        id: item.id,
        name: item.name,
        document: restoredDoc,
        migratedFrom,
        sourceEditorKind,
      });
      if (!hostHandledNotice) {
        onNotice?.(migratedFrom !== 3 ? t("uApp.toast.legacyMigrated") : t("uLib.draft.restored"));
      }
      onClose();
    } catch (err: unknown) {
      onError?.(formatErrorText(err, "uLib.draft.restoreFailed"));
    } finally {
      setBusyId(null);
    }
  };

  const handleDelete = async (item: UnifiedDraftListItem) => {
    const editorKind = resolveItemEditorKind(item);
    setBusyId(`del:${item.id}`);
    try {
      let hostHandledNotice = false;
      if (onDeleteDraft) {
        await onDeleteDraft(item, editorKind);
        hostHandledNotice = true;
      } else if (draftHost?.deleteDraft) {
        await draftHost.deleteDraft(item.id, item.revision, editorKind);
      } else {
        throw new Error(t("uLib.draft.deleteFailed"));
      }
      setDrafts((prev) => prev.filter((row) => row.id !== item.id));
      setConfirmDeleteId(null);
      if (!hostHandledNotice) {
        onNotice?.(t("host.toast.draftDeleted"));
      }
    } catch (err: unknown) {
      onError?.(formatErrorText(err, "uLib.draft.deleteFailed"));
    } finally {
      setBusyId(null);
    }
  };

  const handleSaveCurrent = async () => {
    if (busyId) return;
    setBusyId("save-current");
    try {
      let hostHandledNotice = false;
      if (onSaveCurrentDraft) {
        await onSaveCurrentDraft();
        hostHandledNotice = true;
      } else if (draftHost?.saveNow) {
        await draftHost.saveNow({ manual: true });
      }
      if (!hostHandledNotice) {
        onNotice?.(t("uLib.draft.saved"));
      }
      await loadDrafts();
    } catch (err: unknown) {
      onError?.(formatErrorText(err, "uLib.draft.saveFailed"));
    } finally {
      setBusyId(null);
    }
  };

  const handleRecoverLocal = async () => {
    if (!onRecoverLocalBackup) return;
    const ok = await onRecoverLocalBackup();
    if (ok) {
      onClose();
    }
  };

  if (!open) return null;

  const canSaveCurrent = Boolean(onSaveCurrentDraft || draftHost?.saveNow);
  const canDelete = Boolean(onDeleteDraft || draftHost?.deleteDraft);
  const isEmptyList = !loading && drafts.length === 0;

  return (
    <div className={`ce-root ${styles.backdrop}`} data-testid="drafts-modal">
      <button
        type="button"
        tabIndex={-1}
        className={styles.backdropDismiss}
        aria-label={t("uLib.close")}
        onClick={onClose}
      />
      <div
        ref={dialogRef}
        tabIndex={-1}
        role="dialog"
        aria-modal="true"
        aria-labelledby={titleId}
        className={`${styles.dialog} ${styles.dialogMedium}`}
      >
        <div className={styles.header}>
          <div className={styles.titleGroup}>
            <LibraryIcon name="draft" size={16} />
            <h2 id={titleId} className={styles.title}>
              {t("uLib.draft.title")}
            </h2>
          </div>
          <div className={styles.headerActions}>
            {canSaveCurrent && !isEmptyList && (
              <button
                type="button"
                className={styles.btn}
                disabled={busyId !== null}
                data-testid="drafts-save-current"
                onClick={() => void handleSaveCurrent()}
              >
                {t("uLib.draft.saveCurrent")}
              </button>
            )}
            {draftHost && !isEmptyList && (
              <button
                type="button"
                className={styles.btn}
                disabled={loading || busyId !== null}
                data-testid="drafts-refresh"
                onClick={() => void loadDrafts()}
              >
                <LibraryIcon name="refresh" size={14} />
                <span>{t("uLib.refresh")}</span>
              </button>
            )}
            <IconButton
              icon="close"
              label={t("uLib.close")}
              size="compact"
              data-testid="drafts-modal-close"
              onClick={onClose}
            />
          </div>
        </div>

        <div className={styles.body}>
          {hasLocalBackup && (onRecoverLocalBackup || onDiscardLocalBackup) && (
            <div className={styles.bannerWarn} data-testid="drafts-local-backup-banner">
              <span>{t("uLib.draft.localBackupTitle")}</span>
              <div className={styles.listActions}>
                {onRecoverLocalBackup && (
                  <button
                    type="button"
                    className={`${styles.btn} ${styles.btnCompact} ${styles.btnPrimary}`}
                    data-testid="drafts-recover-local"
                    onClick={() => void handleRecoverLocal()}
                  >
                    {t("uLib.draft.recoverLocal")}
                  </button>
                )}
                {onDiscardLocalBackup && (
                  <button
                    type="button"
                    className={`${styles.btn} ${styles.btnCompact}`}
                    data-testid="drafts-discard-local"
                    onClick={onDiscardLocalBackup}
                  >
                    {t("uLib.draft.discardLocal")}
                  </button>
                )}
              </div>
            </div>
          )}

          {loadError && (
            <NoticeBanner
              tone="error"
              message={loadError}
              actions={
                <button
                  type="button"
                  className={`${styles.btn} ${styles.btnCompact}`}
                  onClick={() => void loadDrafts()}
                >
                  {t("uLib.retry")}
                </button>
              }
            />
          )}

          {loading ? (
            <div className={styles.noMatchBar}>{t("uLib.loading")}</div>
          ) : drafts.length === 0 ? (
            <div className={styles.emptyActionBar} data-testid="drafts-empty-actions">
              {canSaveCurrent && (
                <button
                  type="button"
                  className={`${styles.btn} ${styles.btnPrimary}`}
                  data-testid="drafts-empty-save"
                  onClick={() => void handleSaveCurrent()}
                >
                  {t("uLib.draft.saveCurrent")}
                </button>
              )}
              {draftHost && (
                <button
                  type="button"
                  className={styles.btn}
                  data-testid="drafts-empty-refresh"
                  onClick={() => void loadDrafts()}
                >
                  <LibraryIcon name="refresh" size={14} />
                  <span>{t("uLib.refresh")}</span>
                </button>
              )}
            </div>
          ) : (
            <div className={styles.listStack} data-testid="drafts-list">
              {drafts.map((item) => {
                const mode = inferItemColorMode(item);
                const editorKind = resolveItemEditorKind(item);
                const schemaVer = resolveItemSchemaVersion(item);
                const exceeds = exceedsColorMode(mode, deviceMaxColorMode);
                const dimText = formatItemDimensions(item.summary);
                const timeText = formatShortTimestamp(item.updated_at);
                const isConfirming = confirmDeleteId === item.id;

                return (
                  <div
                    key={item.id}
                    className={styles.listRow}
                    data-testid={`draft-row-${item.id}`}
                    data-editor-kind={editorKind}
                  >
                    <div className={styles.listMain}>
                      <span className={styles.cardTitle} title={item.name}>
                        {item.name}
                      </span>
                      <div className={styles.cardMetaRow}>
                        <span className={styles.badge}>
                          <span className={modeDotClass(mode)} />
                          <span>{t(`colorMode.${mode}`)}</span>
                        </span>
                        {exceeds && (
                          <span className={styles.warnTag} title={t("uLib.exceedsDeviceTip")}>
                            {t("uLib.exceedsDevice")}
                          </span>
                        )}
                        {schemaVer === 1 && (
                          <span className={`${styles.badge} ${styles.badgeLegacy}`}>
                            {t("uLib.legacyV1")}
                          </span>
                        )}
                        {schemaVer === 2 && (
                          <span className={`${styles.badge} ${styles.badgeLegacy}`}>
                            {t("uLib.legacyV2")}
                          </span>
                        )}
                        {dimText && <span className={styles.badge}>{dimText}</span>}
                        {typeof item.summary?.objects === "number" && (
                          <span className={styles.badge}>
                            {t("uLib.objectsCount", { count: item.summary.objects })}
                          </span>
                        )}
                        {typeof item.summary?.rows === "number" && item.summary.rows > 0 && (
                          <span className={styles.badge}>
                            {t("uLib.rowsCount", { count: item.summary.rows })}
                          </span>
                        )}
                        {timeText && <span className={styles.badge}>{timeText}</span>}
                      </div>
                    </div>

                    <div className={styles.listActions}>
                      <button
                        type="button"
                        className={`${styles.btn} ${styles.btnCompact} ${styles.btnPrimary}`}
                        disabled={busyId !== null}
                        data-testid={`draft-restore-${item.id}`}
                        onClick={() => void handleRestore(item)}
                      >
                        {t("uLib.draft.restore")}
                      </button>
                      {canDelete &&
                        (isConfirming ? (
                          <>
                            <button
                              type="button"
                              className={`${styles.btn} ${styles.btnCompact} ${styles.btnDanger}`}
                              disabled={busyId !== null}
                              data-testid={`draft-confirm-delete-${item.id}`}
                              onClick={() => void handleDelete(item)}
                            >
                              {t("uLib.confirmDelete")}
                            </button>
                            <button
                              type="button"
                              className={`${styles.btn} ${styles.btnCompact}`}
                              onClick={() => setConfirmDeleteId(null)}
                            >
                              {t("uLib.cancel")}
                            </button>
                          </>
                        ) : (
                          <button
                            type="button"
                            className={`${styles.btn} ${styles.btnCompact} ${styles.btnDanger}`}
                            disabled={busyId !== null}
                            data-testid={`draft-delete-${item.id}`}
                            onClick={() => setConfirmDeleteId(item.id)}
                          >
                            {t("uLib.delete")}
                          </button>
                        ))}
                    </div>
                  </div>
                );
              })}
            </div>
          )}
        </div>
      </div>
    </div>
  );
}
