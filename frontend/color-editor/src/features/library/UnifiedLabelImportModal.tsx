import {
  type ChangeEvent,
  type DragEvent,
  useCallback,
  useEffect,
  useId,
  useMemo,
  useRef,
  useState,
} from "react";
import {
  documentHasSymbols,
  type SymbolLibraryLike,
  type UnifiedSymbolLoader,
} from "../../assets/unified-catalog.ts";
import type { BarcodeGenerateRequest } from "../../host/unified-host-types.ts";
import { t } from "../../i18n/index.ts";
import type { UnifiedColorMode, UnifiedDocument } from "../../model/index.ts";
import { type UnifiedEditorStoreApi, unifiedEditorStore } from "../../store/index.ts";
import { IconButton, NoticeBanner } from "../../ui/index.ts";
import { LibraryIcon } from "./LibraryIcons.tsx";
import styles from "./LibraryModals.module.css";
import {
  exceedsColorMode,
  isHigherColorMode,
  type LibraryColorModeTransitionRequest,
  type UnifiedLabelImportHost,
} from "./library-types.ts";
import { DocumentThumbSvg } from "./TemplateThumbSvg.tsx";
import {
  identifyUnifiedLabelFile,
  UNIFIED_LABEL_IMPORT_ACCEPT,
  type UnifiedParsedImportState,
} from "./unified-label-import.ts";
import { useLibraryDialogFocus } from "./useLibraryDialogFocus.ts";
import type { ThumbBarcodeMetricsLoader } from "./useThumbBarcodeMetrics.ts";
import { useThumbSymbolLibrary } from "./useThumbSymbolLibrary.ts";

export interface ImportedLabelInfo {
  readonly filename: string;
  readonly format: string;
  readonly document: UnifiedDocument;
  readonly migratedFrom: 1 | 2 | 3;
  readonly warnings: readonly string[];
}

export interface UnifiedLabelImportModalProps {
  readonly open: boolean;
  readonly onClose: () => void;
  readonly store?: UnifiedEditorStoreApi;
  readonly importHost?: UnifiedLabelImportHost | null;
  readonly symbolLoader?: UnifiedSymbolLoader | null;
  readonly symbolLibrary?: SymbolLibraryLike | null;
  readonly initialFile?: File | null;
  readonly deviceMaxColorMode?: UnifiedColorMode | null;
  readonly returnFocusTo?: HTMLElement | null;
  readonly onRequestColorModeChange?: (
    request: LibraryColorModeTransitionRequest,
  ) => void | Promise<void>;
  readonly onImported?: (info: ImportedLabelInfo) => void;
  readonly onError?: (message: string) => void;
  readonly onNotice?: (message: string) => void;
}

function stripExtension(filename: string): string {
  const clean = filename.trim();
  const dot = clean.lastIndexOf(".");
  return (dot > 0 ? clean.slice(0, dot) : clean).slice(0, 80);
}

/**
 * Unified import modal shared by "File -> Import" and "Template Library -> Import".
 * Both entry points trigger the native file picker first and route the chosen file
 * directly here for identical v1/v2/v3 JSON and official label identification,
 * preview, warnings, and post-import feedback.
 */
export function UnifiedLabelImportModal({
  open,
  onClose,
  store = unifiedEditorStore,
  importHost = null,
  symbolLoader = null,
  symbolLibrary = null,
  initialFile = null,
  deviceMaxColorMode = null,
  returnFocusTo = null,
  onRequestColorModeChange,
  onImported,
  onError,
  onNotice,
}: UnifiedLabelImportModalProps) {
  const titleId = useId();
  const dialogRef = useRef<HTMLDivElement | null>(null);
  const fileInputRef = useRef<HTMLInputElement | null>(null);
  const lastInitialFileRef = useRef<File | null>(null);
  const requestSeqRef = useRef(0);

  const [dragging, setDragging] = useState(false);
  const thumbBarcodeLoader = useMemo<ThumbBarcodeMetricsLoader | null>(() => {
    const gen = importHost?.generateBarcode;
    if (!gen) return null;
    return (payload, signal) =>
      gen.call(importHost, payload as unknown as BarcodeGenerateRequest, { signal });
  }, [importHost]);
  const [identifying, setIdentifying] = useState(false);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const [parsed, setParsed] = useState<UnifiedParsedImportState | null>(null);

  useLibraryDialogFocus({
    open,
    containerRef: dialogRef,
    returnFocusTo,
    onClose,
  });

  useEffect(() => {
    if (!open) {
      requestSeqRef.current += 1;
      setErrorMsg(null);
      setParsed(null);
      setIdentifying(false);
      setDragging(false);
      lastInitialFileRef.current = null;
    }
  }, [open]);

  const identifyFile = useCallback(
    async (file: File) => {
      const seq = requestSeqRef.current + 1;
      requestSeqRef.current = seq;
      setErrorMsg(null);
      setParsed(null);
      setIdentifying(true);

      try {
        const result = await identifyUnifiedLabelFile(file, importHost);
        if (requestSeqRef.current !== seq) return;
        if (!result.ok) {
          setErrorMsg(result.errorMessage);
          return;
        }
        setParsed(result.parsed);
      } finally {
        if (requestSeqRef.current === seq) {
          setIdentifying(false);
        }
      }
    },
    [importHost],
  );

  useEffect(() => {
    if (open && initialFile && initialFile !== lastInitialFileRef.current) {
      lastInitialFileRef.current = initialFile;
      void identifyFile(initialFile);
    }
  }, [open, initialFile, identifyFile]);

  const handleFileInput = (e: ChangeEvent<HTMLInputElement>) => {
    const file = e.target.files?.[0];
    e.target.value = "";
    if (file) void identifyFile(file);
  };

  const handleDrop = (e: DragEvent<HTMLElement>) => {
    e.preventDefault();
    setDragging(false);
    const file = e.dataTransfer.files?.[0];
    if (file) void identifyFile(file);
  };

  const handleConfirmImport = async () => {
    if (!parsed?.document) return;
    // Unsaved work is stored as a draft (or the user declines) before the canvas is replaced.
    if (
      importHost?.prepareReplaceDocument &&
      !(await importHost.prepareReplaceDocument("import"))
    ) {
      return;
    }
    const previousMode: UnifiedColorMode = store.getState().document.color_mode;
    const loaded = store.getState().loadDocument(parsed.document);
    if (!loaded.ok) {
      const msg = t("uLib.import.invalidFile");
      setErrorMsg(msg);
      onError?.(msg);
      return;
    }

    const baseName = stripExtension(parsed.filename);
    if (baseName) {
      store.getState().setDocumentName(baseName);
    }

    const higher = isHigherColorMode(loaded.value.color_mode, previousMode);
    const exceeds = exceedsColorMode(loaded.value.color_mode, deviceMaxColorMode);
    if (higher || exceeds) {
      await onRequestColorModeChange?.({
        source: "import",
        previousMode,
        targetMode: loaded.value.color_mode,
        deviceMaxColorMode,
        exceedsDevice: exceeds,
        itemName: baseName || parsed.filename,
      });
    }

    const info: ImportedLabelInfo = {
      filename: parsed.filename,
      format: parsed.format,
      document: loaded.value,
      migratedFrom: parsed.migratedFrom,
      warnings: parsed.warnings,
    };
    onImported?.(info);
    onNotice?.(
      parsed.warnings.length > 0
        ? t("uPolish.import.successWithWarnings")
        : t("uLib.import.success"),
    );
    onClose();
  };

  const doc = parsed?.document ?? null;
  const symbolState = useThumbSymbolLibrary({
    symbolLibrary,
    symbolLoader,
    needed: open && documentHasSymbols(doc),
  });

  if (!open) return null;

  const exceeds = doc ? exceedsColorMode(doc.color_mode, deviceMaxColorMode) : false;

  return (
    <div className={`ce-root ${styles.backdrop}`} data-testid="label-import-modal">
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
        className={`${styles.dialog} ${styles.dialogCompact}`}
      >
        <div className={styles.header}>
          <div className={styles.titleGroup}>
            <LibraryIcon name="importFile" size={16} />
            <h2 id={titleId} className={styles.title}>
              {t("uLib.import.title")}
            </h2>
          </div>
          <IconButton
            icon="close"
            label={t("uLib.close")}
            size="compact"
            data-testid="import-modal-close"
            onClick={onClose}
          />
        </div>

        <div className={styles.body}>
          <input
            ref={fileInputRef}
            type="file"
            accept={UNIFIED_LABEL_IMPORT_ACCEPT}
            className={styles.hiddenInput}
            data-testid="import-file-input"
            onChange={handleFileInput}
          />

          <section
            aria-label={t("uLib.import.dropHint")}
            className={dragging ? `${styles.dropzone} ${styles.dropzoneActive}` : styles.dropzone}
            data-testid="import-dropzone"
            onDragOver={(e) => {
              e.preventDefault();
              setDragging(true);
            }}
            onDragLeave={() => setDragging(false)}
            onDrop={handleDrop}
          >
            <LibraryIcon name="importFile" size={24} />
            <p className={styles.dropHint}>{t("uLib.import.dropHint")}</p>
            <p className={styles.dropSub}>{t("uLib.import.formats")}</p>
            <button
              type="button"
              className={styles.btn}
              disabled={identifying}
              data-testid="import-pick-btn"
              onClick={() => fileInputRef.current?.click()}
            >
              {parsed ? t("uLib.import.reselect") : t("uLib.import.pickFile")}
            </button>
          </section>

          {identifying && (
            <div className={styles.noMatchBar} data-testid="import-identifying">
              {t("uLib.import.identifying")}
            </div>
          )}

          {errorMsg && <NoticeBanner tone="error" message={errorMsg} testId="import-error" />}

          {parsed && (
            <>
              {doc ? (
                <div className={styles.importPreviewBox} data-testid="import-preview-card">
                  <div className={styles.importThumbStage}>
                    <DocumentThumbSvg
                      document={doc}
                      barcodeLoader={thumbBarcodeLoader}
                      symbolLibrary={symbolState.symbolLibrary}
                      symbolLoading={symbolState.loading}
                      className={styles.thumbSvg}
                    />
                  </div>
                  <div className={styles.metaGrid}>
                    <div className={styles.metaCell}>
                      <span className={styles.metaKey}>{t("uLib.import.format")}</span>
                      <span className={styles.metaVal} data-testid="import-format-value">
                        {parsed.formatLabel}
                      </span>
                    </div>
                    <div className={styles.metaCell}>
                      <span className={styles.metaKey}>{t("uLib.import.colorMode")}</span>
                      <span className={styles.metaVal}>
                        {t(`colorMode.${doc.color_mode}`)}
                        {exceeds ? ` · ${t("uLib.exceedsDevice")}` : ""}
                      </span>
                    </div>
                    <div className={styles.metaCell}>
                      <span className={styles.metaKey}>{t("uLib.import.canvasSize")}</span>
                      <span className={styles.metaVal}>
                        {t("uLib.sizeMm", {
                          width: Number(doc.canvas.width_mm.toFixed(1)),
                          height: Number(doc.canvas.height_mm.toFixed(1)),
                        })}
                      </span>
                    </div>
                    <div className={styles.metaCell}>
                      <span className={styles.metaKey}>{t("uLib.import.objectCount")}</span>
                      <span className={styles.metaVal} data-testid="import-objects-count">
                        {t("uLib.objectsCount", {
                          count: doc.objects.length + doc.table_groups.length,
                        })}
                      </span>
                    </div>
                  </div>
                </div>
              ) : (
                <div className={styles.bannerWarn} data-testid="import-unsupported-banner">
                  <span>{t("uLib.import.unsupported")}</span>
                  <span className={styles.badge}>{parsed.formatLabel}</span>
                </div>
              )}

              {parsed.warnings.length > 0 && (
                <ul className={styles.warningList} data-testid="import-warnings-list">
                  {parsed.warnings.map((w, idx) => (
                    <li key={`${String(idx)}-${w.slice(0, 16)}`}>{w}</li>
                  ))}
                </ul>
              )}
            </>
          )}
        </div>

        <div className={styles.footer}>
          <button
            type="button"
            className={styles.btn}
            data-testid="import-cancel-btn"
            onClick={onClose}
          >
            {t("uLib.cancel")}
          </button>
          <button
            type="button"
            className={`${styles.btn} ${styles.btnPrimary}`}
            disabled={!parsed?.editable || !doc || identifying}
            data-testid="import-confirm-btn"
            onClick={() => void handleConfirmImport()}
          >
            {t("uLib.import.confirm")}
          </button>
        </div>
      </div>
    </div>
  );
}
