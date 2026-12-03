import { type KeyboardEvent, type MutableRefObject, useEffect, useRef, useState } from "react";
import { t } from "../../i18n/index.ts";
import { COLOR_MODE_RANK, UNIFIED_COLOR_MODES, type UnifiedColorMode } from "../../model/index.ts";
import { ColorModeSwatchIcon, WarningGlyphIcon } from "./ColorModeIcons.tsx";
import styles from "./ColorModeSwitcher.module.css";

export interface ColorModeSwitcherHandle {
  readonly focus: () => void;
}

export interface ColorModeSwitcherProps {
  /** Current document color mode. */
  readonly value: UnifiedColorMode;
  /** Called when the user selects a color mode (wired to `controller.requestColorMode`). */
  readonly onSelectMode: (mode: UnifiedColorMode) => void;
  /**
   * Optional maximum color mode supported by the active device/supply.
   * Modes above this ceiling stay clickable (per §5.1) and show a subtle mismatch indicator.
   */
  readonly deviceMaxMode?: UnifiedColorMode | null;
  /** Compact variant for top action bar; default variant for Design ribbon tab. */
  readonly size?: "compact" | "default";
  /** Show the short prefix label ("色彩模式") before the segmented control. */
  readonly showLabel?: boolean;
  /** Show the trailing exceeds-supply pill when the current mode exceeds `deviceMaxMode`. */
  readonly showExceedsBadge?: boolean;
  /** Optional imperative handle allowing external entry points (e.g. status bar) to focus/highlight this switcher. */
  readonly controlRef?: MutableRefObject<ColorModeSwitcherHandle | null>;
  readonly disabled?: boolean;
  readonly className?: string;
}

const MODE_LABEL_KEYS: Readonly<Record<UnifiedColorMode, string>> = {
  monochrome: "colorMode.monochrome",
  bicolor_black_red: "colorMode.bicolor_black_red",
  full_color: "colorMode.full_color",
};

const MODE_TIP_KEYS: Readonly<Record<UnifiedColorMode, string>> = {
  monochrome: "colorMode.tip.monochrome",
  bicolor_black_red: "colorMode.tip.bicolor_black_red",
  full_color: "colorMode.tip.full_color",
};

export function ColorModeSwitcher({
  value,
  onSelectMode,
  deviceMaxMode = null,
  size = "compact",
  showLabel = false,
  showExceedsBadge = true,
  controlRef,
  disabled = false,
  className,
}: ColorModeSwitcherProps) {
  const buttonRefs = useRef<Partial<Record<UnifiedColorMode, HTMLButtonElement | null>>>({});
  const valueRef = useRef(value);
  valueRef.current = value;
  const highlightTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const [highlighted, setHighlighted] = useState(false);

  useEffect(() => {
    if (!controlRef) return;
    controlRef.current = {
      focus: () => {
        buttonRefs.current[valueRef.current]?.focus();
        setHighlighted(true);
        if (highlightTimerRef.current) clearTimeout(highlightTimerRef.current);
        highlightTimerRef.current = setTimeout(() => {
          highlightTimerRef.current = null;
          setHighlighted(false);
        }, 900);
      },
    };
    return () => {
      controlRef.current = null;
      if (highlightTimerRef.current) {
        clearTimeout(highlightTimerRef.current);
        highlightTimerRef.current = null;
      }
    };
  }, [controlRef]);

  const currentExceedsSupply =
    deviceMaxMode !== null && COLOR_MODE_RANK[value] > COLOR_MODE_RANK[deviceMaxMode];

  const handleKeyDown = (event: KeyboardEvent<HTMLButtonElement>, index: number) => {
    if (disabled) return;
    let nextIndex: number | null = null;
    if (event.key === "ArrowRight" || event.key === "ArrowDown") {
      nextIndex = (index + 1) % UNIFIED_COLOR_MODES.length;
    } else if (event.key === "ArrowLeft" || event.key === "ArrowUp") {
      nextIndex = (index - 1 + UNIFIED_COLOR_MODES.length) % UNIFIED_COLOR_MODES.length;
    } else if (event.key === "Home") {
      nextIndex = 0;
    } else if (event.key === "End") {
      nextIndex = UNIFIED_COLOR_MODES.length - 1;
    }
    if (nextIndex === null) return;

    event.preventDefault();
    const nextMode = UNIFIED_COLOR_MODES[nextIndex];
    if (!nextMode) return;
    buttonRefs.current[nextMode]?.focus();
    if (nextMode !== value) {
      onSelectMode(nextMode);
    }
  };

  const rootClass = [
    styles.wrapper,
    size === "compact" ? styles.compact : styles.regular,
    className ?? "",
  ]
    .filter(Boolean)
    .join(" ");

  return (
    <div
      className={rootClass}
      data-testid="color-mode-switcher"
      data-color-mode={value}
      data-exceeds-supply={currentExceedsSupply ? "true" : "false"}
      data-highlighted={highlighted ? "true" : "false"}
    >
      {showLabel && <span className={styles.prefixLabel}>{t("colorMode.label")}</span>}

      <fieldset
        className={highlighted ? `${styles.track} ${styles.trackHighlighted}` : styles.track}
        aria-label={t("colorMode.label")}
        disabled={disabled}
      >
        {UNIFIED_COLOR_MODES.map((mode, index) => {
          const isSelected = mode === value;
          const optionExceeds =
            deviceMaxMode !== null && COLOR_MODE_RANK[mode] > COLOR_MODE_RANK[deviceMaxMode];
          const optionClass = [
            styles.option,
            isSelected ? styles.optionActive : "",
            isSelected && mode === "bicolor_black_red" ? styles.optionActiveBicolor : "",
            isSelected && mode === "full_color" ? styles.optionActiveFullColor : "",
            optionExceeds ? styles.optionExceeds : "",
          ]
            .filter(Boolean)
            .join(" ");

          return (
            <button
              key={mode}
              ref={(el) => {
                buttonRefs.current[mode] = el;
              }}
              type="button"
              aria-pressed={isSelected}
              tabIndex={isSelected ? 0 : -1}
              disabled={disabled}
              title={optionExceeds ? t("colorMode.issue.exceedsSupply") : t(MODE_TIP_KEYS[mode])}
              className={optionClass}
              data-mode={mode}
              data-exceeds-supply={optionExceeds ? "true" : "false"}
              data-testid={`color-mode-option-${mode}`}
              onClick={() => {
                if (!disabled && mode !== value) {
                  onSelectMode(mode);
                }
              }}
              onKeyDown={(e) => handleKeyDown(e, index)}
            >
              <ColorModeSwatchIcon mode={mode} size={size === "compact" ? 11 : 13} />
              <span className={styles.optionText}>{t(MODE_LABEL_KEYS[mode])}</span>
            </button>
          );
        })}
      </fieldset>

      {currentExceedsSupply && showExceedsBadge && (
        <span
          className={styles.warningPill}
          role="status"
          title={t("colorMode.issue.exceedsSupply")}
          aria-label={t("colorMode.issue.exceedsSupply")}
          data-testid="color-mode-exceeds-supply"
        >
          <WarningGlyphIcon size={13} />
          <span>{t("colorMode.exceedsSupply")}</span>
        </span>
      )}
    </div>
  );
}
