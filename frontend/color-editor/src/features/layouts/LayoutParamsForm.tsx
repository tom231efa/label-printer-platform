import { useId } from "react";
import { t } from "../../i18n/index.ts";
import { RIBBON_DEFAULTS } from "../../shared-mono/editor-layouts.ts";
import { NumberField, ToggleSwitch } from "../../ui/index.ts";
import { LayoutCableParamsForm } from "./LayoutCableParamsForm.tsx";
import { LayoutPanelParamsForm } from "./LayoutPanelParamsForm.tsx";
import styles from "./LayoutWizardDialog.module.css";
import { applyLayoutPresetChange, RUNTIME_EQUIPMENT_TEMPLATES } from "./layout-engine.ts";
import type { LayoutMarginContext, LayoutStyleSpec, LayoutWizardParams } from "./layout-types.ts";
import {
  formatLayoutLength,
  fromDisplayLength,
  type LayoutLengthUnit,
  layoutUnitLabel,
  lengthFieldDecimals,
  lengthFieldStep,
  resolveLayoutUnit,
  toDisplayBound,
  toDisplayLength,
} from "./layout-unit-helpers.ts";
import { SpecialShapeParamsForm } from "./SpecialShapeParamsForm.tsx";
import { resolveSpecialShapePreviewSizeMm } from "./special-shape-geometry.ts";

export interface LayoutParamsFormProps {
  readonly style: LayoutStyleSpec | null;
  readonly params: LayoutWizardParams;
  readonly marginContext?: LayoutMarginContext | null;
  readonly unit?: LayoutLengthUnit;
  readonly onChange: (next: LayoutWizardParams) => void;
}

export function LayoutParamsForm({
  style,
  params,
  marginContext = null,
  unit,
  onChange,
}: LayoutParamsFormProps) {
  const uid = useId();
  if (!style) return null;

  const activeUnit = resolveLayoutUnit(unit);
  const unitLabel = layoutUnitLabel(activeUnit);
  const patch = (partial: Partial<LayoutWizardParams>) => onChange({ ...params, ...partial });
  const isMixLength = style.id === "mix_length";
  const isRibbon = style.id === "ribbon_repeat" || style.layout === "ribbon";
  const isAsset = style.id === "asset";
  const isPunchDown = style.id === "punchdown_block";
  const isPanel = (style.layout === "panel" || style.layout === "terminal") && !isPunchDown;
  const showTextField = !isMixLength && !isAsset;
  const noteParts = [style.description, style.requires].filter(Boolean);
  const specialPreview = resolveSpecialShapePreviewSizeMm(style.id, params, marginContext);
  const previewWidthMm = specialPreview ? specialPreview.widthMm : style.width_mm;
  const previewHeightMm = specialPreview ? specialPreview.heightMm : style.height_mm;

  return (
    <div className={styles.paramsSection} data-testid="layout-params-form">
      <div className={styles.paramsHeader}>
        <h3 className={styles.paramsTitle}>{t("uLayout.paramsHeading")}</h3>
        <span className={styles.sizeTag} data-testid="layout-style-size">
          {t("uLayout.sizePreviewUnit", {
            width: formatLayoutLength(previewWidthMm, activeUnit),
            height: formatLayoutLength(previewHeightMm, activeUnit),
            unit: unitLabel,
          })}
        </span>
      </div>

      {noteParts.length > 0 && (
        <p className={styles.styleNote} data-testid="layout-style-note">
          {noteParts.join(" · ")}
        </p>
      )}

      {showTextField && (
        <div className={styles.field}>
          <label className={styles.fieldLabel} htmlFor={`${uid}-text`}>
            {t("uLayout.field.text")}
          </label>
          <input
            id={`${uid}-text`}
            type="text"
            className={styles.input}
            maxLength={80}
            value={params.text}
            placeholder={t("uLayout.field.textPlaceholder")}
            data-testid="layout-param-text"
            onChange={(e) => patch({ text: e.target.value })}
          />
        </div>
      )}

      {isMixLength && (
        <div className={styles.field}>
          <label className={styles.fieldLabel} htmlFor={`${uid}-mix`}>
            {t("uLayout.field.mixLines")}
          </label>
          <textarea
            id={`${uid}-mix`}
            className={styles.textarea}
            rows={4}
            value={params.mixLines}
            placeholder={t("uLayout.field.mixPlaceholder")}
            data-testid="layout-param-mix-lines"
            onChange={(e) => patch({ mixLines: e.target.value })}
          />
        </div>
      )}

      {isRibbon && (
        <div className={styles.grid2}>
          <NumberField
            label={t("uLayout.field.ribbonLength")}
            value={toDisplayLength(params.ribbonLength, activeUnit)}
            min={toDisplayBound(RIBBON_DEFAULTS.minLengthMm, activeUnit)}
            max={toDisplayBound(RIBBON_DEFAULTS.maxLengthMm, activeUnit)}
            step={lengthFieldStep(activeUnit, 1)}
            decimals={lengthFieldDecimals(activeUnit, 0)}
            unit={unitLabel}
            testId="layout-param-ribbon-length"
            onCommit={(val) =>
              patch({
                ribbonLength: fromDisplayLength(
                  val,
                  activeUnit,
                  RIBBON_DEFAULTS.minLengthMm,
                  RIBBON_DEFAULTS.maxLengthMm,
                ),
              })
            }
          />
          <NumberField
            label={t("uLayout.field.ribbonInterval")}
            value={toDisplayLength(params.ribbonInterval, activeUnit)}
            min={toDisplayBound(RIBBON_DEFAULTS.minIntervalMm, activeUnit)}
            max={toDisplayBound(RIBBON_DEFAULTS.maxIntervalMm, activeUnit)}
            step={lengthFieldStep(activeUnit, 1)}
            decimals={lengthFieldDecimals(activeUnit, 0)}
            unit={unitLabel}
            testId="layout-param-ribbon-interval"
            onCommit={(val) =>
              patch({
                ribbonInterval: fromDisplayLength(
                  val,
                  activeUnit,
                  RIBBON_DEFAULTS.minIntervalMm,
                  RIBBON_DEFAULTS.maxIntervalMm,
                ),
              })
            }
          />
        </div>
      )}

      {isAsset && (
        <div className={styles.stack}>
          <div className={styles.field}>
            <label className={styles.fieldLabel} htmlFor={`${uid}-asset`}>
              {t("uLayout.field.assetVariant")}
            </label>
            <select
              id={`${uid}-asset`}
              className={styles.select}
              value={params.assetVariant}
              data-testid="layout-param-asset-variant"
              onChange={(e) =>
                onChange(applyLayoutPresetChange(params, "assetVariant", e.target.value))
              }
            >
              {RUNTIME_EQUIPMENT_TEMPLATES.map((tpl) => (
                <option key={tpl.id} value={tpl.id}>
                  {`${tpl.name} (${tpl.widths.map((w) => formatLayoutLength(w, activeUnit)).join("/")} ${unitLabel})`}
                </option>
              ))}
            </select>
          </div>
          <div className={styles.switchList}>
            <ToggleSwitch
              label={t("uLayout.field.assetIncludeBarcode")}
              checked={params.assetIncludeBarcode}
              testId="layout-param-asset-barcode"
              onChange={(assetIncludeBarcode) => patch({ assetIncludeBarcode })}
            />
            <ToggleSwitch
              label={t("uLayout.field.assetCheckDigit")}
              checked={params.assetCheckDigit}
              disabled={!params.assetIncludeBarcode}
              testId="layout-param-asset-check-digit"
              onChange={(assetCheckDigit) => patch({ assetCheckDigit })}
            />
          </div>
        </div>
      )}

      <LayoutPanelParamsForm
        uid={uid}
        isPanel={isPanel}
        isPunchDown={isPunchDown}
        params={params}
        unit={activeUnit}
        onPatch={patch}
      />

      <LayoutCableParamsForm
        uid={uid}
        style={style}
        params={params}
        unit={activeUnit}
        onChange={onChange}
        onPatch={patch}
      />

      <SpecialShapeParamsForm
        style={style}
        params={params}
        unit={activeUnit}
        deviceSizeLocked={specialPreview?.fromDevice ?? false}
        onChange={onChange}
      />
    </div>
  );
}
