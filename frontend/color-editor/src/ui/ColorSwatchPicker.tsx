import { colord } from "colord";
import {
  type PointerEvent as ReactPointerEvent,
  useEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import { t } from "../i18n/index.ts";
import {
  BICOLOR_BLACK,
  BICOLOR_RED,
  BICOLOR_WHITE,
  type ColorMode,
  FULL_COLOR_SWATCHES,
  normalizeHexColor,
} from "../model/index.ts";
import styles from "./ColorSwatchPicker.module.css";

export interface ColorSwatchPickerProps {
  readonly label?: string;
  readonly value: string;
  readonly colorMode: ColorMode;
  readonly disabled?: boolean;
  readonly onChangeStart?: () => void;
  readonly onChange: (hexColor: string) => void;
  readonly onChangeEnd?: () => void;
  readonly testId?: string;
}

const BICOLOR_OPTIONS = [
  { hex: BICOLOR_BLACK, labelKey: "color.black" },
  { hex: BICOLOR_RED, labelKey: "color.red" },
  { hex: BICOLOR_WHITE, labelKey: "color.white" },
] as const;

interface HsvState {
  h: number;
  s: number;
  v: number;
}

function hexToHsv(hex: string): HsvState {
  const rgb = colord(hex).toRgb();
  const r = rgb.r / 255;
  const g = rgb.g / 255;
  const b = rgb.b / 255;
  const max = Math.max(r, g, b);
  const min = Math.min(r, g, b);
  const delta = max - min;
  let h = 0;
  if (delta > 0) {
    if (max === r) h = 60 * (((g - b) / delta) % 6);
    else if (max === g) h = 60 * ((b - r) / delta + 2);
    else h = 60 * ((r - g) / delta + 4);
  }
  if (h < 0) h += 360;
  const s = max === 0 ? 0 : (delta / max) * 100;
  const v = max * 100;
  return { h, s, v };
}

function hsvToHex(h: number, s: number, v: number): string {
  const c = (v / 100) * (s / 100);
  const x = c * (1 - Math.abs(((h / 60) % 2) - 1));
  const m = v / 100 - c;
  let r1 = 0;
  let g1 = 0;
  let b1 = 0;
  if (h < 60) [r1, g1, b1] = [c, x, 0];
  else if (h < 120) [r1, g1, b1] = [x, c, 0];
  else if (h < 180) [r1, g1, b1] = [0, c, x];
  else if (h < 240) [r1, g1, b1] = [0, x, c];
  else if (h < 300) [r1, g1, b1] = [x, 0, c];
  else [r1, g1, b1] = [c, 0, x];
  return colord({
    r: Math.round((r1 + m) * 255),
    g: Math.round((g1 + m) * 255),
    b: Math.round((b1 + m) * 255),
  })
    .toHex()
    .toUpperCase();
}

function clamp01(v: number): number {
  return Math.max(0, Math.min(1, v));
}

export function ColorSwatchPicker({
  label,
  value,
  colorMode,
  disabled = false,
  onChangeStart,
  onChange,
  onChangeEnd,
  testId,
}: ColorSwatchPickerProps) {
  const normalized = (normalizeHexColor(value) ?? "#000000").slice(0, 7).toUpperCase();
  const [open, setOpen] = useState(false);
  const [hexDraft, setHexDraft] = useState(normalized);
  const [hsv, setHsv] = useState<HsvState>(() => hexToHsv(normalized));
  const draggingRef = useRef<"sat" | "hue" | null>(null);
  const satRef = useRef<HTMLDivElement | null>(null);
  const hueRef = useRef<HTMLDivElement | null>(null);

  useEffect(() => {
    setHexDraft(normalized);
    if (!draggingRef.current) {
      setHsv((prev) => {
        const next = hexToHsv(normalized);
        return next.s === 0 ? { ...next, h: prev.h } : next;
      });
    }
  }, [normalized]);

  useEffect(() => {
    if (colorMode === "bicolor_black_red") {
      setOpen(false);
    }
  }, [colorMode]);

  const pureHueHex = useMemo(() => hsvToHex(hsv.h, 100, 100), [hsv.h]);

  if (colorMode === "bicolor_black_red") {
    return (
      <div className={styles.root} data-testid={testId} data-color-mode="bicolor_black_red">
        <div className={styles.row}>
          {label && <span className={styles.label}>{label}</span>}
          <fieldset className={styles.bicolorGroup} aria-label={label ?? t("color.pick")}>
            {BICOLOR_OPTIONS.map((opt) => {
              const selected = normalized === opt.hex;
              return (
                <button
                  key={opt.hex}
                  type="button"
                  className={styles.bicolorBtn}
                  aria-pressed={selected}
                  disabled={disabled}
                  title={t(opt.labelKey)}
                  data-swatch={opt.hex}
                  onClick={() => onChange(opt.hex)}
                >
                  <span className={styles.swatchDot} style={{ backgroundColor: opt.hex }} />
                  <span>{t(opt.labelKey)}</span>
                </button>
              );
            })}
          </fieldset>
        </div>
      </div>
    );
  }

  const updateSatFromPointer = (clientX: number, clientY: number) => {
    const el = satRef.current;
    if (!el) return;
    const rect = el.getBoundingClientRect();
    if (rect.width <= 0 || rect.height <= 0) return;
    const s = clamp01((clientX - rect.left) / rect.width) * 100;
    const v = (1 - clamp01((clientY - rect.top) / rect.height)) * 100;
    const next = { h: hsv.h, s, v };
    setHsv(next);
    const hex = hsvToHex(next.h, next.s, next.v);
    setHexDraft(hex);
    onChange(hex);
  };

  const updateHueFromPointer = (clientX: number) => {
    const el = hueRef.current;
    if (!el) return;
    const rect = el.getBoundingClientRect();
    if (rect.width <= 0) return;
    const h = clamp01((clientX - rect.left) / rect.width) * 359.9;
    const next = { h, s: hsv.s, v: hsv.v };
    setHsv(next);
    const hex = hsvToHex(next.h, next.s, next.v);
    setHexDraft(hex);
    onChange(hex);
  };

  const handleSatPointerDown = (e: ReactPointerEvent<HTMLDivElement>) => {
    if (disabled) return;
    e.currentTarget.setPointerCapture?.(e.pointerId);
    draggingRef.current = "sat";
    onChangeStart?.();
    updateSatFromPointer(e.clientX, e.clientY);
  };

  const handleHuePointerDown = (e: ReactPointerEvent<HTMLDivElement>) => {
    if (disabled) return;
    e.currentTarget.setPointerCapture?.(e.pointerId);
    draggingRef.current = "hue";
    onChangeStart?.();
    updateHueFromPointer(e.clientX);
  };

  const handlePointerMove = (e: ReactPointerEvent<HTMLDivElement>) => {
    if (draggingRef.current === "sat") {
      updateSatFromPointer(e.clientX, e.clientY);
    } else if (draggingRef.current === "hue") {
      updateHueFromPointer(e.clientX);
    }
  };

  const handlePointerUp = () => {
    if (!draggingRef.current) return;
    draggingRef.current = null;
    onChangeEnd?.();
  };

  const commitHexDraft = (raw: string) => {
    const candidate = raw.trim().startsWith("#") ? raw.trim() : `#${raw.trim()}`;
    const valid = normalizeHexColor(candidate);
    if (valid) {
      const hex6 = valid.slice(0, 7).toUpperCase();
      setHexDraft(hex6);
      setHsv(hexToHsv(hex6));
      onChange(hex6);
    } else {
      setHexDraft(normalized);
    }
  };

  return (
    <div className={styles.root} data-testid={testId} data-color-mode="full_color">
      <div className={styles.row}>
        {label && <span className={styles.label}>{label}</span>}
        <button
          type="button"
          className={styles.trigger}
          disabled={disabled}
          aria-expanded={open}
          aria-label={label ? `${label} ${normalized}` : t("color.pick")}
          onClick={() => setOpen((v) => !v)}
        >
          <span className={styles.swatchDot} style={{ backgroundColor: normalized }} />
          <span className={styles.hexText}>{normalized}</span>
        </button>
      </div>

      {open && !disabled && (
        <div className={styles.popover} data-testid={testId ? `${testId}-popover` : undefined}>
          <div
            ref={satRef}
            className={styles.satBox}
            style={{ backgroundColor: pureHueHex }}
            onPointerDown={handleSatPointerDown}
            onPointerMove={handlePointerMove}
            onPointerUp={handlePointerUp}
            onPointerCancel={handlePointerUp}
          >
            <div
              className={styles.satThumb}
              style={{ left: `${hsv.s}%`, top: `${100 - hsv.v}%`, backgroundColor: normalized }}
            />
          </div>

          <div
            ref={hueRef}
            className={styles.hueBar}
            onPointerDown={handleHuePointerDown}
            onPointerMove={handlePointerMove}
            onPointerUp={handlePointerUp}
            onPointerCancel={handlePointerUp}
          >
            <div
              className={styles.hueThumb}
              style={{ left: `${(hsv.h / 360) * 100}%`, backgroundColor: pureHueHex }}
            />
          </div>

          <div className={styles.hexRow}>
            <span className={styles.label}>{t("color.hex")}</span>
            <input
              type="text"
              className={styles.hexInput}
              aria-label={t("color.hex")}
              value={hexDraft}
              maxLength={7}
              onChange={(e) => setHexDraft(e.target.value)}
              onBlur={(e) => commitHexDraft(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Enter") {
                  commitHexDraft(e.currentTarget.value);
                }
              }}
            />
          </div>

          <div className={styles.swatchGrid}>
            {FULL_COLOR_SWATCHES.map((swatch) => (
              <button
                key={swatch}
                type="button"
                className={styles.swatchCell}
                style={{ backgroundColor: swatch }}
                title={swatch}
                aria-label={swatch}
                aria-pressed={normalized === swatch}
                data-swatch={swatch}
                onClick={() => onChange(swatch)}
              />
            ))}
          </div>
        </div>
      )}
    </div>
  );
}
