import { type FormEvent, useEffect, useId, useRef, useState } from "react";
import { t } from "../i18n/index.ts";
import { IconButton } from "../ui/index.ts";
import styles from "./UnifiedEditorApp.module.css";

export interface UnifiedSaveAsModalProps {
  readonly open: boolean;
  readonly initialName: string;
  readonly busy?: boolean;
  readonly returnFocusTo?: HTMLElement | null;
  readonly onConfirm: (name: string) => void | Promise<void>;
  readonly onClose: () => void;
}

const FOCUSABLE_SELECTOR =
  'button:not(:disabled), [href], input:not(:disabled), select:not(:disabled), textarea:not(:disabled), [tabindex]:not([tabindex="-1"])';

export function UnifiedSaveAsModal({
  open,
  initialName,
  busy = false,
  returnFocusTo = null,
  onConfirm,
  onClose,
}: UnifiedSaveAsModalProps) {
  const titleId = useId();
  const inputId = useId();
  const dialogRef = useRef<HTMLFormElement | null>(null);
  const inputRef = useRef<HTMLInputElement | null>(null);
  const busyRef = useRef(busy);
  busyRef.current = busy;
  const onCloseRef = useRef(onClose);
  onCloseRef.current = onClose;
  const returnFocusRef = useRef<HTMLElement | null>(returnFocusTo);
  returnFocusRef.current = returnFocusTo;
  const [name, setName] = useState(initialName);

  useEffect(() => {
    if (open) setName(initialName);
  }, [open, initialName]);

  useEffect(() => {
    if (!open) return;
    const prevFocus =
      returnFocusRef.current ??
      (document.activeElement instanceof HTMLElement ? document.activeElement : null);
    inputRef.current?.focus();
    inputRef.current?.select();

    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape" && !busyRef.current) {
        event.preventDefault();
        event.stopPropagation();
        event.stopImmediatePropagation();
        onCloseRef.current();
        return;
      }
      if (event.key === "Tab") {
        const container = dialogRef.current;
        if (!container) return;
        const focusables = Array.from(container.querySelectorAll<HTMLElement>(FOCUSABLE_SELECTOR));
        const first = focusables[0];
        const last = focusables[focusables.length - 1];
        if (!first || !last) return;
        const active = document.activeElement;
        if (event.shiftKey) {
          if (active === first || !container.contains(active)) {
            event.preventDefault();
            last.focus();
          }
        } else if (active === last || !container.contains(active)) {
          event.preventDefault();
          first.focus();
        }
      }
    };
    window.addEventListener("keydown", onKeyDown, true);
    return () => {
      window.removeEventListener("keydown", onKeyDown, true);
      if (prevFocus?.isConnected) prevFocus.focus();
    };
  }, [open]);

  if (!open) return null;

  const trimmed = name.trim();
  const handleSubmit = (event: FormEvent) => {
    event.preventDefault();
    if (!trimmed || busy) return;
    void onConfirm(trimmed);
  };

  return (
    <div className={styles.modalBackdrop} data-testid="unified-save-as-modal-backdrop">
      <form
        ref={dialogRef}
        role="dialog"
        aria-modal="true"
        aria-labelledby={titleId}
        className={styles.modalCard}
        data-testid="unified-save-as-modal"
        onSubmit={handleSubmit}
      >
        <div className={styles.modalHeader}>
          <h3 id={titleId} className={styles.modalTitle}>
            {t("uApp.saveAs.title")}
          </h3>
          <IconButton
            icon="close"
            label={t("shell.dismiss")}
            size="compact"
            disabled={busy}
            onClick={onClose}
          />
        </div>

        <div className={styles.modalBody}>
          <div className={styles.fieldGroup}>
            <label htmlFor={inputId} className={styles.fieldLabel}>
              {t("uApp.saveAs.nameLabel")}
            </label>
            <input
              ref={inputRef}
              id={inputId}
              type="text"
              className={styles.textInput}
              value={name}
              placeholder={t("uApp.saveAs.namePlaceholder")}
              maxLength={80}
              disabled={busy}
              data-testid="unified-save-as-input"
              onChange={(e) => setName(e.target.value)}
            />
          </div>
        </div>

        <div className={styles.modalFooter}>
          <button
            type="button"
            className={styles.btn}
            disabled={busy}
            data-testid="unified-save-as-cancel"
            onClick={onClose}
          >
            {t("uApp.saveAs.cancel")}
          </button>
          <button
            type="submit"
            className={`${styles.btn} ${styles.btnPrimary}`}
            disabled={!trimmed || busy}
            data-testid="unified-save-as-confirm"
          >
            {t("uApp.saveAs.confirm")}
          </button>
        </div>
      </form>
    </div>
  );
}
