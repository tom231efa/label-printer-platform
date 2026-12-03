import { useState } from "react";
import { t } from "../../i18n/index.ts";
import {
  createDefaultMonoImageSettings,
  type MonoImageSettings,
  UNIFIED_MONO_IMAGE_ALGORITHMS,
  type UnifiedMonoImageAlgorithm,
} from "../../model/index.ts";
import { NumberField, SliderField, ToggleSwitch } from "../../ui/index.ts";
import styles from "./UnifiedPrintDialog.module.css";

/** Backend-aligned 1-bit monochrome processing bounds (matches src/imaging.rs). */
export const MONO_CONVERT_BOUNDS = Object.freeze({
  threshold: { min: 0, max: 255, step: 1 },
  brightness: { min: -1, max: 1, step: 0.05 },
  contrast: { min: 0.1, max: 3, step: 0.1 },
  gamma: { min: 0.2, max: 4, step: 0.1 },
  sharpen: { min: 0, max: 2, step: 0.1 },
  adaptive_window: { min: 3, max: 101, step: 2 },
  adaptive_k: { min: 0, max: 1, step: 0.05 },
});

const ALGORITHM_LABEL_KEYS: Readonly<Record<UnifiedMonoImageAlgorithm, string>> = {
  threshold: "uPrint.mono.threshold",
  otsu: "uPrint.mono.otsu",
  sauvola: "uPrint.mono.sauvola",
  floyd_steinberg: "uPrint.mono.floyd",
  bayer: "uPrint.mono.bayer",
};

const VALID_FITS = new Set<NonNullable<MonoImageSettings["fit"]>>(["contain", "cover", "stretch"]);

function clampFinite(value: unknown, min: number, max: number, fallback: number): number {
  if (typeof value !== "number" || !Number.isFinite(value)) return fallback;
  return Math.max(min, Math.min(max, value));
}

function normalizeOddWindow(value: unknown, fallback: number): number {
  const { min, max } = MONO_CONVERT_BOUNDS.adaptive_window;
  const clamped = Math.round(clampFinite(value, min, max, fallback));
  return clamped % 2 === 1 ? clamped : Math.min(max, clamped + 1);
}

/** Normalizes any partial/legacy mono settings into a backend-valid `MonoImageSettings` snapshot. */
export function normalizeMonoImageSettings(
  value?: Partial<MonoImageSettings> | null,
): MonoImageSettings {
  const defaults = createDefaultMonoImageSettings();
  const rawAlg = value?.algorithm;
  const algorithm: UnifiedMonoImageAlgorithm =
    typeof rawAlg === "string" &&
    (UNIFIED_MONO_IMAGE_ALGORITHMS as readonly string[]).includes(rawAlg)
      ? (rawAlg as UnifiedMonoImageAlgorithm)
      : (defaults.algorithm ?? "threshold");
  const rawFit = value?.fit;
  const fit =
    typeof rawFit === "string" && VALID_FITS.has(rawFit as NonNullable<MonoImageSettings["fit"]>)
      ? (rawFit as NonNullable<MonoImageSettings["fit"]>)
      : (defaults.fit ?? "contain");

  return {
    algorithm,
    threshold: Math.round(
      clampFinite(
        value?.threshold,
        MONO_CONVERT_BOUNDS.threshold.min,
        MONO_CONVERT_BOUNDS.threshold.max,
        defaults.threshold ?? 128,
      ),
    ),
    brightness: clampFinite(
      value?.brightness,
      MONO_CONVERT_BOUNDS.brightness.min,
      MONO_CONVERT_BOUNDS.brightness.max,
      defaults.brightness ?? 0,
    ),
    contrast: clampFinite(
      value?.contrast,
      MONO_CONVERT_BOUNDS.contrast.min,
      MONO_CONVERT_BOUNDS.contrast.max,
      defaults.contrast ?? 1,
    ),
    gamma: clampFinite(
      value?.gamma,
      MONO_CONVERT_BOUNDS.gamma.min,
      MONO_CONVERT_BOUNDS.gamma.max,
      defaults.gamma ?? 1,
    ),
    sharpen: clampFinite(
      value?.sharpen,
      MONO_CONVERT_BOUNDS.sharpen.min,
      MONO_CONVERT_BOUNDS.sharpen.max,
      defaults.sharpen ?? 0,
    ),
    adaptive_window: normalizeOddWindow(value?.adaptive_window, defaults.adaptive_window ?? 25),
    adaptive_k: clampFinite(
      value?.adaptive_k,
      MONO_CONVERT_BOUNDS.adaptive_k.min,
      MONO_CONVERT_BOUNDS.adaptive_k.max,
      defaults.adaptive_k ?? 0.2,
    ),
    invert: Boolean(value?.invert ?? defaults.invert),
    auto_contrast: Boolean(value?.auto_contrast ?? defaults.auto_contrast),
    target_width: value?.target_width ?? defaults.target_width ?? null,
    target_height: value?.target_height ?? defaults.target_height ?? null,
    fit,
  };
}

export interface UnifiedMonoConvertSectionProps {
  readonly value?: Partial<MonoImageSettings> | null;
  readonly busy: boolean;
  readonly onChange: (next: MonoImageSettings) => void;
}

export function UnifiedMonoConvertSection({
  value,
  busy,
  onChange,
}: UnifiedMonoConvertSectionProps) {
  const [open, setOpen] = useState(false);
  const mono = normalizeMonoImageSettings(value);
  const algorithm = mono.algorithm ?? "threshold";
  const usesThreshold =
    algorithm === "threshold" || algorithm === "floyd_steinberg" || algorithm === "bayer";

  const emitPatch = (patch: Partial<MonoImageSettings>) => {
    onChange(normalizeMonoImageSettings({ ...mono, ...patch }));
  };

  return (
    <div className={styles.fieldRow}>
      <button
        type="button"
        className={styles.foldHeader}
        aria-expanded={open}
        data-testid="mono-convert-toggle"
        onClick={() => setOpen((v) => !v)}
      >
        <span>{t("uPrint.mono.section")}</span>
        <span className={styles.hintText}>
          {open ? t("uPrint.closeSettings") : t("uPrint.openSettings")}
        </span>
      </button>

      {open && (
        <div className={styles.fieldRow} data-testid="mono-convert-content">
          <div className={styles.fieldRow}>
            <label className={styles.fieldLabel} htmlFor="uprint-mono-algo">
              {t("uPrint.mono.algorithm")}
            </label>
            <select
              id="uprint-mono-algo"
              data-testid="mono-algorithm-select"
              className={styles.selectInput}
              value={algorithm}
              disabled={busy}
              onChange={(e) =>
                emitPatch({ algorithm: e.target.value as UnifiedMonoImageAlgorithm })
              }
            >
              {UNIFIED_MONO_IMAGE_ALGORITHMS.map((alg) => (
                <option key={alg} value={alg}>
                  {t(ALGORITHM_LABEL_KEYS[alg])}
                </option>
              ))}
            </select>
          </div>

          {usesThreshold && (
            <SliderField
              label={t("uPrint.mono.level")}
              value={mono.threshold ?? 128}
              min={MONO_CONVERT_BOUNDS.threshold.min}
              max={MONO_CONVERT_BOUNDS.threshold.max}
              step={MONO_CONVERT_BOUNDS.threshold.step}
              disabled={busy}
              testId="mono-threshold-slider"
              onChange={(v) => emitPatch({ threshold: Math.round(v) })}
            />
          )}

          {algorithm === "sauvola" && (
            <div className={styles.fieldGrid2}>
              <NumberField
                label={t("uPrint.mono.window")}
                value={mono.adaptive_window ?? 25}
                min={MONO_CONVERT_BOUNDS.adaptive_window.min}
                max={MONO_CONVERT_BOUNDS.adaptive_window.max}
                step={MONO_CONVERT_BOUNDS.adaptive_window.step}
                decimals={0}
                disabled={busy}
                testId="mono-window-input"
                onCommit={(v) => emitPatch({ adaptive_window: normalizeOddWindow(v, 25) })}
              />
              <NumberField
                label={t("uPrint.mono.adaptiveK")}
                value={mono.adaptive_k ?? 0.2}
                min={MONO_CONVERT_BOUNDS.adaptive_k.min}
                max={MONO_CONVERT_BOUNDS.adaptive_k.max}
                step={MONO_CONVERT_BOUNDS.adaptive_k.step}
                decimals={2}
                disabled={busy}
                testId="mono-adaptive-k-input"
                onCommit={(v) => emitPatch({ adaptive_k: v })}
              />
            </div>
          )}

          <div className={styles.fieldGrid2}>
            <NumberField
              label={t("uPrint.mono.brightness")}
              value={mono.brightness ?? 0}
              min={MONO_CONVERT_BOUNDS.brightness.min}
              max={MONO_CONVERT_BOUNDS.brightness.max}
              step={MONO_CONVERT_BOUNDS.brightness.step}
              decimals={2}
              disabled={busy}
              testId="mono-brightness-input"
              onCommit={(v) => emitPatch({ brightness: v })}
            />
            <NumberField
              label={t("uPrint.mono.contrast")}
              value={mono.contrast ?? 1}
              min={MONO_CONVERT_BOUNDS.contrast.min}
              max={MONO_CONVERT_BOUNDS.contrast.max}
              step={MONO_CONVERT_BOUNDS.contrast.step}
              decimals={1}
              disabled={busy}
              testId="mono-contrast-input"
              onCommit={(v) => emitPatch({ contrast: v })}
            />
            <NumberField
              label={t("uPrint.mono.gamma")}
              value={mono.gamma ?? 1}
              min={MONO_CONVERT_BOUNDS.gamma.min}
              max={MONO_CONVERT_BOUNDS.gamma.max}
              step={MONO_CONVERT_BOUNDS.gamma.step}
              decimals={1}
              disabled={busy}
              testId="mono-gamma-input"
              onCommit={(v) => emitPatch({ gamma: v })}
            />
            <NumberField
              label={t("uPrint.mono.sharpen")}
              value={mono.sharpen ?? 0}
              min={MONO_CONVERT_BOUNDS.sharpen.min}
              max={MONO_CONVERT_BOUNDS.sharpen.max}
              step={MONO_CONVERT_BOUNDS.sharpen.step}
              decimals={1}
              disabled={busy}
              testId="mono-sharpen-input"
              onCommit={(v) => emitPatch({ sharpen: v })}
            />
          </div>

          <ToggleSwitch
            label={t("uPrint.mono.invert")}
            checked={Boolean(mono.invert)}
            disabled={busy}
            testId="mono-invert-toggle"
            onChange={(checked) => emitPatch({ invert: checked })}
          />
          <ToggleSwitch
            label={t("uPrint.mono.autoContrast")}
            checked={Boolean(mono.auto_contrast)}
            disabled={busy}
            testId="mono-autocontrast-toggle"
            onChange={(checked) => emitPatch({ auto_contrast: checked })}
          />

          <div className={styles.inlineRow}>
            <button
              type="button"
              className={styles.smallBtn}
              disabled={busy}
              data-testid="mono-reset-btn"
              onClick={() => onChange(createDefaultMonoImageSettings())}
            >
              {t("uPrint.reset")}
            </button>
          </div>
        </div>
      )}
    </div>
  );
}
