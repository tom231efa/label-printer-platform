import { useId } from "react";
import { t } from "../../i18n/index.ts";
import { NumberField, ToggleSwitch } from "../../ui/index.ts";
import styles from "./LayoutWizardDialog.module.css";
import type {
  LayoutGlassesPreset,
  LayoutRoundPreset,
  LayoutStyleSpec,
  LayoutWizardParams,
} from "./layout-types.ts";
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
import {
  SPECIAL_FOLDER_WIDTHS,
  SPECIAL_GLASSES_PRESETS,
  SPECIAL_ROUND_PRESETS,
  SPECIAL_SHAPE_STYLE_IDS,
} from "./special-shape-specs.ts";

export interface SpecialShapeParamsFormProps {
  readonly style: LayoutStyleSpec;
  readonly params: LayoutWizardParams;
  readonly unit?: LayoutLengthUnit;
  readonly deviceSizeLocked?: boolean;
  readonly onChange: (next: LayoutWizardParams) => void;
}

const SPECIAL_NOTE_KEY: Readonly<Record<string, string>> = {
  cd_dvd_label: "uLayout.special.cdNote",
  wristband: "uLayout.special.wristbandNote",
  price_tag: "uLayout.special.priceTagNote",
  glasses_tag: "uLayout.special.glassesNote",
  self_expiring: "uLayout.special.expiringNote",
  folder_index: "uLayout.special.folderNote",
};

export function SpecialShapeParamsForm({
  style,
  params,
  unit,
  deviceSizeLocked = false,
  onChange,
}: SpecialShapeParamsFormProps) {
  const uid = useId();
  if (!SPECIAL_SHAPE_STYLE_IDS.has(style.id)) return null;

  const activeUnit = resolveLayoutUnit(unit);
  const unitLabel = layoutUnitLabel(activeUnit);

  const patch = (partial: Partial<LayoutWizardParams>) => onChange({ ...params, ...partial });
  const noteKey = SPECIAL_NOTE_KEY[style.id];
  const supportsBorder =
    style.id === "round_label" ||
    style.id === "cd_dvd_label" ||
    style.id === "oval_label" ||
    style.id === "price_tag" ||
    style.id === "self_expiring" ||
    style.id === "folder_index";
  const supportsQr =
    style.id === "wristband" || style.id === "price_tag" || style.id === "self_expiring";
  const supportsInvert =
    style.id === "price_tag" || style.id === "glasses_tag" || style.id === "folder_index";

  return (
    <div className={styles.stack} data-testid={`layout-params-${style.id}`}>
      {noteKey && <p className={styles.styleNote}>{t(noteKey)}</p>}
      {deviceSizeLocked && (
        <p className={styles.styleNote} data-testid="layout-special-device-locked">
          {t("uLayout.special.deviceLockedNote")}
        </p>
      )}

      <div className={styles.grid2}>
        {style.id === "round_label" && (
          <div className={styles.field}>
            <label className={styles.fieldLabel} htmlFor={`${uid}-round-preset`}>
              {t("uLayout.field.roundPreset")}
            </label>
            <select
              id={`${uid}-round-preset`}
              className={styles.select}
              value={params.roundPreset}
              disabled={deviceSizeLocked}
              data-testid="layout-param-round-preset"
              onChange={(e) => patch({ roundPreset: e.target.value as LayoutRoundPreset })}
            >
              {SPECIAL_ROUND_PRESETS.map((item) => (
                <option key={item.id} value={item.id}>
                  {item.label}
                </option>
              ))}
            </select>
          </div>
        )}

        {style.id === "glasses_tag" && (
          <div className={styles.field}>
            <label className={styles.fieldLabel} htmlFor={`${uid}-glasses-preset`}>
              {t("uLayout.field.glassesPreset")}
            </label>
            <select
              id={`${uid}-glasses-preset`}
              className={styles.select}
              value={params.glassesPreset}
              disabled={deviceSizeLocked}
              data-testid="layout-param-glasses-preset"
              onChange={(e) => patch({ glassesPreset: e.target.value as LayoutGlassesPreset })}
            >
              {SPECIAL_GLASSES_PRESETS.map((item) => (
                <option key={item.id} value={item.id}>
                  {item.label}
                </option>
              ))}
            </select>
          </div>
        )}

        {style.id === "folder_index" && (
          <>
            <div className={styles.field}>
              <label className={styles.fieldLabel} htmlFor={`${uid}-folder-width`}>
                {t("uLayout.field.folderWidth")}
              </label>
              <select
                id={`${uid}-folder-width`}
                className={styles.select}
                value={params.folderWidthMm}
                disabled={deviceSizeLocked}
                data-testid="layout-param-folder-width"
                onChange={(e) => patch({ folderWidthMm: Number(e.target.value) })}
              >
                {SPECIAL_FOLDER_WIDTHS.map((w) => (
                  <option key={w} value={w}>
                    {`${formatLayoutLength(w, activeUnit)} ${unitLabel}`}
                  </option>
                ))}
              </select>
            </div>
            <NumberField
              label={t("uLayout.field.folderLength")}
              value={toDisplayLength(params.folderLengthMm, activeUnit)}
              min={toDisplayBound(20, activeUnit)}
              max={toDisplayBound(200, activeUnit)}
              step={lengthFieldStep(activeUnit, 5)}
              decimals={lengthFieldDecimals(activeUnit, 0)}
              unit={unitLabel}
              testId="layout-param-folder-length"
              onCommit={(val) =>
                patch({ folderLengthMm: fromDisplayLength(val, activeUnit, 20, 200) })
              }
            />
          </>
        )}

        <div className={styles.field}>
          <label className={styles.fieldLabel} htmlFor={`${uid}-special-sub`}>
            {t("uLayout.field.specialSubtitle")}
          </label>
          <input
            id={`${uid}-special-sub`}
            type="text"
            className={styles.input}
            maxLength={80}
            value={params.specialSubtitle}
            placeholder={t("uLayout.field.specialSubtitlePlaceholder")}
            data-testid="layout-param-special-subtitle"
            onChange={(e) => patch({ specialSubtitle: e.target.value })}
          />
        </div>
      </div>

      {supportsBorder && (
        <ToggleSwitch
          label={t("uLayout.field.specialShowBorder")}
          checked={params.specialShowBorder}
          testId="layout-param-special-border"
          onChange={(specialShowBorder) => patch({ specialShowBorder })}
        />
      )}

      {supportsQr && (
        <ToggleSwitch
          label={t("uLayout.field.specialIncludeQr")}
          checked={params.specialIncludeQr}
          testId="layout-param-special-qr"
          onChange={(specialIncludeQr) => patch({ specialIncludeQr })}
        />
      )}

      {supportsInvert && (
        <ToggleSwitch
          label={t("uLayout.field.specialInvertBack")}
          checked={params.specialInvertBack}
          testId="layout-param-special-invert"
          onChange={(specialInvertBack) => patch({ specialInvertBack })}
        />
      )}
    </div>
  );
}
