import type { ButtonHTMLAttributes, MouseEvent } from "react";
import { isEditableTarget } from "../shortcuts.ts";
import styles from "../UnifiedRibbon.module.css";
import { RibbonIcon, type RibbonIconName } from "./RibbonIcons.tsx";

/**
 * Returns keyboard focus from a ribbon control back to the canvas stage after an
 * immediate action completes, unless the action already moved focus elsewhere
 * (for example, into an opened modal or input field).
 */
export function returnRibbonFocusToCanvas(triggerEl?: HTMLElement | null): void {
  if (typeof document === "undefined") return;
  const active = document.activeElement;
  if (!(active instanceof HTMLElement) || active === document.body) return;
  if (triggerEl) {
    if (active !== triggerEl) return;
  } else {
    if (!active.closest('[data-testid="unified-ribbon"]')) return;
    if (isEditableTarget(active)) return;
  }

  const stage =
    document.querySelector<HTMLElement>('[data-testid="unified-stage-root"]') ??
    document.querySelector<HTMLElement>('[data-testid="unified-shell-canvas"]');
  if (stage && stage.tabIndex >= 0) {
    stage.focus({ preventScroll: true });
    return;
  }
  active.blur();
}

export interface RibbonButtonProps
  extends Omit<ButtonHTMLAttributes<HTMLButtonElement>, "children" | "title"> {
  readonly icon: RibbonIconName;
  /** Concise label (2-6 chars). Always used for accessible name; rendered inline when `showLabel` is true. */
  readonly label: string;
  /** Optional concise hover tooltip (defaults to `label`). */
  readonly tooltip?: string;
  readonly showLabel?: boolean;
  readonly active?: boolean;
  readonly accentIcon?: boolean;
  readonly variant?: "ghost" | "danger";
  readonly trailingChevron?: boolean;
  readonly iconSize?: number;
  readonly swatchColor?: string;
  /** Override whether clicking this button returns focus to the canvas after running `onClick`. */
  readonly returnFocusToCanvas?: boolean;
}

export function RibbonButton({
  icon,
  label,
  tooltip,
  showLabel = false,
  active,
  accentIcon = false,
  variant = "ghost",
  trailingChevron = false,
  iconSize = 16,
  swatchColor,
  returnFocusToCanvas: returnFocusProp,
  className,
  type = "button",
  onClick,
  ...rest
}: RibbonButtonProps) {
  const classes = [
    styles.cmdBtn,
    !showLabel && !trailingChevron ? styles.cmdBtnIconOnly : "",
    active ? styles.cmdBtnActive : "",
    variant === "danger" ? styles.cmdBtnDanger : "",
    className ?? "",
  ]
    .filter(Boolean)
    .join(" ");

  const shouldReturnFocus = returnFocusProp ?? (!trailingChevron && !rest["aria-haspopup"]);

  const handleClick = (event: MouseEvent<HTMLButtonElement>) => {
    const buttonEl = event.currentTarget;
    onClick?.(event);
    if (shouldReturnFocus && !event.defaultPrevented) {
      returnRibbonFocusToCanvas(buttonEl);
    }
  };

  return (
    <button
      type={type}
      className={classes}
      title={tooltip ?? label}
      aria-label={tooltip ?? label}
      aria-pressed={active !== undefined ? active : undefined}
      onClick={handleClick}
      {...rest}
    >
      <span className={styles.cmdIconWrap}>
        <RibbonIcon
          name={icon}
          size={iconSize}
          className={accentIcon ? styles.accentIcon : undefined}
        />
        {swatchColor && (
          <span
            className={styles.cmdSwatchBar}
            style={{ backgroundColor: swatchColor }}
            aria-hidden="true"
          />
        )}
      </span>
      {showLabel && <span className={styles.cmdLabel}>{label}</span>}
      {trailingChevron && <RibbonIcon name="chevronDown" size={12} className={styles.cmdChevron} />}
    </button>
  );
}
