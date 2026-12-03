import { type ReactNode, useEffect, useRef, useState } from "react";
import styles from "./PopoverMenu.module.css";

export interface PopoverMenuProps {
  readonly trigger: (props: {
    open: boolean;
    toggle: () => void;
    "aria-expanded": boolean;
    "aria-haspopup": "menu";
  }) => ReactNode;
  readonly children: (close: () => void) => ReactNode;
  readonly align?: "left" | "right";
  readonly panelClassName?: string;
  readonly panelTestId?: string;
}

export function PopoverMenu({
  trigger,
  children,
  align = "left",
  panelClassName,
  panelTestId,
}: PopoverMenuProps) {
  const [open, setOpen] = useState(false);
  const rootRef = useRef<HTMLDivElement | null>(null);
  const panelRef = useRef<HTMLDivElement | null>(null);

  useEffect(() => {
    if (!open) return;
    const onPointerDown = (e: PointerEvent) => {
      if (rootRef.current && !rootRef.current.contains(e.target as Node)) {
        setOpen(false);
      }
    };
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.defaultPrevented || e.key !== "Escape") return;
      e.preventDefault();
      e.stopPropagation();
      e.stopImmediatePropagation();
      const active = document.activeElement;
      const focusInsidePanel =
        active instanceof Node && Boolean(panelRef.current?.contains(active));
      setOpen(false);
      if (focusInsidePanel && rootRef.current) {
        const candidates = rootRef.current.querySelectorAll<HTMLElement>(
          'button:not([disabled]), [tabindex]:not([tabindex="-1"])',
        );
        for (const el of candidates) {
          if (!panelRef.current?.contains(el)) {
            el.focus({ preventScroll: true });
            break;
          }
        }
      }
    };
    document.addEventListener("pointerdown", onPointerDown);
    window.addEventListener("keydown", onKeyDown, true);
    return () => {
      document.removeEventListener("pointerdown", onPointerDown);
      window.removeEventListener("keydown", onKeyDown, true);
    };
  }, [open]);

  const panelClasses = [
    styles.panel,
    align === "right" ? styles.alignRight : "",
    panelClassName ?? "",
  ]
    .filter(Boolean)
    .join(" ");

  return (
    <div ref={rootRef} className={styles.wrapper}>
      {trigger({
        open,
        toggle: () => setOpen((v) => !v),
        "aria-expanded": open,
        "aria-haspopup": "menu",
      })}
      {open && (
        <div ref={panelRef} className={panelClasses} role="menu" data-testid={panelTestId}>
          {children(() => setOpen(false))}
        </div>
      )}
    </div>
  );
}

export { styles as popoverMenuStyles };
