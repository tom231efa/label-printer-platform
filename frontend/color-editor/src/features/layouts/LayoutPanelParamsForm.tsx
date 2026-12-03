import { t } from "../../i18n/index.ts";
import {
  PANEL_SEPARATORS,
  PUNCHDOWN_SEQUENCES,
  TEXT_DIRECTIONS,
} from "../../shared-mono/editor-layouts.ts";
import { NumberField, ToggleSwitch } from "../../ui/index.ts";
import styles from "./LayoutWizardDialog.module.css";
import { RUNTIME_PUNCHDOWN_BLOCK_TYPES } from "./layout-engine.ts";
import type {
  LayoutPanelSeparator,
  LayoutPunchdownBlockType,
  LayoutPunchdownSequence,
  LayoutTextDirection,
  LayoutWizardParams,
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

export interface LayoutPanelParamsFormProps {
  readonly uid: string;
  readonly isPanel: boolean;
  readonly isPunchDown: boolean;
  readonly params: LayoutWizardParams;
  readonly unit: LayoutLengthUnit;
  readonly onPatch: (partial: Partial<LayoutWizardParams>) => void;
}

export function LayoutPanelParamsForm({
  uid,
  isPanel,
  isPunchDown,
  params,
  unit,
  onPatch,
}: LayoutPanelParamsFormProps) {
  const unitLabel = layoutUnitLabel(unit);

  return (
    <>
      {isPanel && (
        <div className={styles.stack}>
          <div className={styles.grid2}>
            <NumberField
              label={t("uLayout.field.panelCount")}
              value={params.count}
              min={1}
              max={48}
              step={1}
              decimals={0}
              testId="layout-param-panel-count"
              onCommit={(count) => onPatch({ count: Math.round(count) })}
            />
            <NumberField
              label={t("uLayout.field.panelPitch")}
              value={toDisplayLength(params.pitch, unit)}
              min={toDisplayBound(2, unit)}
              max={toDisplayBound(100, unit)}
              step={lengthFieldStep(unit, 0.5)}
              decimals={lengthFieldDecimals(unit, 1)}
              unit={unitLabel}
              testId="layout-param-panel-pitch"
              onCommit={(val) => onPatch({ pitch: fromDisplayLength(val, unit, 2, 100) })}
            />
            <div className={styles.field}>
              <label className={styles.fieldLabel} htmlFor={`${uid}-psep`}>
                {t("uLayout.field.panelSeparator")}
              </label>
              <select
                id={`${uid}-psep`}
                className={styles.select}
                value={params.separator}
                data-testid="layout-param-panel-separator"
                onChange={(e) => onPatch({ separator: e.target.value as LayoutPanelSeparator })}
              >
                {PANEL_SEPARATORS.map((item) => (
                  <option key={item.id} value={item.id}>
                    {item.label}
                  </option>
                ))}
              </select>
            </div>
            <div className={styles.field}>
              <label className={styles.fieldLabel} htmlFor={`${uid}-pdir`}>
                {t("uLayout.field.panelDirection")}
              </label>
              <select
                id={`${uid}-pdir`}
                className={styles.select}
                value={params.textDirection}
                data-testid="layout-param-panel-direction"
                onChange={(e) => onPatch({ textDirection: e.target.value as LayoutTextDirection })}
              >
                {TEXT_DIRECTIONS.map((item) => (
                  <option key={item.id} value={item.id}>
                    {item.label}
                  </option>
                ))}
              </select>
            </div>
          </div>

          <ToggleSwitch
            label={t("uLayout.field.panelReverse")}
            checked={params.reverse}
            testId="layout-param-panel-reverse"
            onChange={(reverse) => onPatch({ reverse })}
          />

          <details className={styles.advancedFold}>
            <summary className={styles.advancedSummary}>{t("uLayout.field.panelAdvanced")}</summary>
            <div className={styles.advancedBody}>
              <div className={styles.field}>
                <label className={styles.fieldLabel} htmlFor={`${uid}-ratios`}>
                  {t("uLayout.field.panelRatios")}
                </label>
                <input
                  id={`${uid}-ratios`}
                  type="text"
                  className={styles.input}
                  value={params.ratios}
                  placeholder={t("uLayout.field.panelRatiosPlaceholder")}
                  data-testid="layout-param-panel-ratios"
                  onChange={(e) => onPatch({ ratios: e.target.value })}
                />
              </div>
              <div className={styles.grid2}>
                <NumberField
                  label={t("uLayout.field.gap1Every")}
                  value={params.gap1Every}
                  min={0}
                  max={48}
                  step={1}
                  decimals={0}
                  testId="layout-param-gap1-every"
                  onCommit={(gap1Every) => onPatch({ gap1Every: Math.round(gap1Every) })}
                />
                <NumberField
                  label={t("uLayout.field.gap1Mm")}
                  value={toDisplayLength(params.gap1Mm, unit)}
                  min={0}
                  max={toDisplayBound(100, unit)}
                  step={lengthFieldStep(unit, 0.5)}
                  decimals={lengthFieldDecimals(unit, 1)}
                  unit={unitLabel}
                  testId="layout-param-gap1-mm"
                  onCommit={(val) => onPatch({ gap1Mm: fromDisplayLength(val, unit, 0, 100) })}
                />
                <NumberField
                  label={t("uLayout.field.gap2Every")}
                  value={params.gap2Every}
                  min={0}
                  max={48}
                  step={1}
                  decimals={0}
                  testId="layout-param-gap2-every"
                  onCommit={(gap2Every) => onPatch({ gap2Every: Math.round(gap2Every) })}
                />
                <NumberField
                  label={t("uLayout.field.gap2Mm")}
                  value={toDisplayLength(params.gap2Mm, unit)}
                  min={0}
                  max={toDisplayBound(100, unit)}
                  step={lengthFieldStep(unit, 0.5)}
                  decimals={lengthFieldDecimals(unit, 1)}
                  unit={unitLabel}
                  testId="layout-param-gap2-mm"
                  onCommit={(val) => onPatch({ gap2Mm: fromDisplayLength(val, unit, 0, 100) })}
                />
              </div>
            </div>
          </details>
        </div>
      )}

      {isPunchDown && (
        <div className={styles.grid2}>
          <div className={styles.field}>
            <label className={styles.fieldLabel} htmlFor={`${uid}-pb-type`}>
              {t("uLayout.field.punchBlockType")}
            </label>
            <select
              id={`${uid}-pb-type`}
              className={styles.select}
              value={params.blockType}
              data-testid="layout-param-punch-type"
              onChange={(e) => onPatch({ blockType: e.target.value as LayoutPunchdownBlockType })}
            >
              {RUNTIME_PUNCHDOWN_BLOCK_TYPES.map((item) => (
                <option key={item.id} value={item.id}>
                  {item.label}
                </option>
              ))}
            </select>
          </div>
          <div className={styles.field}>
            <label className={styles.fieldLabel} htmlFor={`${uid}-pb-seq`}>
              {t("uLayout.field.punchSequence")}
            </label>
            <select
              id={`${uid}-pb-seq`}
              className={styles.select}
              value={params.sequenceType}
              data-testid="layout-param-punch-seq"
              onChange={(e) => onPatch({ sequenceType: e.target.value as LayoutPunchdownSequence })}
            >
              {PUNCHDOWN_SEQUENCES.map((item) => (
                <option key={item.id} value={item.id}>
                  {item.label}
                </option>
              ))}
            </select>
          </div>
          <NumberField
            label={t("uLayout.field.punchWidth")}
            value={toDisplayLength(params.moduleWidth, unit)}
            min={toDisplayBound(20, unit)}
            max={toDisplayBound(1000, unit)}
            step={lengthFieldStep(unit, 1)}
            decimals={lengthFieldDecimals(unit, 0)}
            unit={unitLabel}
            testId="layout-param-punch-width"
            onCommit={(val) => onPatch({ moduleWidth: fromDisplayLength(val, unit, 20, 1000) })}
          />
          <NumberField
            label={t("uLayout.field.punchStart1")}
            value={params.startValue}
            min={1}
            max={999}
            step={1}
            decimals={0}
            testId="layout-param-punch-start1"
            onCommit={(startValue) => onPatch({ startValue: Math.round(startValue) })}
          />
          <div className={styles.field}>
            <label className={styles.fieldLabel} htmlFor={`${uid}-pb-start2`}>
              {t("uLayout.field.punchStart2")}
            </label>
            <input
              id={`${uid}-pb-start2`}
              type="number"
              className={styles.input}
              min={1}
              max={999}
              step={1}
              value={params.startValue2 ?? ""}
              placeholder={t("uLayout.field.autoContinue")}
              data-testid="layout-param-punch-start2"
              onChange={(e) => {
                const raw = e.target.value.trim();
                onPatch({ startValue2: raw === "" ? null : Math.round(Number(raw)) });
              }}
            />
          </div>
        </div>
      )}
    </>
  );
}
