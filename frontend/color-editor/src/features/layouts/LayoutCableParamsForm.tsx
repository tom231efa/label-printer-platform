import { t } from "../../i18n/index.ts";
import {
  FLAG_LAYOUTS,
  HEAT_SHRINK_PRESETS,
  SELF_LAMINATING_PRESETS,
  WIRE_GAUGE_PRESETS,
} from "../../shared-mono/editor-layouts.ts";
import { NumberField, ToggleSwitch } from "../../ui/index.ts";
import styles from "./LayoutWizardDialog.module.css";
import { applyLayoutPresetChange } from "./layout-engine.ts";
import type {
  LayoutFlagLayout,
  LayoutFlagSeparator,
  LayoutStyleSpec,
  LayoutWizardParams,
  LayoutWrapMode,
  LayoutWrapOrientation,
} from "./layout-types.ts";
import {
  fromDisplayLength,
  type LayoutLengthUnit,
  layoutUnitLabel,
  lengthFieldDecimals,
  lengthFieldStep,
  toDisplayBound,
  toDisplayLength,
} from "./layout-unit-helpers.ts";

const FLAG_SEPARATORS: readonly { readonly id: LayoutFlagSeparator; readonly labelKey: string }[] =
  [
    { id: "none", labelKey: "uLayout.flagSep.none" },
    { id: "line", labelKey: "uLayout.flagSep.line" },
    { id: "dash", labelKey: "uLayout.flagSep.dash" },
    { id: "tic", labelKey: "uLayout.flagSep.tic" },
  ];

export interface LayoutCableParamsFormProps {
  readonly uid: string;
  readonly style: LayoutStyleSpec;
  readonly params: LayoutWizardParams;
  readonly unit: LayoutLengthUnit;
  readonly onChange: (next: LayoutWizardParams) => void;
  readonly onPatch: (partial: Partial<LayoutWizardParams>) => void;
}

export function LayoutCableParamsForm({
  uid,
  style,
  params,
  unit,
  onChange,
  onPatch,
}: LayoutCableParamsFormProps) {
  const unitLabel = layoutUnitLabel(unit);
  const isWrap = style.layout === "wrap";
  const isDiecutFlag = style.id === "diecut_flag";
  const isCableFlag = style.layout === "flag" && !isDiecutFlag;
  const isSelfLam = style.layout === "self_laminating";
  const isTube = style.layout === "heat_shrink";
  const showFlagTextB = params.flagLayout === "ab" || params.flagLayout === "ab_invert";
  const tubePresets = HEAT_SHRINK_PRESETS.filter(
    (item) => item.kind === "all" || item.kind === style.id,
  );

  return (
    <>
      {isWrap && (
        <div className={styles.stack}>
          <div className={styles.grid2}>
            <div className={styles.field}>
              <label className={styles.fieldLabel} htmlFor={`${uid}-wp`}>
                {t("uLayout.field.wirePreset")}
              </label>
              <select
                id={`${uid}-wp`}
                className={styles.select}
                value={params.wirePreset}
                data-testid="layout-param-wrap-preset"
                onChange={(e) =>
                  onChange(applyLayoutPresetChange(params, "wirePreset", e.target.value))
                }
              >
                <option value="custom">{t("uLayout.field.customSize")}</option>
                {WIRE_GAUGE_PRESETS.map((item) => (
                  <option key={item.id} value={item.id}>
                    {item.label}
                  </option>
                ))}
              </select>
            </div>
            <div className={styles.field}>
              <label className={styles.fieldLabel} htmlFor={`${uid}-wmode`}>
                {t("uLayout.field.wrapMode")}
              </label>
              <select
                id={`${uid}-wmode`}
                className={styles.select}
                value={params.wrapMode}
                data-testid="layout-param-wrap-mode"
                onChange={(e) => onPatch({ wrapMode: e.target.value as LayoutWrapMode })}
              >
                <option value="diameter">{t("uLayout.field.wrapMode.diameter")}</option>
                <option value="circumference">{t("uLayout.field.wrapMode.circumference")}</option>
              </select>
            </div>
            <NumberField
              label={t("uLayout.field.wrapDiameter")}
              value={toDisplayLength(params.diameter, unit)}
              min={toDisplayBound(0.5, unit)}
              max={toDisplayBound(300, unit)}
              step={lengthFieldStep(unit, 0.1, true)}
              decimals={lengthFieldDecimals(unit, 2)}
              unit={unitLabel}
              testId="layout-param-wrap-diameter"
              onCommit={(val) =>
                onPatch({ wirePreset: "custom", diameter: fromDisplayLength(val, unit, 0.5, 300) })
              }
            />
            <NumberField
              label={t("uLayout.field.wrapCircumference")}
              value={toDisplayLength(params.circumference, unit)}
              min={toDisplayBound(1, unit)}
              max={toDisplayBound(990, unit)}
              step={lengthFieldStep(unit, 0.1, true)}
              decimals={lengthFieldDecimals(unit, 2)}
              unit={unitLabel}
              testId="layout-param-wrap-circumference"
              onCommit={(val) =>
                onPatch({
                  wirePreset: "custom",
                  circumference: fromDisplayLength(val, unit, 1, 990),
                })
              }
            />
            <NumberField
              label={t("uLayout.field.wrapOverlap")}
              value={toDisplayLength(params.overlap, unit)}
              min={0}
              max={toDisplayBound(100, unit)}
              step={lengthFieldStep(unit, 0.5)}
              decimals={lengthFieldDecimals(unit, 1)}
              unit={unitLabel}
              testId="layout-param-wrap-overlap"
              onCommit={(val) => onPatch({ overlap: fromDisplayLength(val, unit, 0, 100) })}
            />
            <div className={styles.field}>
              <label className={styles.fieldLabel} htmlFor={`${uid}-wori`}>
                {t("uLayout.field.wrapOrientation")}
              </label>
              <select
                id={`${uid}-wori`}
                className={styles.select}
                value={params.wrapOrientation}
                data-testid="layout-param-wrap-orientation"
                onChange={(e) =>
                  onPatch({ wrapOrientation: e.target.value as LayoutWrapOrientation })
                }
              >
                <option value="horizontal">{t("uLayout.field.wrapOrientation.horizontal")}</option>
                <option value="vertical">{t("uLayout.field.wrapOrientation.vertical")}</option>
              </select>
            </div>
            <NumberField
              label={t("uLayout.field.wrapRepeatCount")}
              value={params.repeatCount}
              min={1}
              max={8}
              step={1}
              decimals={0}
              disabled={!params.wrapRepeat}
              testId="layout-param-wrap-repeat-count"
              onCommit={(repeatCount) => onPatch({ repeatCount: Math.round(repeatCount) })}
            />
          </div>
          <ToggleSwitch
            label={t("uLayout.field.wrapRepeat")}
            checked={params.wrapRepeat}
            testId="layout-param-wrap-repeat"
            onChange={(wrapRepeat) => onPatch({ wrapRepeat })}
          />
        </div>
      )}

      {isDiecutFlag && (
        <div className={styles.stack} data-testid="layout-params-diecut-flag">
          <p className={styles.styleNote} data-testid="layout-diecut-flag-geometry">
            {t("uLayout.diecutFlag.note")}
          </p>
          <div className={styles.grid2}>
            <div className={styles.field}>
              <label className={styles.fieldLabel} htmlFor={`${uid}-dflayout`}>
                {t("uLayout.field.flagLayout")}
              </label>
              <select
                id={`${uid}-dflayout`}
                className={styles.select}
                value={params.flagLayout}
                data-testid="layout-param-flag-layout"
                onChange={(e) => onPatch({ flagLayout: e.target.value as LayoutFlagLayout })}
              >
                {FLAG_LAYOUTS.map((item) => (
                  <option key={item.id} value={item.id}>
                    {item.label}
                  </option>
                ))}
              </select>
            </div>
            <div className={styles.field}>
              <label className={styles.fieldLabel} htmlFor={`${uid}-dfsep`}>
                {t("uLayout.field.diecutFlagFoldSep")}
              </label>
              <select
                id={`${uid}-dfsep`}
                className={styles.select}
                value={params.flagSeparator}
                data-testid="layout-param-flag-separator"
                onChange={(e) => onPatch({ flagSeparator: e.target.value as LayoutFlagSeparator })}
              >
                {FLAG_SEPARATORS.map((item) => (
                  <option key={item.id} value={item.id}>
                    {t(item.labelKey)}
                  </option>
                ))}
              </select>
            </div>
            {showFlagTextB && (
              <div className={styles.field}>
                <label className={styles.fieldLabel} htmlFor={`${uid}-dftb`}>
                  {t("uLayout.field.diecutFlagTextB")}
                </label>
                <input
                  id={`${uid}-dftb`}
                  type="text"
                  className={styles.input}
                  maxLength={80}
                  value={params.textB}
                  placeholder={t("uLayout.field.flagTextBPlaceholder")}
                  data-testid="layout-param-flag-text-b"
                  onChange={(e) => onPatch({ textB: e.target.value })}
                />
              </div>
            )}
          </div>
        </div>
      )}

      {isCableFlag && (
        <div className={styles.grid2}>
          <div className={styles.field}>
            <label className={styles.fieldLabel} htmlFor={`${uid}-fp`}>
              {t("uLayout.field.wirePreset")}
            </label>
            <select
              id={`${uid}-fp`}
              className={styles.select}
              value={params.flagPreset}
              data-testid="layout-param-flag-preset"
              onChange={(e) =>
                onChange(applyLayoutPresetChange(params, "flagPreset", e.target.value))
              }
            >
              <option value="custom">{t("uLayout.field.customSize")}</option>
              {WIRE_GAUGE_PRESETS.map((item) => (
                <option key={item.id} value={item.id}>
                  {item.label}
                </option>
              ))}
            </select>
          </div>
          <div className={styles.field}>
            <label className={styles.fieldLabel} htmlFor={`${uid}-flayout`}>
              {t("uLayout.field.flagLayout")}
            </label>
            <select
              id={`${uid}-flayout`}
              className={styles.select}
              value={params.flagLayout}
              data-testid="layout-param-flag-layout"
              onChange={(e) => onPatch({ flagLayout: e.target.value as LayoutFlagLayout })}
            >
              {FLAG_LAYOUTS.map((item) => (
                <option key={item.id} value={item.id}>
                  {item.label}
                </option>
              ))}
            </select>
          </div>
          <NumberField
            label={t("uLayout.field.flagLength")}
            value={toDisplayLength(params.flagLength, unit)}
            min={toDisplayBound(5, unit)}
            max={toDisplayBound(400, unit)}
            step={lengthFieldStep(unit, 1)}
            decimals={lengthFieldDecimals(unit, 1)}
            unit={unitLabel}
            testId="layout-param-flag-length"
            onCommit={(val) => onPatch({ flagLength: fromDisplayLength(val, unit, 5, 400) })}
          />
          <NumberField
            label={t("uLayout.field.flagWrap")}
            value={toDisplayLength(params.flagWrap, unit)}
            min={0}
            max={toDisplayBound(200, unit)}
            step={lengthFieldStep(unit, 0.5)}
            decimals={lengthFieldDecimals(unit, 1)}
            unit={unitLabel}
            testId="layout-param-flag-wrap"
            onCommit={(val) => onPatch({ flagWrap: fromDisplayLength(val, unit, 0, 200) })}
          />
          <div className={styles.field}>
            <label className={styles.fieldLabel} htmlFor={`${uid}-fsep`}>
              {t("uLayout.field.flagSeparator")}
            </label>
            <select
              id={`${uid}-fsep`}
              className={styles.select}
              value={params.flagSeparator}
              data-testid="layout-param-flag-separator"
              onChange={(e) => onPatch({ flagSeparator: e.target.value as LayoutFlagSeparator })}
            >
              {FLAG_SEPARATORS.map((item) => (
                <option key={item.id} value={item.id}>
                  {t(item.labelKey)}
                </option>
              ))}
            </select>
          </div>
          {showFlagTextB && (
            <div className={styles.field}>
              <label className={styles.fieldLabel} htmlFor={`${uid}-ftb`}>
                {t("uLayout.field.flagTextB")}
              </label>
              <input
                id={`${uid}-ftb`}
                type="text"
                className={styles.input}
                maxLength={80}
                value={params.textB}
                placeholder={t("uLayout.field.flagTextBPlaceholder")}
                data-testid="layout-param-flag-text-b"
                onChange={(e) => onPatch({ textB: e.target.value })}
              />
            </div>
          )}
        </div>
      )}

      {isSelfLam && (
        <div className={styles.stack}>
          <div className={styles.grid2}>
            <div className={styles.field}>
              <label className={styles.fieldLabel} htmlFor={`${uid}-slp`}>
                {t("uLayout.field.selfLamPreset")}
              </label>
              <select
                id={`${uid}-slp`}
                className={styles.select}
                value={params.selfLamPreset}
                data-testid="layout-param-selflam-preset"
                onChange={(e) =>
                  onChange(applyLayoutPresetChange(params, "selfLamPreset", e.target.value))
                }
              >
                {SELF_LAMINATING_PRESETS.map((item) => (
                  <option key={item.id} value={item.id}>
                    {item.label}
                  </option>
                ))}
              </select>
            </div>
            <NumberField
              label={t("uLayout.field.printableRatio")}
              value={params.printableRatio}
              min={10}
              max={90}
              step={1}
              decimals={0}
              unit="%"
              testId="layout-param-selflam-ratio"
              onCommit={(printableRatio) => onPatch({ printableRatio })}
            />
            <NumberField
              label={t("uLayout.field.selfLamLength")}
              value={toDisplayLength(params.slLengthMm, unit)}
              min={toDisplayBound(10, unit)}
              max={toDisplayBound(1000, unit)}
              step={lengthFieldStep(unit, 0.5)}
              decimals={lengthFieldDecimals(unit, 1)}
              unit={unitLabel}
              testId="layout-param-selflam-length"
              onCommit={(val) => onPatch({ slLengthMm: fromDisplayLength(val, unit, 10, 1000) })}
            />
          </div>
          <ToggleSwitch
            label={t("uLayout.field.selfLamRepeat")}
            checked={params.selfLamRepeat}
            testId="layout-param-selflam-repeat"
            onChange={(selfLamRepeat) => onPatch({ selfLamRepeat })}
          />
        </div>
      )}

      {isTube && (
        <div className={styles.stack}>
          <div className={styles.grid2}>
            <div className={styles.field}>
              <label className={styles.fieldLabel} htmlFor={`${uid}-tp`}>
                {t("uLayout.field.tubePreset")}
              </label>
              <select
                id={`${uid}-tp`}
                className={styles.select}
                value={params.tubePreset}
                data-testid="layout-param-tube-preset"
                onChange={(e) =>
                  onChange(applyLayoutPresetChange(params, "tubePreset", e.target.value))
                }
              >
                {tubePresets.map((item) => (
                  <option key={item.id} value={item.id}>
                    {item.label}
                  </option>
                ))}
              </select>
            </div>
            <NumberField
              label={t("uLayout.field.tubeLength")}
              value={toDisplayLength(params.tubeLength, unit)}
              min={toDisplayBound(10, unit)}
              max={toDisplayBound(1000, unit)}
              step={lengthFieldStep(unit, 1)}
              decimals={lengthFieldDecimals(unit, 0)}
              unit={unitLabel}
              disabled={params.tubeAutoLength}
              testId="layout-param-tube-length"
              onCommit={(val) => onPatch({ tubeLength: fromDisplayLength(val, unit, 10, 1000) })}
            />
          </div>
          <ToggleSwitch
            label={t("uLayout.field.tubeAutoLength")}
            checked={params.tubeAutoLength}
            testId="layout-param-tube-auto"
            onChange={(tubeAutoLength) => onPatch({ tubeAutoLength })}
          />
        </div>
      )}
    </>
  );
}
