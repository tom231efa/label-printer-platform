import { type RefObject, useEffect, useRef } from "react";

const FOCUSABLE_SELECTOR = [
  "a[href]",
  "button:not([disabled])",
  'input:not([disabled]):not([type="hidden"])',
  "select:not([disabled])",
  "textarea:not([disabled])",
  '[tabindex]:not([tabindex="-1"])',
].join(", ");

function isElementFocusable(el: HTMLElement): boolean {
  if (el.hasAttribute("disabled") || el.getAttribute("aria-hidden") === "true") return false;
  if (el.closest("[hidden]")) return false;
  if (typeof window !== "undefined" && typeof window.getComputedStyle === "function") {
    const style = window.getComputedStyle(el);
    if (style.display === "none" || style.visibility === "hidden") return false;
  }
  return true;
}

function getFocusableElements(container: HTMLElement): HTMLElement[] {
  return Array.from(container.querySelectorAll<HTMLElement>(FOCUSABLE_SELECTOR)).filter(
    isElementFocusable,
  );
}

export interface UsePrintDialogFocusOptions {
  readonly open: boolean;
  readonly containerRef: RefObject<HTMLElement | null>;
  readonly suspended?: boolean;
  readonly disableEscape?: boolean;
  readonly onClose?: () => void;
}

/**
 * Manages accessible dialog keyboard lifecycle for print, tiling, and resume modals:
 * - Captures trigger element on open and moves focus inside the dialog
 * - Traps Tab / Shift+Tab within the dialog while active
 * - Closes on Escape (unless disabled or suspended by a nested child modal)
 * - Restores focus to the original trigger element when the dialog closes
 */
export function usePrintDialogFocus({
  open,
  containerRef,
  suspended = false,
  disableEscape = false,
  onClose,
}: UsePrintDialogFocusOptions): void {
  const previousFocusRef = useRef<HTMLElement | null>(null);
  const wasOpenRef = useRef(false);
  const onCloseRef = useRef(onClose);
  onCloseRef.current = onClose;

  // Capture trigger on open, move focus inside, and restore focus on close/unmount.
  useEffect(() => {
    if (open && !wasOpenRef.current) {
      wasOpenRef.current = true;
      const active = document.activeElement;
      previousFocusRef.current = active instanceof HTMLElement ? active : null;

      const container = containerRef.current;
      if (container && !container.contains(document.activeElement)) {
        const focusables = getFocusableElements(container);
        const preferred =
          container.querySelector<HTMLElement>("[data-autofocus]") ??
          focusables.find((el) => !el.hasAttribute("data-dialog-close")) ??
          focusables[0] ??
          container;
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
  }, [open, containerRef]);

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

  // Trap Tab/Shift+Tab and handle Escape while active (and not suspended by a child modal).
  useEffect(() => {
    if (!open || suspended) return;
    const handleKeyDown = (event: KeyboardEvent) => {
      const container = containerRef.current;
      if (!container) return;

      if (event.key === "Escape") {
        // Yield to open inner popovers/menus/listboxes so Escape closes the top
        // overlay first rather than dismissing the entire print dialog.
        if (container.querySelector('[role="menu"], [role="listbox"], [role="note"]')) {
          return;
        }
        event.preventDefault();
        event.stopPropagation();
        event.stopImmediatePropagation();
        if (!disableEscape && onCloseRef.current) {
          onCloseRef.current();
        }
        return;
      }

      if (event.key !== "Tab") return;

      const focusables = getFocusableElements(container);
      if (focusables.length === 0) {
        event.preventDefault();
        container.focus({ preventScroll: true });
        return;
      }

      const first = focusables[0];
      const last = focusables[focusables.length - 1];
      const active = document.activeElement;
      const inside = active instanceof Node && container.contains(active);

      if (event.shiftKey) {
        if (!inside || active === first || active === container) {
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
  }, [open, suspended, disableEscape, containerRef]);
}
