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

function pickInitialFocusTarget(container: HTMLElement): HTMLElement {
  const auto = container.querySelector<HTMLElement>("[data-autofocus]");
  if (auto && isFocusable(auto)) return auto;
  const focusables = getFocusables(container);
  const nonClose = focusables.find(
    (el) => !el.hasAttribute("data-dialog-close") && !el.dataset.testid?.endsWith("-close"),
  );
  return nonClose ?? focusables[0] ?? container;
}

export interface UseLibraryDialogFocusOptions {
  readonly open: boolean;
  readonly containerRef: RefObject<HTMLElement | null>;
  readonly returnFocusTo?: HTMLElement | null;
  readonly onClose: () => void;
}

/**
 * Dialog focus lifecycle for TemplateLibraryModal, DraftsModal, and UnifiedLabelImportModal:
 * moves focus into the dialog on open, traps Tab/Shift+Tab, intercepts Escape in capture phase,
 * and restores focus to the trigger element on close or lazy unmount.
 */
export function useLibraryDialogFocus({
  open,
  containerRef,
  returnFocusTo = null,
  onClose,
}: UseLibraryDialogFocusOptions): void {
  const previousFocusRef = useRef<HTMLElement | null>(null);
  const returnFocusRef = useRef<HTMLElement | null>(returnFocusTo);
  returnFocusRef.current = returnFocusTo;
  const wasOpenRef = useRef(false);
  const onCloseRef = useRef(onClose);
  onCloseRef.current = onClose;

  useEffect(() => {
    if (open && !wasOpenRef.current) {
      wasOpenRef.current = true;
      const active = document.activeElement;
      previousFocusRef.current =
        returnFocusRef.current ?? (active instanceof HTMLElement ? active : null);
      const container = containerRef.current;
      if (container && !container.contains(document.activeElement)) {
        pickInitialFocusTarget(container).focus({ preventScroll: true });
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
        event.preventDefault();
        event.stopPropagation();
        event.stopImmediatePropagation();
        onCloseRef.current();
        return;
      }

      if (event.key !== "Tab") return;
      const focusables = getFocusables(container);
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
  }, [open, containerRef]);
}
