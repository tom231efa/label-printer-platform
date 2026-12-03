/**
 * Page-ribbon tiling entry delegating directly to P5-2 `TileSelectModal` over the single
 * shared `UnifiedTilingState` so Page ribbon and `UnifiedPrintDialog` stay 100% in sync,
 * while gating non-continuous / unsupported media via `evaluateTilingSupport` (P-20).
 */
import { useEffect, useId, useMemo, useRef } from "react";
import {
  evaluateTilingSupport,
  TileSelectModal,
  toUnifiedCapabilities,
  type UnifiedPrintDraftSettings,
  type UnifiedTilingState,
} from "../features/print-dialog/index.ts";
import type { PrinterPrintCapabilities, PrinterSummary } from "../host/unified-host-types.ts";
import { t } from "../i18n/index.ts";
import type { UnifiedDocument } from "../model/index.ts";
import type { PrintModeProfile } from "../shared-mono/index.ts";
import { IconButton } from "../ui/index.ts";
import styles from "./UnifiedEditorApp.module.css";

const FOCUSABLE_SELECTOR =
  'button:not(:disabled), [href], input:not(:disabled), select:not(:disabled), textarea:not(:disabled), [tabindex]:not([tabindex="-1"])';

export interface UnifiedTilingModalProps {
  readonly open: boolean;
  readonly document: UnifiedDocument;
  readonly printer?: PrinterSummary | null;
  readonly capabilities: PrinterPrintCapabilities | null;
  readonly profile: PrintModeProfile | null;
  readonly settings?: Partial<UnifiedPrintDraftSettings> | null;
  readonly value: UnifiedTilingState;
  readonly returnFocusTo?: HTMLElement | null;
  readonly onChange: (next: UnifiedTilingState) => void;
  readonly onClose: () => void;
}

export function UnifiedTilingModal({
  open,
  document: doc,
  printer = null,
  capabilities,
  profile,
  settings = null,
  value,
  returnFocusTo = null,
  onChange,
  onClose,
}: UnifiedTilingModalProps) {
  const titleId = useId();
  const dialogRef = useRef<HTMLDivElement | null>(null);
  const closeBtnRef = useRef<HTMLButtonElement | null>(null);
  const onCloseRef = useRef(onClose);
  onCloseRef.current = onClose;
  const returnFocusRef = useRef<HTMLElement | null>(returnFocusTo);
  returnFocusRef.current = returnFocusTo;

  const unifiedCaps = useMemo(
    () => (capabilities ? toUnifiedCapabilities(capabilities) : null),
    [capabilities],
  );
  const support = useMemo(
    () =>
      evaluateTilingSupport({
        printer,
        capabilities: unifiedCaps,
        profile,
        settings,
      }),
    [printer, unifiedCaps, profile, settings],
  );

  const showUnsupported = open && !support.supported;

  useEffect(() => {
    if (!showUnsupported) return;
    const prevFocus =
      returnFocusRef.current ??
      (document.activeElement instanceof HTMLElement ? document.activeElement : null);
    closeBtnRef.current?.focus();

    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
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
  }, [showUnsupported]);

  if (!open) return null;

  if (!support.supported) {
    const reasonText = support.reasonKey
      ? t(support.reasonKey)
      : support.rawReason || t("uPrint.tile.unsupported");
    return (
      <div className={styles.modalBackdrop} data-testid="unified-tiling-unsupported-backdrop">
        <div
          ref={dialogRef}
          role="dialog"
          aria-modal="true"
          aria-labelledby={titleId}
          className={styles.modalCard}
          data-testid="unified-tiling-unsupported-modal"
        >
          <div className={styles.modalHeader}>
            <h3 id={titleId} className={styles.modalTitle}>
              {t("uPrint.tile.title")}
            </h3>
            <IconButton icon="close" label={t("shell.dismiss")} size="compact" onClick={onClose} />
          </div>
          <div className={styles.modalBody}>
            <p data-testid="unified-tiling-unsupported-reason">{reasonText}</p>
          </div>
          <div className={styles.modalFooter}>
            <button
              ref={closeBtnRef}
              type="button"
              className={`${styles.btn} ${styles.btnPrimary}`}
              data-testid="unified-tiling-unsupported-close"
              onClick={onClose}
            >
              {t("shell.dismiss")}
            </button>
          </div>
        </div>
      </div>
    );
  }

  return (
    <TileSelectModal
      open={open}
      doc={doc}
      capabilities={unifiedCaps}
      profile={profile}
      value={value}
      onApply={onChange}
      onClose={onClose}
    />
  );
}
