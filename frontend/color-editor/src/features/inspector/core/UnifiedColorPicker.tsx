import { t } from "../../../i18n/index.ts";
import {
  BICOLOR_BLACK,
  BICOLOR_RED,
  BICOLOR_WHITE,
  MONO_BLACK,
  MONO_WHITE,
  normalizeHexColor,
  type UnifiedColorMode,
} from "../../../model/index.ts";
import { ColorSwatchPicker } from "../../../ui/index.ts";
import styles from "./CoreInspector.module.css";

export interface UnifiedColorPickerProps {
  readonly label?: string;
  readonly value: string;
  readonly colorMode: UnifiedColorMode;
  readonly mixed?: boolean;
  readonly allowNone?: boolean;
  readonly allowTransparent?: boolean;
  readonly allowWhite?: boolean;
  readonly disabled?: boolean;
  readonly onChangeStart?: () => void;
  readonly onChange: (color: string) => void;
  readonly onChangeEnd?: () => void;
  readonly testId?: string;
}

interface PaletteEntry {
  readonly value: string;
  readonly labelKey: string;
  readonly kind: "hex" | "none" | "transparent";
}

function buildRestrictedEntries(
  colorMode: "monochrome" | "bicolor_black_red",
  allowNone: boolean,
  allowTransparent: boolean,
  allowWhite: boolean,
): readonly PaletteEntry[] {
  const entries: PaletteEntry[] = [];
  if (allowNone) {
    entries.push({ value: "none", labelKey: "uInsp.color.noColor", kind: "none" });
  }
  if (allowTransparent) {
    entries.push({
      value: "transparent",
      labelKey: "uInsp.color.transparent",
      kind: "transparent",
    });
  }
  if (colorMode === "monochrome") {
    entries.push({ value: MONO_BLACK, labelKey: "color.black", kind: "hex" });
    if (allowWhite) {
      entries.push({ value: MONO_WHITE, labelKey: "color.white", kind: "hex" });
    }
  } else {
    entries.push({ value: BICOLOR_BLACK, labelKey: "color.black", kind: "hex" });
    entries.push({ value: BICOLOR_RED, labelKey: "color.red", kind: "hex" });
    if (allowWhite) {
      entries.push({ value: BICOLOR_WHITE, labelKey: "color.white", kind: "hex" });
    }
  }
  return entries;
}

function normalizeSelectedValue(value: string): string {
  if (value === "none" || value === "transparent") return value;
  return (normalizeHexColor(value) ?? MONO_BLACK).slice(0, 7).toUpperCase();
}

/**
 * Color picker strictly constrained by `UnifiedColorMode`:
 * - monochrome: black & white only (plus optional none/transparent)
 * - bicolor_black_red: black, #D62828 red, white only (plus optional none/transparent)
 * - full_color: full HSV/HEX swatch picker (plus optional none/transparent toggle)
 */
export function UnifiedColorPicker({
  label,
  value,
  colorMode,
  mixed = false,
  allowNone = false,
  allowTransparent = false,
  allowWhite = true,
  disabled = false,
  onChangeStart,
  onChange,
  onChangeEnd,
  testId,
}: UnifiedColorPickerProps) {
  const normalized = normalizeSelectedValue(value);

  if (colorMode !== "full_color") {
    const entries = buildRestrictedEntries(colorMode, allowNone, allowTransparent, allowWhite);
    return (
      <div data-testid={testId} data-color-mode={colorMode} data-mixed={mixed ? "true" : undefined}>
        <div className={styles.row}>
          {label && <span className={styles.inlineLabel}>{label}</span>}
          <fieldset className={styles.paletteGroup} aria-label={label ?? t("color.pick")}>
            {entries.map((entry) => {
              const selected = !mixed && normalized === entry.value;
              const dotClass =
                entry.kind === "none"
                  ? `${styles.swatchDot} ${styles.swatchSlash}`
                  : entry.kind === "transparent"
                    ? `${styles.swatchDot} ${styles.swatchChecker}`
                    : styles.swatchDot;
              return (
                <button
                  key={entry.value}
                  type="button"
                  className={styles.swatchBtn}
                  aria-pressed={selected}
                  disabled={disabled}
                  title={t(entry.labelKey)}
                  data-swatch={entry.value}
                  onClick={() => onChange(entry.value)}
                >
                  <span
                    className={dotClass}
                    style={entry.kind === "hex" ? { backgroundColor: entry.value } : undefined}
                  />
                  <span>{t(entry.labelKey)}</span>
                </button>
              );
            })}
          </fieldset>
        </div>
      </div>
    );
  }

  const isSpecial = normalized === "none" || normalized === "transparent";
  const hexValue = isSpecial ? MONO_BLACK : normalized;

  return (
    <div data-testid={testId} data-color-mode="full_color" data-mixed={mixed ? "true" : undefined}>
      <div className={styles.rowTight}>
        <div className={styles.grow}>
          <ColorSwatchPicker
            label={mixed && label ? `${label} · ${t("inspector.multi.mixedColor")}` : label}
            value={hexValue}
            colorMode="full_color"
            disabled={disabled}
            testId={testId ? `${testId}-swatch` : undefined}
            onChangeStart={onChangeStart}
            onChange={(hex) => onChange(hex)}
            onChangeEnd={onChangeEnd}
          />
        </div>
        {allowNone && (
          <button
            type="button"
            className={styles.swatchBtn}
            aria-pressed={!mixed && normalized === "none"}
            disabled={disabled}
            title={t("uInsp.color.noColor")}
            data-swatch="none"
            onClick={() => onChange(normalized === "none" ? MONO_BLACK : "none")}
          >
            <span className={`${styles.swatchDot} ${styles.swatchSlash}`} />
            <span>{t("uInsp.color.noColor")}</span>
          </button>
        )}
        {allowTransparent && (
          <button
            type="button"
            className={styles.swatchBtn}
            aria-pressed={normalized === "transparent"}
            disabled={disabled}
            title={t("uInsp.color.transparent")}
            data-swatch="transparent"
            onClick={() => onChange(normalized === "transparent" ? MONO_WHITE : "transparent")}
          >
            <span className={`${styles.swatchDot} ${styles.swatchChecker}`} />
            <span>{t("uInsp.color.transparent")}</span>
          </button>
        )}
      </div>
    </div>
  );
}
