import { useEffect, useId, useRef, useState } from "react";
import { CoreIcon } from "./CoreIcons.tsx";
import styles from "./CoreInspector.module.css";

export interface InspectorInfoPopoverProps {
  readonly label: string;
  readonly content: string;
  readonly triggerTestId: string;
  readonly popoverTestId: string;
  readonly disabled?: boolean;
}

/**
 * Compact info-icon button that toggles a lightweight explanatory popover on click.
 * Closes on outside pointerdown or Escape (restoring keyboard focus to the trigger).
 */
export function InspectorInfoPopover({
  label,
  content,
  triggerTestId,
  popoverTestId,
  disabled = false,
}: InspectorInfoPopoverProps) {
  const [open, setOpen] = useState(false);
  const wrapRef = useRef<HTMLSpanElement | null>(null);
  const triggerRef = useRef<HTMLButtonElement | null>(null);
  const popoverId = useId();

  useEffect(() => {
    if (!open) return;
    const handlePointerDown = (event: PointerEvent) => {
      if (wrapRef.current && !wrapRef.current.contains(event.target as Node)) {
        setOpen(false);
      }
    };
    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        event.stopPropagation();
        setOpen(false);
        triggerRef.current?.focus();
      }
    };
    document.addEventListener("pointerdown", handlePointerDown);
    document.addEventListener("keydown", handleKeyDown);
    return () => {
      document.removeEventListener("pointerdown", handlePointerDown);
      document.removeEventListener("keydown", handleKeyDown);
    };
  }, [open]);

  if (!content.trim()) return null;

  return (
    <span ref={wrapRef} className={styles.infoWrap}>
      <button
        ref={triggerRef}
        type="button"
        className={styles.infoTriggerBtn}
        aria-label={label}
        aria-expanded={open}
        aria-controls={open ? popoverId : undefined}
        title={label}
        disabled={disabled}
        data-testid={triggerTestId}
        onClick={() => setOpen((prev) => !prev)}
      >
        <CoreIcon name="info" size={14} />
      </button>
      {open && (
        <div id={popoverId} role="note" className={styles.infoPopover} data-testid={popoverTestId}>
          {content}
        </div>
      )}
    </span>
  );
}
