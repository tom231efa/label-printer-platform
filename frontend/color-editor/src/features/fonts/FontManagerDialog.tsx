import { type ChangeEvent, useEffect, useId, useMemo, useRef, useState } from "react";
import { noticeSource } from "../../host/bridge.ts";
import { t, translateUnifiedStoreError } from "../../i18n/index.ts";
import { isEffectivelyLocked } from "../../model/index.ts";
import {
  detectPlatform,
  findMissingDocumentFonts,
  getRecentFonts,
  isFontAvailable,
  recordRecentFont,
} from "../../shared-mono/editor-fonts.ts";
import {
  normalizeUnifiedFontFamilyInput,
  selectUnifiedDocument,
  selectUnifiedSelectedIds,
  useUnifiedEditorStore,
} from "../../store/index.ts";
import { IconButton, NoticeBanner, ToggleSwitch } from "../../ui/index.ts";
import { customFontRegistry, useCustomFonts } from "./custom-font-registry.ts";
import styles from "./FontManagerDialog.module.css";
import { FontManagerLocalTab } from "./FontManagerLocalTab.tsx";
import { FontManagerPlatformTab } from "./FontManagerPlatformTab.tsx";
import { ACCEPTED_FONT_EXTENSIONS } from "./font-storage.ts";
import type { FontManagerDialogProps } from "./font-types.ts";
import {
  formatFontUploadBatchSummary,
  normalizeFontUploadKey,
  uploadFontFilesBatch,
} from "./font-upload-batch.ts";
import { localFontStore, useLocalFonts } from "./local-font-store.ts";

type FontManagerTab = "custom" | "system";

export function FontManagerDialog({
  open,
  store,
  registry = customFontRegistry,
  localStore = localFontStore,
  onClose,
  onFontsChange,
  onApplyFont,
  onNotify,
  onError,
}: FontManagerDialogProps) {
  const titleId = useId();
  const uid = useId();
  const fileInputRef = useRef<HTMLInputElement | null>(null);
  const onCloseRef = useRef(onClose);
  onCloseRef.current = onClose;
  const onFontsChangeRef = useRef(onFontsChange);
  onFontsChangeRef.current = onFontsChange;

  const doc = useUnifiedEditorStore(selectUnifiedDocument, store);
  const selectedIds = useUnifiedEditorStore(selectUnifiedSelectedIds, store);
  const customFonts = useCustomFonts(registry);
  const localFontsState = useLocalFonts(localStore);

  const [activeTab, setActiveTab] = useState<FontManagerTab>("custom");
  const [familyDraft, setFamilyDraft] = useState("");
  const [previewText, setPreviewText] = useState(() => t("uFonts.previewSample"));
  const [previewBold, setPreviewBold] = useState(false);
  const [previewItalic, setPreviewItalic] = useState(false);
  const [uploading, setUploading] = useState(false);
  const [uploadingLocalFamily, setUploadingLocalFamily] = useState<string | null>(null);
  const [recentFonts, setRecentFonts] = useState<readonly string[]>(() => getRecentFonts());
  const [errorMessage, setErrorMessage] = useState("");

  const platform = useMemo(() => detectPlatform(), []);
  const quota = registry.getQuota?.() ?? null;

  useEffect(() => {
    if (!open) return;
    setErrorMessage("");
    setRecentFonts(getRecentFonts());
    void registry.hydrate().then(() => {
      onFontsChangeRef.current?.(registry.getCoreFontOptions());
    });
  }, [open, registry]);

  useEffect(() => {
    if (!open) return;
    const prevFocus = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        event.preventDefault();
        onCloseRef.current();
      }
    };
    window.addEventListener("keydown", handleKeyDown);
    return () => {
      window.removeEventListener("keydown", handleKeyDown);
      prevFocus?.focus();
    };
  }, [open]);

  const platformFamilySet = useMemo(
    () => new Set(customFonts.map((f) => f.family.toLowerCase())),
    [customFonts],
  );

  const missingDocFonts = useMemo(() => {
    const localSet = new Set(localFontsState.families.map((f) => f.toLowerCase()));
    const projected = {
      objects: doc.objects.map((o) => ({
        type: o.type,
        hidden: !o.visible,
        font_family: o.type === "text" || o.type === "datetime" ? o.font_family : undefined,
      })),
    };
    return findMissingDocumentFonts(projected as never, {
      isAvailable: (fam: string) => {
        const key = fam.toLowerCase();
        if (platformFamilySet.has(key) || localSet.has(key)) return true;
        return isFontAvailable(fam);
      },
    });
  }, [doc.objects, platformFamilySet, localFontsState.families]);

  const hasSelectedTextObject = useMemo(() => {
    if (selectedIds.length === 0) return false;
    const idSet = new Set(selectedIds);
    return doc.objects.some(
      (o) =>
        idSet.has(o.id) &&
        (o.type === "text" || o.type === "datetime") &&
        !isEffectivelyLocked(doc, o),
    );
  }, [doc, selectedIds]);

  if (!open) return null;

  const uploadFiles = async (fileList: FileList | readonly File[] | null) => {
    if (!fileList || fileList.length === 0) return;
    setErrorMessage("");
    setUploading(true);
    try {
      const files = Array.from(fileList);
      const outcome = await uploadFontFilesBatch({
        files,
        explicitFamilyName: files.length === 1 ? familyDraft.trim() : "",
        uploadFile: (file, opts) => registry.uploadFontFile(file, opts),
      });
      if (outcome.succeededCount > 0) {
        if (files.length === 1) setFamilyDraft("");
        onFontsChange?.(registry.getCoreFontOptions());
      }
      if (outcome.toastKind === "error") {
        setErrorMessage(outcome.inlineError);
        onError?.(outcome.toastMessage, outcome.toastOptions);
      } else {
        onNotify?.(outcome.toastMessage, outcome.toastOptions);
      }
    } finally {
      setUploading(false);
    }
  };

  const handleFileInputChange = (event: ChangeEvent<HTMLInputElement>) => {
    const files = event.target.files;
    void uploadFiles(files).finally(() => {
      event.target.value = "";
    });
  };

  const handleDeleteCustomFont = async (id: string) => {
    setErrorMessage("");
    try {
      const removed = await registry.deleteFont(id);
      if (removed) {
        onFontsChange?.(registry.getCoreFontOptions());
        onNotify?.(t("uFonts.toast.deleted"));
      }
    } catch (error) {
      const msg =
        error instanceof Error && error.message ? error.message : t("ribbon.actionFailed");
      setErrorMessage(msg);
      onError?.(msg);
    }
  };

  const handleApplyFamilyToSelection = (family: string) => {
    const cleanFamily = normalizeUnifiedFontFamilyInput(family);
    if (!cleanFamily) {
      setErrorMessage(t("uFonts.customNameInvalid"));
      return;
    }
    setErrorMessage("");
    void registry.ensureFontLoaded?.(cleanFamily);
    const nextRecent = recordRecentFont(cleanFamily);
    setRecentFonts(nextRecent);
    onApplyFont?.(cleanFamily);

    const state = store.getState();
    const idSet = new Set(state.selectedIds);
    const targets = state.document.objects.filter(
      (o) =>
        idSet.has(o.id) &&
        (o.type === "text" || o.type === "datetime") &&
        !isEffectivelyLocked(state.document, o),
    );
    if (targets.length === 0) {
      setErrorMessage(t("uFonts.err.noTextSelected"));
      return;
    }
    const res = state.updateObjects(
      targets.map((obj) => ({ id: obj.id, patch: { font_family: cleanFamily } })),
    );
    if (!res.ok) {
      const msg = translateUnifiedStoreError(res.code);
      setErrorMessage(msg);
      onError?.(msg);
      return;
    }
    onNotify?.(t("uFonts.toast.applied"));
  };

  const handleUploadLocalFont = async (family: string) => {
    const source = noticeSource("font-upload", normalizeFontUploadKey(family));
    setErrorMessage("");
    setUploadingLocalFamily(family);
    try {
      const read = await localStore.readLocalFontBytes(family);
      if (!read.ok) {
        setFamilyDraft(family);
        setActiveTab("custom");
        onNotify?.(t("uFonts.local.pickFileHint"), { source });
        fileInputRef.current?.click();
        return;
      }
      await registry.uploadFontBytes({
        fileName: read.fileName,
        bytes: read.bytes,
        familyName: read.family,
      });
      onFontsChange?.(registry.getCoreFontOptions());
      const clearsSources = [
        ...new Set(
          [source, noticeSource("font-upload", normalizeFontUploadKey(read.family))].filter(
            Boolean,
          ),
        ),
      ];
      onNotify?.(t("uFonts.toast.uploaded"), { source, clearsSources });
    } catch (error) {
      const msg =
        error instanceof Error && error.message ? error.message : t("uFonts.err.loadFailed");
      setErrorMessage(msg);
      onError?.(msg, {
        source,
        sources: source ? [source] : [],
        details: [{ source, title: family, detail: msg, tone: "error" }],
        formatBatchSummary: formatFontUploadBatchSummary,
      });
    } finally {
      setUploadingLocalFamily(null);
    }
  };

  const sampleDisplay = previewText.trim() || t("uFonts.previewSample");
  const sampleStyleBase = {
    fontWeight: previewBold ? 700 : 400,
    fontStyle: previewItalic ? ("italic" as const) : ("normal" as const),
  };

  return (
    <div className={styles.backdrop} data-testid="font-manager-backdrop">
      <button
        type="button"
        className={styles.backdropDismiss}
        tabIndex={-1}
        aria-label={t("uFonts.close")}
        data-testid="font-manager-dismiss"
        onClick={onClose}
      />

      <div
        className={styles.dialog}
        role="dialog"
        aria-modal="true"
        aria-labelledby={titleId}
        data-testid="font-manager-dialog"
      >
        <input
          ref={fileInputRef}
          type="file"
          accept={ACCEPTED_FONT_EXTENSIONS.join(",")}
          multiple
          hidden
          data-testid="font-manager-file-input"
          onChange={handleFileInputChange}
        />

        <div className={styles.header}>
          <div className={styles.titleRow}>
            <h2 id={titleId} className={styles.title}>
              {t("uFonts.title")}
            </h2>
            <span className={styles.scopeNote}>{t("uFonts.localScopeNote")}</span>
          </div>
          <IconButton
            icon="close"
            label={t("uFonts.close")}
            size="compact"
            onClick={onClose}
            data-testid="font-manager-close"
          />
        </div>

        <div className={styles.tabHeader}>
          <div className={styles.tabBar} role="tablist" aria-label={t("uFonts.title")}>
            <button
              type="button"
              role="tab"
              aria-selected={activeTab === "custom"}
              className={styles.tabBtn}
              data-testid="font-manager-tab-custom"
              onClick={() => setActiveTab("custom")}
            >
              <span>{t("uFonts.tab.custom")}</span>
              {customFonts.length > 0 && (
                <span className={styles.countPill} data-testid="font-manager-custom-count">
                  {customFonts.length}
                </span>
              )}
            </button>
            <button
              type="button"
              role="tab"
              aria-selected={activeTab === "system"}
              className={styles.tabBtn}
              data-testid="font-manager-tab-system"
              onClick={() => setActiveTab("system")}
            >
              <span>{t("uFonts.tab.system")}</span>
              {localFontsState.families.length > 0 && (
                <span className={styles.countPill} data-testid="font-manager-local-count">
                  {localFontsState.families.length}
                </span>
              )}
            </button>
          </div>
        </div>

        <div className={styles.body}>
          {missingDocFonts.length > 0 && (
            <div className={styles.missingBanner} data-testid="font-manager-missing">
              <div className={styles.missingInfo}>
                <span>{t("uFonts.missingTitle", { count: missingDocFonts.length })}</span>
                <span className={styles.missingList}>{missingDocFonts.join(", ")}</span>
              </div>
              <button
                type="button"
                className={styles.smallBtn}
                disabled={uploading}
                data-testid="font-manager-missing-upload"
                onClick={() => fileInputRef.current?.click()}
              >
                {t("uFonts.upload")}
              </button>
            </div>
          )}

          <div className={styles.previewControls}>
            <div className={styles.previewInputField}>
              <label className={styles.fieldLabel} htmlFor={`${uid}-sample`}>
                {t("uFonts.previewInput")}
              </label>
              <input
                id={`${uid}-sample`}
                type="text"
                className={styles.input}
                maxLength={60}
                value={previewText}
                data-testid="font-manager-preview-input"
                onChange={(e) => setPreviewText(e.target.value)}
              />
            </div>
            <div className={styles.previewSwitches}>
              <ToggleSwitch
                label={t("uFonts.previewBold")}
                checked={previewBold}
                testId="font-manager-preview-bold"
                onChange={setPreviewBold}
              />
              <ToggleSwitch
                label={t("uFonts.previewItalic")}
                checked={previewItalic}
                testId="font-manager-preview-italic"
                onChange={setPreviewItalic}
              />
            </div>
          </div>

          {activeTab === "custom" ? (
            <FontManagerPlatformTab
              uid={uid}
              fonts={customFonts}
              platform={platform}
              familyDraft={familyDraft}
              uploading={uploading}
              hasSelectedTextObject={hasSelectedTextObject}
              sampleDisplay={sampleDisplay}
              sampleStyleBase={sampleStyleBase}
              onFamilyDraftChange={setFamilyDraft}
              onTriggerFilePicker={() => fileInputRef.current?.click()}
              onDropFiles={(files) => {
                void uploadFiles(files);
              }}
              onApplyFont={handleApplyFamilyToSelection}
              onDeleteFont={(id) => {
                void handleDeleteCustomFont(id);
              }}
              onEnsureFontLoaded={(id) => {
                void registry.ensureFontLoaded?.(id);
              }}
            />
          ) : (
            <FontManagerLocalTab
              platform={platform}
              localStatus={localFontsState.status}
              localSupported={localFontsState.supported}
              localFamilies={localFontsState.families}
              platformFamilySet={platformFamilySet}
              recentFonts={recentFonts}
              uploadingFamily={uploadingLocalFamily}
              hasSelectedTextObject={hasSelectedTextObject}
              sampleDisplay={sampleDisplay}
              sampleStyleBase={sampleStyleBase}
              onQueryLocalFonts={() => {
                setErrorMessage("");
                void localStore.loadLocalFonts();
              }}
              onUploadLocalFont={(family) => {
                void handleUploadLocalFont(family);
              }}
              onApplyFont={handleApplyFamilyToSelection}
              onApplyCustomName={handleApplyFamilyToSelection}
            />
          )}
        </div>

        {errorMessage && (
          <NoticeBanner tone="error" message={errorMessage} testId="font-manager-error" />
        )}

        <div className={styles.footer}>
          <span className={styles.footerMeta}>
            {activeTab === "custom" && quota
              ? `${t("uFonts.count", { count: customFonts.length })} · ${t("uFonts.quota", {
                  used: quota.used_count,
                  max: quota.max_count,
                })}`
              : t("uFonts.count", {
                  count:
                    activeTab === "custom" ? customFonts.length : localFontsState.families.length,
                })}
          </span>
          <button
            type="button"
            className={`${styles.btn} ${styles.primaryBtn}`}
            data-testid="font-manager-done"
            onClick={onClose}
          >
            {t("uFonts.done")}
          </button>
        </div>
      </div>
    </div>
  );
}
