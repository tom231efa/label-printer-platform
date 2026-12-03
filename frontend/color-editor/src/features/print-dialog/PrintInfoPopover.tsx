import { useEffect, useId, useRef, useState } from "react";
import { t } from "../../i18n/index.ts";
import { InfoCircleIcon } from "./UnifiedPrintIcons.tsx";
import modalStyles from "./UnifiedPrintModals.module.css";

export interface PrintInfoPopoverProps {
  readonly text: string;
  readonly testId?: string;
  readonly align?: "left" | "right";
}

/**
 * Compact circular `!` trigger that reveals an explanatory note on click/focus
 * instead of rendering permanent defensive copy inline.
 */
export function PrintInfoPopover({ text, testId, align = "left" }: PrintInfoPopoverProps) {
  const [open, setOpen] = useState(false);
  const wrapRef = useRef<HTMLSpanElement | null>(null);
  const noteId = useId();

  useEffect(() => {
    if (!open) return;
    const onPointerDown = (event: PointerEvent) => {
      if (wrapRef.current && !wrapRef.current.contains(event.target as Node)) {
        setOpen(false);
      }
    };
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        event.preventDefault();
        event.stopPropagation();
        event.stopImmediatePropagation();
        setOpen(false);
      }
    };
    document.addEventListener("pointerdown", onPointerDown);
    window.addEventListener("keydown", onKeyDown, true);
    return () => {
      document.removeEventListener("pointerdown", onPointerDown);
      window.removeEventListener("keydown", onKeyDown, true);
    };
  }, [open]);

  if (!text.trim()) return null;

  return (
    <span ref={wrapRef} className={modalStyles.infoPopoverWrap}>
      <button
        type="button"
        className={modalStyles.infoTriggerBtn}
        title={t("uPrint.infoTip")}
        aria-label={t("uPrint.infoTip")}
        aria-expanded={open}
        aria-controls={open ? noteId : undefined}
        data-testid={testId}
        onClick={() => setOpen((v) => !v)}
      >
        <InfoCircleIcon size={14} />
      </button>
      {open && (
        <span
          id={noteId}
          role="note"
          className={`${modalStyles.infoPopoverBox} ${align === "right" ? modalStyles.infoPopoverBoxRight : ""}`}
        >
          {text}
        </span>
      )}
    </span>
  );
}
