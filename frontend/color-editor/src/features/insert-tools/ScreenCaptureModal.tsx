import { useCallback, useEffect, useId, useMemo, useRef, useState } from "react";
import { formatErrorMessage } from "../../host/bridge.ts";
import { t, translateUnifiedStoreError } from "../../i18n/index.ts";
import { UNIFIED_MAX_OBJECT_COUNT } from "../../model/index.ts";
import { type UnifiedEditorStoreApi, unifiedEditorStore } from "../../store/index.ts";
import { IconButton, NoticeBanner } from "../../ui/index.ts";
import { extractImageFileFromClipboard, isEditableElement } from "./barcode-decode.ts";
import styles from "./InsertToolsModal.module.css";
import {
  type CapturedScreenFrame,
  captureScreenFrame,
  imageFileToCapturedFrame,
  isScreenCaptureSupported,
} from "./screen-capture.ts";

export interface ScreenCaptureUploadedImage {
  readonly assetId: string;
  readonly naturalWidth: number;
  readonly naturalHeight: number;
}

export interface ScreenCaptureModalProps {
  readonly open: boolean;
  readonly store?: UnifiedEditorStoreApi;
  readonly onUploadImage: (file: File) => Promise<ScreenCaptureUploadedImage>;
  /** Hands off the inserted image object to `UnifiedCropModal` (`src/features/crop-modal/`). */
  readonly onOpenCropForObject: (objectId: string) => void;
  readonly onClose: () => void;
  readonly onNotify?: (message: string) => void;
  readonly onError?: (message: string) => void;
  /** Optional override for deterministic testing. */
  readonly captureFrame?: () => Promise<CapturedScreenFrame | null>;
  /** Optional override for environment feature detection in tests. */
  readonly isSupported?: boolean;
}

export function ScreenCaptureModal({
  open,
  store = unifiedEditorStore,
  onUploadImage,
  onOpenCropForObject,
  onClose,
  onNotify,
  onError,
  captureFrame = captureScreenFrame,
  isSupported: isSupportedProp,
}: ScreenCaptureModalProps) {
  const titleId = useId();
  const onCloseRef = useRef(onClose);
  onCloseRef.current = onClose;
  const frameRef = useRef<CapturedScreenFrame | null>(null);
  const mountedRef = useRef(true);

  const supported = useMemo(
    () => (isSupportedProp !== undefined ? isSupportedProp : isScreenCaptureSupported()),
    [isSupportedProp],
  );

  const [frame, setFrame] = useState<CapturedScreenFrame | null>(null);
  const [capturing, setCapturing] = useState(false);
  const [submitting, setSubmitting] = useState(false);
  const [errorMessage, setErrorMessage] = useState<string | null>(null);

  const replaceFrame = useCallback((next: CapturedScreenFrame | null) => {
    frameRef.current?.revoke();
    frameRef.current = next;
    setFrame(next);
  }, []);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      frameRef.current?.revoke();
      frameRef.current = null;
    };
  }, []);

  useEffect(() => {
    if (!open) {
      replaceFrame(null);
      setCapturing(false);
      setSubmitting(false);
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
      setErrorMessage(null);
      void imageFileToCapturedFrame(file)
        .then((next) => {
          if (!mountedRef.current) {
            next.revoke();
            return;
          }
          replaceFrame(next);
        })
        .catch((err) => {
          if (!mountedRef.current) return;
          const msg = formatErrorMessage(err, t("uInsertTools.capture.readFailed"));
          setErrorMessage(msg);
          onError?.(msg);
        });
    };

    window.addEventListener("keydown", handleKeyDown);
    window.addEventListener("paste", handlePaste);
    return () => {
      window.removeEventListener("keydown", handleKeyDown);
      window.removeEventListener("paste", handlePaste);
      prevFocus?.focus();
    };
  }, [open, onError, replaceFrame]);

  const handleCapture = async () => {
    if (!supported || capturing || submitting) return;
    setErrorMessage(null);
    setCapturing(true);
    try {
      const next = await captureFrame();
      if (!mountedRef.current) {
        next?.revoke();
        return;
      }
      if (next) {
        replaceFrame(next);
      }
    } catch (err) {
      if (!mountedRef.current) return;
      const msg = formatErrorMessage(err, t("uInsertTools.capture.failed"));
      setErrorMessage(msg);
      onError?.(msg);
    } finally {
      if (mountedRef.current) {
        setCapturing(false);
      }
    }
  };

  const handleInsert = async (openCropAfter: boolean) => {
    const active = frameRef.current;
    if (!active || submitting || capturing) return;

    if (store.getState().document.objects.length >= UNIFIED_MAX_OBJECT_COUNT) {
      const msg = translateUnifiedStoreError("OBJECTS_COUNT_EXCEEDED");
      setErrorMessage(msg);
      onError?.(msg);
      return;
    }

    setErrorMessage(null);
    setSubmitting(true);
    try {
      const file =
        active.blob instanceof File
          ? active.blob
          : new File([active.blob], "screenshot.png", { type: active.blob.type || "image/png" });
      const uploaded = await onUploadImage(file);
      if (!mountedRef.current) return;

      const res = store.getState().createAndAddObject(
        "image",
        {
          asset_id: uploaded.assetId,
          natural_width: uploaded.naturalWidth || active.width,
          natural_height: uploaded.naturalHeight || active.height,
        },
        { select: true },
      );
      if (!res.ok) {
        const msg = translateUnifiedStoreError(res.code);
        setErrorMessage(msg);
        onError?.(msg);
        return;
      }

      onClose();
      if (openCropAfter) {
        onOpenCropForObject(res.value.id);
      } else {
        onNotify?.(t("uInsertTools.capture.inserted"));
      }
    } catch (err) {
      if (!mountedRef.current) return;
      const msg = formatErrorMessage(err, t("ribbon.uploadFailed"));
      setErrorMessage(msg);
      onError?.(msg);
    } finally {
      if (mountedRef.current) {
        setSubmitting(false);
      }
    }
  };

  if (!open) return null;

  const busy = capturing || submitting;

  return (
    <div className={styles.backdrop} data-testid="screen-capture-backdrop">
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
        data-testid="screen-capture-modal"
      >
        <div className={styles.header}>
          <div className={styles.titleRow}>
            <h2 id={titleId} className={styles.title}>
              {t("uInsertTools.capture.title")}
            </h2>
          </div>
          <IconButton
            icon="close"
            label={t("uInsertTools.close")}
            size="compact"
            onClick={onClose}
            data-testid="screen-capture-close"
          />
        </div>

        <div className={styles.body}>
          {!supported && (
            <div className={styles.warnBox} role="status" data-testid="screen-capture-unsupported">
              {t("uInsertTools.capture.unsupported")}
            </div>
          )}

          {capturing && (
            <div className={styles.statusBox} role="status" data-testid="screen-capture-loading">
              {t("uInsertTools.capture.capturing")}
            </div>
          )}

          {!capturing && !frame && (
            <div className={styles.dropzone} data-testid="screen-capture-idle">
              <p className={styles.dropHint}>{t("uInsertTools.capture.hint")}</p>
            </div>
          )}

          {!capturing && frame && (
            <div className={styles.previewBox} data-testid="screen-capture-preview">
              {frame.previewUrl && (
                <img
                  src={frame.previewUrl}
                  alt={t("uInsertTools.capture.previewAlt")}
                  className={styles.previewImage}
                />
              )}
              {frame.width > 0 && frame.height > 0 && (
                <span className={styles.previewMeta} data-testid="screen-capture-size">
                  {t("uInsertTools.capture.size", { width: frame.width, height: frame.height })}
                </span>
              )}
            </div>
          )}
        </div>

        {errorMessage && (
          <NoticeBanner tone="error" message={errorMessage} testId="screen-capture-error" />
        )}

        <div className={styles.footer}>
          {frame && supported && (
            <div className={styles.footerLeft}>
              <button
                type="button"
                className={styles.btn}
                disabled={busy}
                data-testid="screen-capture-recapture-btn"
                onClick={() => {
                  void handleCapture();
                }}
              >
                {t("uInsertTools.capture.recapture")}
              </button>
            </div>
          )}

          <button
            type="button"
            className={styles.btn}
            disabled={submitting}
            data-testid="screen-capture-cancel-btn"
            onClick={onClose}
          >
            {t("uInsertTools.cancel")}
          </button>

          {!frame ? (
            <button
              type="button"
              className={`${styles.btn} ${styles.primaryBtn}`}
              disabled={!supported || busy}
              data-testid="screen-capture-start-btn"
              onClick={() => {
                void handleCapture();
              }}
            >
              {capturing ? t("uInsertTools.capture.capturing") : t("uInsertTools.capture.start")}
            </button>
          ) : (
            <>
              <button
                type="button"
                className={styles.btn}
                disabled={busy}
                data-testid="screen-capture-direct-insert-btn"
                onClick={() => {
                  void handleInsert(false);
                }}
              >
                {t("uInsertTools.capture.insertDirect")}
              </button>
              <button
                type="button"
                className={`${styles.btn} ${styles.primaryBtn}`}
                disabled={busy}
                data-testid="screen-capture-crop-insert-btn"
                onClick={() => {
                  void handleInsert(true);
                }}
              >
                {submitting
                  ? t("uInsertTools.capture.uploading")
                  : t("uInsertTools.capture.cropAndInsert")}
              </button>
            </>
          )}
        </div>
      </div>
    </div>
  );
}
