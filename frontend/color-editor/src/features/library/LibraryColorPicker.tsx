import { t } from "../../i18n/index.ts";
import { MONO_BLACK, MONO_WHITE, type UnifiedColorMode } from "../../model/index.ts";
import { ColorSwatchPicker } from "../../ui/index.ts";
import styles from "./LibraryDrawers.module.css";

export interface LibraryColorPickerProps {
  readonly label?: string;
  readonly value: string;
  readonly colorMode: UnifiedColorMode;
  readonly disabled?: boolean;
  readonly testId?: string;
  readonly onChange: (hex: string) => void;
  readonly onChangeStart?: () => void;
  readonly onChangeEnd?: () => void;
}

/**
 * Local mode-constrained color picker for library drawers (background/frames).
 * Enforces monochrome / black-red / full-color palette rules without cross-feature imports.
 */
export function LibraryColorPicker({
  label,
  value,
  colorMode,
  disabled = false,
  testId,
  onChange,
  onChangeStart,
  onChangeEnd,
}: LibraryColorPickerProps) {
  if (colorMode === "monochrome") {
    const normalized = value.toUpperCase();
    const swatches = [
      { hex: MONO_BLACK, label: t("color.black") },
      { hex: MONO_WHITE, label: t("color.white") },
    ] as const;
    return (
      <div className={styles.field}>
        {label && <span className={styles.fieldLabel}>{label}</span>}
        <fieldset
          className={styles.monoSwatchRow}
          aria-label={label ?? t("color.pick")}
          data-testid={testId}
        >
          {swatches.map((sw) => (
            <button
              key={sw.hex}
              type="button"
              className={styles.monoSwatchBtn}
              aria-pressed={normalized === sw.hex}
              data-swatch={sw.hex}
              disabled={disabled}
              onClick={() => {
                onChangeStart?.();
                onChange(sw.hex);
                onChangeEnd?.();
              }}
            >
              <span className={styles.monoSwatchDot} style={{ background: sw.hex }} />
              <span>{sw.label}</span>
            </button>
          ))}
        </fieldset>
      </div>
    );
  }

  return (
    <ColorSwatchPicker
      label={label}
      value={value}
      colorMode={colorMode}
      disabled={disabled}
      testId={testId}
      onChange={onChange}
      onChangeStart={onChangeStart}
      onChangeEnd={onChangeEnd}
    />
  );
}
