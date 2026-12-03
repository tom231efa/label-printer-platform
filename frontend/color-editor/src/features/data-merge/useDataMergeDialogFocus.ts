import { type RefObject, useEffect, useRef } from "react";

const FOCUSABLE_SELECTOR = [
  "a[href]",
  "button:not([disabled])",
  'input:not([disabled]):not([type="hidden"])',
  "select:not([disabled])",
  "textarea:not([disabled])",
  '[tabindex]:not([tabindex="-1"])',
].join(", ");

function isFocusable(el: HTMLElement): boolean {
  if (el.hasAttribute("disabled") || el.getAttribute("aria-hidden") === "true") return false;
  if (el.closest("[hidden]")) return false;
  if (typeof window !== "undefined" && typeof window.getComputedStyle === "function") {
    const style = window.getComputedStyle(el);
    if (style.display === "none" || style.visibility === "hidden") return false;
  }
  return true;
}

function getFocusables(root: HTMLElement): HTMLElement[] {
  return Array.from(root.querySelectorAll<HTMLElement>(FOCUSABLE_SELECTOR)).filter(isFocusable);
}

export interface UseDataMergeDialogFocusOptions {
  readonly open: boolean;
  readonly containerRef: RefObject<HTMLElement | null>;
  readonly returnFocusTo?: HTMLElement | null;
  readonly onEscape: () => void;
}

/**
 * Dialog focus lifecycle for DataMergeDialog:
 * moves focus inside on open, traps Tab inside the active alertdialog or dialog,
 * lets nested popovers/inline forms consume Escape first, and restores trigger focus on close.
 */
export function useDataMergeDialogFocus({
  open,
  containerRef,
  returnFocusTo = null,
  onEscape,
}: UseDataMergeDialogFocusOptions): void {
  const previousFocusRef = useRef<HTMLElement | null>(null);
  const returnFocusRef = useRef<HTMLElement | null>(returnFocusTo);
  returnFocusRef.current = returnFocusTo;
  const wasOpenRef = useRef(false);
  const onEscapeRef = useRef(onEscape);
  onEscapeRef.current = onEscape;

  useEffect(() => {
    if (open && !wasOpenRef.current) {
      wasOpenRef.current = true;
      const active = document.activeElement;
      previousFocusRef.current =
        returnFocusRef.current ?? (active instanceof HTMLElement ? active : null);
      const container = containerRef.current;
      if (container && !container.contains(document.activeElement)) {
        const focusables = getFocusables(container);
        const preferred =
          focusables.find((el) => !el.dataset.testid?.endsWith("-close")) ??
          focusables[0] ??
          container;
        preferred.focus({ preventScroll: true });
      }
      return;
    }
    if (!open && wasOpenRef.current) {
      wasOpenRef.current = false;
      const target = returnFocusRef.current ?? previousFocusRef.current;
      previousFocusRef.current = null;
      if (target?.isConnected) {
        target.focus({ preventScroll: true });
      }
    }
  }, [open, containerRef]);

  useEffect(() => {
    return () => {
      if (!wasOpenRef.current) return;
      wasOpenRef.current = false;
      const target = returnFocusRef.current ?? previousFocusRef.current;
      previousFocusRef.current = null;
      if (target?.isConnected) {
        target.focus({ preventScroll: true });
      }
    };
  }, []);

  useEffect(() => {
    if (!open) return;
    const handleKeyDown = (event: KeyboardEvent) => {
      const container = containerRef.current;
      if (!container) return;

      if (event.key === "Escape") {
        // Let nested PopoverMenu, inline column-rename input, or dirty cell input handle Escape first.
        const active = document.activeElement;
        const dirtyCellInput =
          active instanceof HTMLInputElement &&
          active.dataset.dataCellInput === "true" &&
          active.value !== active.defaultValue;
        if (
          !container.querySelector('[role="alertdialog"]') &&
          (dirtyCellInput ||
            container.querySelector('[role="menu"], [data-testid="data-rename-col-form"]'))
        ) {
          return;
        }
        event.preventDefault();
        event.stopPropagation();
        event.stopImmediatePropagation();
        onEscapeRef.current();
        return;
      }

      if (event.key !== "Tab") return;
      const trapRoot = container.querySelector<HTMLElement>('[role="alertdialog"]') ?? container;
      const focusables = getFocusables(trapRoot);
      if (focusables.length === 0) {
        event.preventDefault();
        trapRoot.focus({ preventScroll: true });
        return;
      }
      const first = focusables[0];
      const last = focusables[focusables.length - 1];
      const active = document.activeElement;
      const inside = active instanceof Node && trapRoot.contains(active);
      if (event.shiftKey) {
        if (!inside || active === first || active === trapRoot) {
          event.preventDefault();
          last?.focus({ preventScroll: true });
        }
      } else if (!inside || active === last) {
        event.preventDefault();
        first?.focus({ preventScroll: true });
      }
    };
    window.addEventListener("keydown", handleKeyDown, true);
    return () => window.removeEventListener("keydown", handleKeyDown, true);
  }, [open, containerRef]);
}
