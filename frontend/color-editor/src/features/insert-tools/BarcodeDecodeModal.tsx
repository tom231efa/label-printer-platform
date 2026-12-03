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
import { formatErrorMessage } from "../../host/bridge.ts";
import type { BarcodeDecodeResponse } from "../../host/unified-host-types.ts";
import { t, translateUnifiedStoreError } from "../../i18n/index.ts";
import type { UnifiedImageObject } from "../../model/index.ts";
import {
  selectUnifiedDocument,
  selectUnifiedSelectedIds,
  type UnifiedEditorStoreApi,
  unifiedEditorStore,
  useUnifiedEditorStore,
} from "../../store/index.ts";
import { IconButton, NoticeBanner } from "../../ui/index.ts";
import {
  type BarcodeCatalogLike,
  blobToBase64,
  extractBase64FromDataUrl,
  extractImageFileFromClipboard,
  FALLBACK_BARCODE_CATALOG,
  isEditableElement,
  MAX_BARCODE_IMAGE_BYTES,
  type NormalizedBarcodeDecodeItem,
  normalizeBarcodeDecodeResults,
} from "./barcode-decode.ts";
import styles from "./InsertToolsModal.module.css";

export interface BarcodeDecodeModalProps {
  readonly open: boolean;
  readonly store?: UnifiedEditorStoreApi;
  readonly decodeBarcode: (
    payloadBase64: string,
    options?: { readonly signal?: AbortSignal },
  ) => Promise<BarcodeDecodeResponse>;
  readonly loadImageBlob?: (assetId: string, signal?: AbortSignal) => Promise<Blob>;
  readonly barcodeTypes?: readonly BarcodeCatalogLike[];
  readonly selectedIds?: readonly string[];
  readonly onClose: () => void;
  readonly onNotify?: (message: string) => void;
  readonly onError?: (message: string) => void;
}

export function BarcodeDecodeModal({
  open,
  store = unifiedEditorStore,
  decodeBarcode,
  loadImageBlob,
  barcodeTypes,
  selectedIds: selectedIdsProp,
  onClose,
  onNotify,
  onError,
}: BarcodeDecodeModalProps) {
  const titleId = useId();
  const uid = useId();
  const fileInputRef = useRef<HTMLInputElement | null>(null);
  const requestSeqRef = useRef(0);
  const abortRef = useRef<AbortController | null>(null);
  const previewRevokeRef = useRef<(() => void) | null>(null);
  const onCloseRef = useRef(onClose);
  onCloseRef.current = onClose;

  const doc = useUnifiedEditorStore(selectUnifiedDocument, store);
  const storeSelectedIds = useUnifiedEditorStore(selectUnifiedSelectedIds, store);
  const effectiveSelectedIds = selectedIdsProp ?? storeSelectedIds;

  const selectedImageObject = useMemo<UnifiedImageObject | null>(() => {
    if (effectiveSelectedIds.length === 0) return null;
    const idSet = new Set(effectiveSelectedIds);
    for (const obj of doc.objects) {
      if (obj.type === "image" && idSet.has(obj.id)) {
        return obj;
      }
    }
    return null;
  }, [doc.objects, effectiveSelectedIds]);

  const catalogOptions = useMemo<readonly BarcodeCatalogLike[]>(
    () => (barcodeTypes && barcodeTypes.length > 0 ? barcodeTypes : FALLBACK_BARCODE_CATALOG),
    [barcodeTypes],
  );

  const catalogLabelMap = useMemo(() => {
    const map = new Map<string, string>();
    for (const item of catalogOptions) {
      map.set(item.id, item.name);
    }
    return map;
  }, [catalogOptions]);

  const [dragging, setDragging] = useState(false);
  const [decoding, setDecoding] = useState(false);
  const [hasDecodedOnce, setHasDecodedOnce] = useState(false);
  const [previewUrl, setPreviewUrl] = useState<string | null>(null);
  const [results, setResults] = useState<readonly NormalizedBarcodeDecodeItem[]>([]);
  const [warnings, setWarnings] = useState<readonly string[]>([]);
  const [activeIndex, setActiveIndex] = useState(0);
  const [draftSymbology, setDraftSymbology] = useState("CODE_128");
  const [draftContent, setDraftContent] = useState("");
  const [errorMessage, setErrorMessage] = useState<string | null>(null);

  const clearPreview = useCallback(() => {
    previewRevokeRef.current?.();
    previewRevokeRef.current = null;
    setPreviewUrl(null);
  }, []);

  const setPreviewFromBlob = useCallback(
    (blob: Blob) => {
      clearPreview();
      if (typeof URL.createObjectURL === "function") {
        const url = URL.createObjectURL(blob);
        previewRevokeRef.current = () => URL.revokeObjectURL(url);
        setPreviewUrl(url);
      }
    },
    [clearPreview],
  );

  const setPreviewFromDataUrl = useCallback(
    (dataUrl: string) => {
      clearPreview();
      setPreviewUrl(dataUrl);
    },
    [clearPreview],
  );

  const runDecodeBase64 = useCallback(
    async (payloadBase64: string, seq: number, controller: AbortController) => {
      try {
        const response = await decodeBarcode(payloadBase64, { signal: controller.signal });
        if (requestSeqRef.current !== seq) return;
        const normalized = normalizeBarcodeDecodeResults(response, catalogOptions);
        const nextWarnings = Array.isArray(response?.warnings)
          ? response.warnings.filter(
              (w): w is string => typeof w === "string" && w.trim().length > 0,
            )
          : [];
        setResults(normalized);
        setWarnings(nextWarnings);
        setHasDecodedOnce(true);
        setActiveIndex(0);
        if (normalized[0]) {
          setDraftSymbology(normalized[0].symbology);
          setDraftContent(normalized[0].content);
        } else {
          setDraftContent("");
        }
      } catch (err) {
        if (requestSeqRef.current !== seq || controller.signal.aborted) return;
        const msg = formatErrorMessage(err, t("uInsertTools.decode.failed"));
        setErrorMessage(msg);
        onError?.(msg);
      } finally {
        if (requestSeqRef.current === seq) {
          setDecoding(false);
        }
      }
    },
    [catalogOptions, decodeBarcode, onError],
  );

  const decodeFromFile = useCallback(
    async (file: File) => {
      if (!file || file.size === 0) {
        setErrorMessage(t("uInsertTools.decode.invalidFile"));
        return;
      }
      if (file.size > MAX_BARCODE_IMAGE_BYTES) {
        setErrorMessage(t("uInsertTools.decode.fileTooLarge"));
        return;
      }
      if (file.type && !file.type.startsWith("image/")) {
        setErrorMessage(t("uInsertTools.decode.invalidFile"));
        return;
      }

      abortRef.current?.abort();
      const controller = new AbortController();
      abortRef.current = controller;
      const seq = requestSeqRef.current + 1;
      requestSeqRef.current = seq;

      setErrorMessage(null);
      setResults([]);
      setWarnings([]);
      setHasDecodedOnce(false);
      setDecoding(true);
      setPreviewFromBlob(file);

      let payloadBase64: string;
      try {
        payloadBase64 = await blobToBase64(file);
      } catch {
        if (requestSeqRef.current === seq) {
          setDecoding(false);
          setErrorMessage(t("uInsertTools.decode.readFailed"));
        }
        return;
      }
      if (requestSeqRef.current !== seq) return;
      if (!payloadBase64) {
        setDecoding(false);
        setErrorMessage(t("uInsertTools.decode.invalidFile"));
        return;
      }
      await runDecodeBase64(payloadBase64, seq, controller);
    },
    [runDecodeBase64, setPreviewFromBlob],
  );

  const decodeSelectedImage = useCallback(async () => {
    if (!selectedImageObject) return;

    abortRef.current?.abort();
    const controller = new AbortController();
    abortRef.current = controller;
    const seq = requestSeqRef.current + 1;
    requestSeqRef.current = seq;

    setErrorMessage(null);
    setResults([]);
    setWarnings([]);
    setHasDecodedOnce(false);
    setDecoding(true);

    try {
      let payloadBase64: string | null = null;
      const inline = selectedImageObject.inline_original ?? selectedImageObject.inline_source;
      if (selectedImageObject.asset_id && loadImageBlob) {
        const blob = await loadImageBlob(selectedImageObject.asset_id, controller.signal);
        if (requestSeqRef.current !== seq) return;
        setPreviewFromBlob(blob);
        payloadBase64 = await blobToBase64(blob);
      } else if (inline) {
        setPreviewFromDataUrl(inline);
        payloadBase64 = extractBase64FromDataUrl(inline);
      }
      if (requestSeqRef.current !== seq) return;
      if (!payloadBase64) {
        setDecoding(false);
        setErrorMessage(t("uInsertTools.decode.readFailed"));
        return;
      }
      await runDecodeBase64(payloadBase64, seq, controller);
    } catch (err) {
      if (requestSeqRef.current !== seq || controller.signal.aborted) return;
      setDecoding(false);
      const msg = formatErrorMessage(err, t("uInsertTools.decode.readFailed"));
      setErrorMessage(msg);
      onError?.(msg);
    }
  }, [
    loadImageBlob,
    onError,
    runDecodeBase64,
    selectedImageObject,
    setPreviewFromBlob,
    setPreviewFromDataUrl,
  ]);

  useEffect(() => {
    if (!open) {
      abortRef.current?.abort();
      abortRef.current = null;
      requestSeqRef.current += 1;
      clearPreview();
      setDragging(false);
      setDecoding(false);
      setHasDecodedOnce(false);
      setResults([]);
      setWarnings([]);
      setActiveIndex(0);
      setDraftSymbology("CODE_128");
      setDraftContent("");
      setErrorMessage(null);
      return;
    }

    const prevFocus = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        event.preventDefault();
        onCloseRef.current();
      }
    };
    const handlePaste = (event: ClipboardEvent) => {
      if (isEditableElement(event.target)) return;
      const file = extractImageFileFromClipboard(event.clipboardData);
      if (!file) return;
      event.preventDefault();
      void decodeFromFile(file);
    };

    window.addEventListener("keydown", handleKeyDown);
    window.addEventListener("paste", handlePaste);
    return () => {
      window.removeEventListener("keydown", handleKeyDown);
      window.removeEventListener("paste", handlePaste);
      prevFocus?.focus();
    };
  }, [open, clearPreview, decodeFromFile]);

  const handleFileInput = (event: ChangeEvent<HTMLInputElement>) => {
    const file = event.target.files?.[0];
    event.target.value = "";
    if (file) void decodeFromFile(file);
  };

  const handleDrop = (event: DragEvent<HTMLElement>) => {
    event.preventDefault();
    setDragging(false);
    const file = event.dataTransfer.files?.[0];
    if (file) void decodeFromFile(file);
  };

  const handleSelectResult = (index: number) => {
    const item = results[index];
    if (!item) return;
    setActiveIndex(index);
    setDraftSymbology(item.symbology);
    setDraftContent(item.content);
    setErrorMessage(null);
  };

  const handleInsert = () => {
    const content = draftContent.trim();
    if (!content) {
      setErrorMessage(t("uInsertTools.decode.noContent"));
      return;
    }
    const res = store
      .getState()
      .createAndAddObject("barcode", { symbology: draftSymbology, content }, { select: true });
    if (!res.ok) {
      const msg = translateUnifiedStoreError(res.code);
      setErrorMessage(msg);
      onError?.(msg);
      return;
    }
    onNotify?.(t("uInsertTools.decode.inserted"));
    onClose();
  };

  if (!open) return null;

  const activeItem = results[activeIndex] ?? null;
  const canDecodeSelected = Boolean(
    selectedImageObject &&
      ((selectedImageObject.asset_id && loadImageBlob) ||
        selectedImageObject.inline_original ||
        selectedImageObject.inline_source),
  );
  const canInsert = !decoding && results.length > 0 && draftContent.trim().length > 0;

  return (
    <div className={styles.backdrop} data-testid="barcode-decode-backdrop">
      <button
        type="button"
        className={styles.backdropDismiss}
        tabIndex={-1}
        aria-label={t("uInsertTools.close")}
        onClick={onClose}
      />

      <div
        role="dialog"
        aria-modal="true"
        aria-labelledby={titleId}
        className={styles.dialog}
        data-testid="barcode-decode-modal"
      >
        <div className={styles.header}>
          <div className={styles.titleRow}>
            <h2 id={titleId} className={styles.title}>
              {t("uInsertTools.decode.title")}
            </h2>
          </div>
          <IconButton
            icon="close"
            label={t("uInsertTools.close")}
            size="compact"
            onClick={onClose}
            data-testid="barcode-decode-close"
          />
        </div>

        <div className={styles.body}>
          <input
            ref={fileInputRef}
            type="file"
            accept="image/*"
            className={styles.hiddenInput}
            data-testid="barcode-decode-file-input"
            onChange={handleFileInput}
          />

          <section
            aria-label={t("uInsertTools.decode.dropHint")}
            className={dragging ? `${styles.dropzone} ${styles.dropzoneActive}` : styles.dropzone}
            data-testid="barcode-decode-dropzone"
            onDragOver={(e) => {
              e.preventDefault();
              setDragging(true);
            }}
            onDragLeave={() => setDragging(false)}
            onDrop={handleDrop}
          >
            <p className={styles.dropHint}>{t("uInsertTools.decode.dropHint")}</p>
            <div className={styles.dropActions}>
              <button
                type="button"
                className={`${styles.btn} ${styles.smallBtn}`}
                disabled={decoding}
                data-testid="barcode-decode-pick-btn"
                onClick={() => fileInputRef.current?.click()}
              >
                {previewUrl
                  ? t("uInsertTools.decode.reselect")
                  : t("uInsertTools.decode.pickImage")}
              </button>
              {canDecodeSelected && (
                <button
                  type="button"
                  className={`${styles.btn} ${styles.smallBtn}`}
                  disabled={decoding}
                  data-testid="barcode-decode-selected-btn"
                  onClick={() => {
                    void decodeSelectedImage();
                  }}
                >
                  {t("uInsertTools.decode.useSelected")}
                </button>
              )}
            </div>
          </section>

          {previewUrl && (
            <div className={styles.previewBox} data-testid="barcode-decode-preview">
              <img
                src={previewUrl}
                alt={t("uInsertTools.decode.previewAlt")}
                className={styles.previewImage}
              />
            </div>
          )}

          {decoding && (
            <div className={styles.statusBox} role="status" data-testid="barcode-decode-loading">
              {t("uInsertTools.decode.decoding")}
            </div>
          )}

          {!decoding && hasDecodedOnce && results.length === 0 && (
            <div className={styles.warnBox} data-testid="barcode-decode-empty">
              <div>{t("uInsertTools.decode.empty")}</div>
              {warnings.length > 0 && (
                <ul className={styles.warningList} data-testid="barcode-decode-warnings">
                  {warnings.map((w, idx) => (
                    <li key={`${String(idx)}-${w.slice(0, 12)}`}>{w}</li>
                  ))}
                </ul>
              )}
            </div>
          )}

          {!decoding && results.length > 0 && (
            <>
              <div className={styles.sectionHeader}>
                <span className={styles.sectionTitle}>
                  {t("uInsertTools.decode.resultsTitle", { count: results.length })}
                </span>
                {activeItem && !activeItem.supported && (
                  <span
                    className={`${styles.badge} ${styles.badgeWarn}`}
                    data-testid="barcode-decode-fallback-note"
                  >
                    {t("uInsertTools.decode.fallbackNote")}
                  </span>
                )}
              </div>

              <ul className={styles.resultList} data-testid="barcode-decode-results">
                {results.map((item, idx) => (
                  <li key={item.id}>
                    <button
                      type="button"
                      className={styles.resultItemBtn}
                      aria-pressed={idx === activeIndex}
                      data-testid={`barcode-decode-result-${String(idx)}`}
                      onClick={() => handleSelectResult(idx)}
                    >
                      <span className={styles.badge}>
                        {catalogLabelMap.get(item.symbology) ?? item.symbology}
                      </span>
                      <span className={styles.resultContent}>{item.content}</span>
                    </button>
                  </li>
                ))}
              </ul>

              <div className={styles.formGrid}>
                <div className={styles.field}>
                  <label className={styles.fieldLabel} htmlFor={`${uid}-symbology`}>
                    {t("uInsertTools.decode.symbology")}
                  </label>
                  <select
                    id={`${uid}-symbology`}
                    className={styles.select}
                    value={draftSymbology}
                    data-testid="barcode-decode-symbology"
                    onChange={(e) => setDraftSymbology(e.target.value)}
                  >
                    {catalogOptions.map((item) => (
                      <option key={item.id} value={item.id}>
                        {item.name}
                      </option>
                    ))}
                  </select>
                </div>

                <div className={styles.field}>
                  <label className={styles.fieldLabel} htmlFor={`${uid}-content`}>
                    {t("uInsertTools.decode.content")}
                  </label>
                  <input
                    id={`${uid}-content`}
                    type="text"
                    className={styles.input}
                    value={draftContent}
                    maxLength={10000}
                    data-testid="barcode-decode-content"
                    onChange={(e) => {
                      setDraftContent(e.target.value);
                      setErrorMessage(null);
                    }}
                  />
                </div>
              </div>
            </>
          )}
        </div>

        {errorMessage && (
          <NoticeBanner tone="error" message={errorMessage} testId="barcode-decode-error" />
        )}

        <div className={styles.footer}>
          <button
            type="button"
            className={styles.btn}
            data-testid="barcode-decode-cancel-btn"
            onClick={onClose}
          >
            {t("uInsertTools.cancel")}
          </button>
          <button
            type="button"
            className={`${styles.btn} ${styles.primaryBtn}`}
            disabled={!canInsert}
            data-testid="barcode-decode-insert-btn"
            onClick={handleInsert}
          >
            {t("uInsertTools.decode.insert")}
          </button>
        </div>
      </div>
    </div>
  );
}
