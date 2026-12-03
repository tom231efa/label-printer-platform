import { t } from "../../../i18n/index.ts";
import {
  createDefaultMonoImageSettings,
  type MonoImageSettings,
  UNIFIED_MONO_IMAGE_ALGORITHMS,
  type UnifiedMonoImageAlgorithm,
} from "../../../model/index.ts";
import { NumberField, SliderField, ToggleSwitch } from "../../../ui/index.ts";
import styles from "./CoreInspector.module.css";
import { MONO_IMAGE_BOUNDS } from "./core-inspector-types.ts";

export interface MonoImageSettingsFieldsProps {
  readonly settings: MonoImageSettings;
  readonly disabled?: boolean;
  readonly testIdPrefix?: string;
  readonly onChangeStart?: () => void;
  readonly onPatch: (patch: Partial<MonoImageSettings>) => void;
  readonly onChangeEnd?: () => void;
  readonly onReset?: () => void;
}

function normalizeOddWindow(value: number): number {
  const clamped = Math.max(
    MONO_IMAGE_BOUNDS.adaptive_window.min,
    Math.min(MONO_IMAGE_BOUNDS.adaptive_window.max, Math.round(value)),
  );
  return clamped % 2 === 1 ? clamped : Math.min(MONO_IMAGE_BOUNDS.adaptive_window.max, clamped + 1);
}

/**
 * Shared 1-bit monochrome processing controls for both Page default settings and
 * per-Image overrides in monochrome mode.
 */
export function MonoImageSettingsFields({
  settings,
  disabled = false,
  testIdPrefix = "mono-img",
  onChangeStart,
  onPatch,
  onChangeEnd,
  onReset,
}: MonoImageSettingsFieldsProps) {
  const defaults = createDefaultMonoImageSettings();
  const algorithm = settings.algorithm ?? defaults.algorithm ?? "threshold";
  const threshold = settings.threshold ?? defaults.threshold ?? 128;
  const brightness = settings.brightness ?? defaults.brightness ?? 0;
  const contrast = settings.contrast ?? defaults.contrast ?? 1;
  const gamma = settings.gamma ?? defaults.gamma ?? 1;
  const sharpen = settings.sharpen ?? defaults.sharpen ?? 0;
  const adaptiveWindow = settings.adaptive_window ?? defaults.adaptive_window ?? 25;
  const adaptiveK = settings.adaptive_k ?? defaults.adaptive_k ?? 0.2;
  const invert = settings.invert ?? false;
  const autoContrast = settings.auto_contrast ?? false;

  return (
    <>
      <div>
        <label className={styles.fieldLabel} htmlFor={`${testIdPrefix}-alg`}>
          {t("uInsp.mono.algorithm")}
        </label>
        <select
          id={`${testIdPrefix}-alg`}
          className={styles.select}
          data-testid={`${testIdPrefix}-algorithm`}
          value={algorithm}
          disabled={disabled}
          onChange={(e) => onPatch({ algorithm: e.target.value as UnifiedMonoImageAlgorithm })}
        >
          {UNIFIED_MONO_IMAGE_ALGORITHMS.map((alg) => (
            <option key={alg} value={alg}>
              {t(`uInsp.mono.alg.${alg}`)}
            </option>
          ))}
        </select>
      </div>

      {algorithm === "threshold" && (
        <SliderField
          label={t("uInsp.mono.threshold")}
          value={threshold}
          min={MONO_IMAGE_BOUNDS.threshold.min}
          max={MONO_IMAGE_BOUNDS.threshold.max}
          step={MONO_IMAGE_BOUNDS.threshold.step}
          disabled={disabled}
          testId={`${testIdPrefix}-threshold`}
          onChangeStart={onChangeStart}
          onChange={(v) => onPatch({ threshold: Math.round(v) })}
          onChangeEnd={onChangeEnd}
        />
      )}

      {algorithm === "sauvola" && (
        <div className={styles.grid2}>
          <NumberField
            label={t("uInsp.mono.window")}
            value={adaptiveWindow}
            min={MONO_IMAGE_BOUNDS.adaptive_window.min}
            max={MONO_IMAGE_BOUNDS.adaptive_window.max}
            step={MONO_IMAGE_BOUNDS.adaptive_window.step}
            decimals={0}
            disabled={disabled}
            testId={`${testIdPrefix}-window`}
            onCommit={(v) => onPatch({ adaptive_window: normalizeOddWindow(v) })}
          />
          <NumberField
            label={t("uInsp.mono.adaptiveK")}
            value={adaptiveK}
            min={MONO_IMAGE_BOUNDS.adaptive_k.min}
            max={MONO_IMAGE_BOUNDS.adaptive_k.max}
            step={MONO_IMAGE_BOUNDS.adaptive_k.step}
            decimals={2}
            disabled={disabled}
            testId={`${testIdPrefix}-adaptive-k`}
            onCommit={(v) => onPatch({ adaptive_k: v })}
          />
        </div>
      )}

      <div className={styles.grid2}>
        <NumberField
          label={t("uInsp.mono.brightness")}
          value={brightness}
          min={MONO_IMAGE_BOUNDS.brightness.min}
          max={MONO_IMAGE_BOUNDS.brightness.max}
          step={MONO_IMAGE_BOUNDS.brightness.step}
          decimals={2}
          disabled={disabled}
          testId={`${testIdPrefix}-brightness`}
          onCommit={(v) => onPatch({ brightness: v })}
        />
        <NumberField
          label={t("uInsp.mono.contrast")}
          value={contrast}
          min={MONO_IMAGE_BOUNDS.contrast.min}
          max={MONO_IMAGE_BOUNDS.contrast.max}
          step={MONO_IMAGE_BOUNDS.contrast.step}
          decimals={1}
          disabled={disabled}
          testId={`${testIdPrefix}-contrast`}
          onCommit={(v) => onPatch({ contrast: v })}
        />
        <NumberField
          label={t("uInsp.mono.gamma")}
          value={gamma}
          min={MONO_IMAGE_BOUNDS.gamma.min}
          max={MONO_IMAGE_BOUNDS.gamma.max}
          step={MONO_IMAGE_BOUNDS.gamma.step}
          decimals={1}
          disabled={disabled}
          testId={`${testIdPrefix}-gamma`}
          onCommit={(v) => onPatch({ gamma: v })}
        />
        <NumberField
          label={t("uInsp.mono.sharpen")}
          value={sharpen}
          min={MONO_IMAGE_BOUNDS.sharpen.min}
          max={MONO_IMAGE_BOUNDS.sharpen.max}
          step={MONO_IMAGE_BOUNDS.sharpen.step}
          decimals={1}
          disabled={disabled}
          testId={`${testIdPrefix}-sharpen`}
          onCommit={(v) => onPatch({ sharpen: v })}
        />
      </div>

      <ToggleSwitch
        label={t("uInsp.mono.invert")}
        checked={invert}
        disabled={disabled}
        testId={`${testIdPrefix}-invert`}
        onChange={(checked) => onPatch({ invert: checked })}
      />
      <ToggleSwitch
        label={t("uInsp.mono.autoContrast")}
        checked={autoContrast}
        disabled={disabled}
        testId={`${testIdPrefix}-auto-contrast`}
        onChange={(checked) => onPatch({ auto_contrast: checked })}
      />

      {onReset && (
        <div className={styles.btnRow}>
          <button
            type="button"
            className={styles.actionBtn}
            disabled={disabled}
            data-testid={`${testIdPrefix}-reset`}
            onClick={onReset}
          >
            {t("uInsp.reset")}
          </button>
        </div>
      )}
    </>
  );
}
