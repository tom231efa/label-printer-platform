import { useEffect, useRef } from "react";
import { t } from "../../../i18n/index.ts";
import { IconButton } from "../../../ui/index.ts";
import { UNIFIED_SHORTCUT_GROUPS } from "../shortcuts.ts";
import styles from "../UnifiedRibbon.module.css";

const FOCUSABLE_SELECTOR = [
  "a[href]",
  "button:not([disabled])",
  'input:not([disabled]):not([type="hidden"])',
  "select:not([disabled])",
  "textarea:not([disabled])",
  '[tabindex]:not([tabindex="-1"])',
].join(", ");

function getFocusableElements(container: HTMLElement): HTMLElement[] {
  return Array.from(container.querySelectorAll<HTMLElement>(FOCUSABLE_SELECTOR)).filter((el) => {
    if (el.hasAttribute("disabled") || el.getAttribute("aria-hidden") === "true") return false;
    if (el.closest("[hidden]")) return false;
    return true;
  });
}

export interface ShortcutsHelpModalProps {
  readonly open: boolean;
  readonly onClose: () => void;
}

export function ShortcutsHelpModal({ open, onClose }: ShortcutsHelpModalProps) {
  const dialogRef = useRef<HTMLDivElement | null>(null);
  const previousFocusRef = useRef<HTMLElement | null>(null);
  const wasOpenRef = useRef(false);
  const onCloseRef = useRef(onClose);
  onCloseRef.current = onClose;

  useEffect(() => {
    if (open && !wasOpenRef.current) {
      wasOpenRef.current = true;
      const active = document.activeElement;
      previousFocusRef.current = active instanceof HTMLElement ? active : null;

      const container = dialogRef.current;
      if (container && !container.contains(document.activeElement)) {
        const focusables = getFocusableElements(container);
        const preferred = focusables[0] ?? container;
        preferred.focus({ preventScroll: true });
      }
      return;
    }

    if (!open && wasOpenRef.current) {
      wasOpenRef.current = false;
      const target = previousFocusRef.current;
      previousFocusRef.current = null;
      if (target?.isConnected) {
        target.focus({ preventScroll: true });
      }
    }
  }, [open]);

  useEffect(() => {
    return () => {
      if (!wasOpenRef.current) return;
      wasOpenRef.current = false;
      const target = previousFocusRef.current;
      previousFocusRef.current = null;
      if (target?.isConnected) {
        target.focus({ preventScroll: true });
      }
    };
  }, []);

  useEffect(() => {
    if (!open) return;
    const onKeyDown = (e: KeyboardEvent) => {
      const container = dialogRef.current;
      if (!container) return;

      if (e.key === "Escape") {
        e.preventDefault();
        e.stopPropagation();
        e.stopImmediatePropagation();
        onCloseRef.current();
        return;
      }

      if (e.key !== "Tab") return;

      const focusables = getFocusableElements(container);
      if (focusables.length === 0) {
        e.preventDefault();
        container.focus({ preventScroll: true });
        return;
      }

      const first = focusables[0];
      const last = focusables[focusables.length - 1];
      const active = document.activeElement;
      const inside = active instanceof Node && container.contains(active);

      if (e.shiftKey) {
        if (!inside || active === first || active === container) {
          e.preventDefault();
          last?.focus({ preventScroll: true });
        }
      } else if (!inside || active === last) {
        e.preventDefault();
        first?.focus({ preventScroll: true });
      }
    };
    window.addEventListener("keydown", onKeyDown, true);
    return () => window.removeEventListener("keydown", onKeyDown, true);
  }, [open]);

  if (!open) return null;

  return (
    <div className={styles.shortcutsBackdrop} data-testid="ribbon-shortcuts-modal">
      <button
        type="button"
        tabIndex={-1}
        className={styles.shortcutsScrim}
        aria-label={t("uShortcuts.close")}
        onClick={onClose}
      />
      <div
        ref={dialogRef}
        tabIndex={-1}
        className={styles.shortcutsDialog}
        role="dialog"
        aria-modal="true"
        aria-label={t("uShortcuts.title")}
      >
        <div className={styles.shortcutsHead}>
          <h2 className={styles.shortcutsTitle}>{t("uShortcuts.title")}</h2>
          <IconButton
            icon="close"
            label={t("uShortcuts.close")}
            size="compact"
            onClick={onClose}
            data-testid="ribbon-shortcuts-close"
          />
        </div>
        <div className={styles.shortcutsBody}>
          {UNIFIED_SHORTCUT_GROUPS.map((group) => (
            <section key={group.id} className={styles.shortcutsSection}>
              <h3>{t(group.titleKey)}</h3>
              <dl className={styles.shortcutsList}>
                {group.items.map((item) => (
                  <div key={item.keys} className={styles.shortcutsRow}>
                    <dt>
                      <kbd className={styles.shortcutsKbd}>{item.keys}</kbd>
                    </dt>
                    <dd>{t(item.labelKey)}</dd>
                  </div>
                ))}
              </dl>
            </section>
          ))}
        </div>
      </div>
    </div>
  );
}
