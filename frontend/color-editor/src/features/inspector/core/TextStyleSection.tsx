import { useState } from "react";
import { t } from "../../../i18n/index.ts";
import {
  UNIFIED_TEXT_ALIGNS,
  UNIFIED_TEXT_BASELINES,
  UNIFIED_TEXT_VALIGNS,
  type UnifiedColorMode,
  type UnifiedDateTimeObject,
  type UnifiedTextAlign,
  type UnifiedTextBaseline,
  type UnifiedTextObject,
  type UnifiedTextValign,
} from "../../../model/index.ts";
import type { UnifiedEditorStoreApi } from "../../../store/index.ts";
import { Icon, IconButton, NumberField } from "../../../ui/index.ts";
import { CoreIcon } from "./CoreIcons.tsx";
import styles from "./CoreInspector.module.css";
import {
  type CoreFontActions,
  type CoreFontOption,
  type CoreLengthUnit,
  displayLength,
  lengthDecimals,
  mmToPt,
  parseDisplayLengthToMm,
  ptToMm,
  translateUnifiedStoreError,
} from "./core-inspector-types.ts";
import { InspectorFontSelect } from "./InspectorFontSelect.tsx";
import { InspectorSection } from "./InspectorSection.tsx";
import { TextColorEffectsSection } from "./TextColorEffectsSection.tsx";
import { TextLayoutSections } from "./TextLayoutSections.tsx";

export interface TextStyleSectionProps {
  readonly store: UnifiedEditorStoreApi;
  readonly object: UnifiedTextObject | UnifiedDateTimeObject;
  readonly colorMode: UnifiedColorMode;
  readonly locked: boolean;
  readonly unit?: CoreLengthUnit;
  readonly includeArc?: boolean;
  readonly showThousandSep?: boolean;
  readonly customFonts?: readonly CoreFontOption[];
  readonly fontActions?: CoreFontActions;
  readonly onError?: (message: string) => void;
}

/**
 * Shared typography, text-box layout, arc, drag-box, and mode-aware color/effects
 * controls for both `UnifiedTextInspector` and `UnifiedDateTimeInspector`.
 */
export function TextStyleSection({
  store,
  object,
  colorMode,
  locked,
  unit = "mm",
  includeArc = true,
  showThousandSep = true,
  customFonts = [],
  fontActions,
  onError,
}: TextStyleSectionProps) {
  const [usePt, setUsePt] = useState(false);
  const decimals = lengthDecimals(unit);
  const activeFontUnit = usePt ? "pt" : unit;

  const patch = (next: Record<string, unknown>) => {
    const res = store.getState().updateObject(object.id, next);
    if (!res.ok) onError?.(translateUnifiedStoreError(res.code));
  };

  const fontSizeValue = usePt
    ? mmToPt(object.font_size_mm)
    : displayLength(object.font_size_mm, unit);
  const fontSizeMin = usePt ? Number(mmToPt(0.5).toFixed(1)) : displayLength(0.5, unit);
  const fontSizeMax = usePt ? Number(mmToPt(200).toFixed(1)) : displayLength(200, unit);
  const fontSizeStep = usePt ? 1 : unit === "in" ? 0.02 : 0.5;
  const fontSizeDecimals = usePt ? 1 : decimals;

  const handleFontSizeCommit = (value: number) => {
    const rawMm = usePt ? ptToMm(value) : parseDisplayLengthToMm(value, unit);
    const clamped = Number(Math.max(0.5, Math.min(200, rawMm)).toFixed(3));
    patch({ font_size_mm: clamped });
  };

  return (
    <>
      <InspectorSection
        title={t("uInsp.text.typography")}
        collapsible
        defaultOpen
        testId="unified-text-typography"
      >
        <div>
          <label className={styles.fieldLabel} htmlFor={`u-text-font-${object.id}`}>
            {t("inspector.text.font")}
          </label>
          <InspectorFontSelect
            id={`u-text-font-${object.id}`}
            testId="unified-text-font"
            currentFamily={object.font_family}
            disabled={locked}
            customFonts={customFonts}
            fontActions={fontActions}
            allowCustomNameInput
            onSelectFamily={(family) => patch({ font_family: family })}
            onError={onError}
          />
        </div>

        <div className={styles.rowTight}>
          <div className={styles.grow}>
            <NumberField
              label={t("inspector.text.size")}
              value={fontSizeValue}
              min={fontSizeMin}
              max={fontSizeMax}
              step={fontSizeStep}
              decimals={fontSizeDecimals}
              disabled={locked}
              testId="unified-text-font-size"
              onCommit={handleFontSizeCommit}
            />
          </div>
          <button
            type="button"
            className={styles.unitBtn}
            style={{ marginTop: 18 }}
            title={t("uInsp.text.sizeUnitToggle")}
            disabled={locked}
            data-testid="unified-text-size-unit"
            onClick={() => setUsePt((prev) => !prev)}
          >
            {t(`uInsp.unit.${activeFontUnit}`)}
          </button>
        </div>

        <div className={styles.row}>
          <span className={styles.inlineLabel}>{t("inspector.text.style")}</span>
          <div className={styles.btnRow}>
            <IconButton
              icon="bold"
              label={t("inspector.text.bold")}
              variant="outlined"
              className={styles.outlinedIconBtn}
              active={object.bold}
              disabled={locked}
              data-testid="unified-text-bold"
              onClick={() => patch({ bold: !object.bold })}
            />
            <IconButton
              icon="italic"
              label={t("inspector.text.italic")}
              variant="outlined"
              className={styles.outlinedIconBtn}
              active={object.italic}
              disabled={locked}
              data-testid="unified-text-italic"
              onClick={() => patch({ italic: !object.italic })}
            />
            <IconButton
              icon="underline"
              label={t("inspector.text.underline")}
              variant="outlined"
              className={styles.outlinedIconBtn}
              active={object.underline}
              disabled={locked}
              data-testid="unified-text-underline"
              onClick={() =>
                patch({
                  underline: !object.underline,
                  ...(!object.underline ? { double_underline: false } : {}),
                })
              }
            />
            <button
              type="button"
              className={styles.iconToggle}
              aria-pressed={object.double_underline}
              aria-label={t("uInsp.text.doubleUnderline")}
              title={t("uInsp.text.doubleUnderline")}
              disabled={locked}
              data-testid="unified-text-double-underline"
              onClick={() =>
                patch({
                  double_underline: !object.double_underline,
                  ...(!object.double_underline ? { underline: false } : {}),
                })
              }
            >
              <CoreIcon name="doubleUnderline" size={14} />
            </button>
            <button
              type="button"
              className={styles.iconToggle}
              aria-pressed={object.strike}
              aria-label={t("uInsp.text.strike")}
              title={t("uInsp.text.strike")}
              disabled={locked}
              data-testid="unified-text-strike"
              onClick={() =>
                patch({
                  strike: !object.strike,
                  ...(!object.strike ? { double_strike: false } : {}),
                })
              }
            >
              <CoreIcon name="strike" size={14} />
            </button>
            <button
              type="button"
              className={styles.iconToggle}
              aria-pressed={object.double_strike}
              aria-label={t("uInsp.text.doubleStrike")}
              title={t("uInsp.text.doubleStrike")}
              disabled={locked}
              data-testid="unified-text-double-strike"
              onClick={() =>
                patch({
                  double_strike: !object.double_strike,
                  ...(!object.double_strike ? { strike: false } : {}),
                })
              }
            >
              <CoreIcon name="doubleStrike" size={14} />
            </button>
          </div>
        </div>

        <div className={styles.row}>
          <span className={styles.inlineLabel}>{t("inspector.text.align")}</span>
          <div className={styles.btnRow}>
            {UNIFIED_TEXT_ALIGNS.map((align: UnifiedTextAlign) => {
              const label =
                align === "justify"
                  ? t("uInsp.text.alignJustify")
                  : t(`ribbon.align.${align === "center" ? "centerX" : align}`);
              return (
                <button
                  key={align}
                  type="button"
                  className={styles.iconToggle}
                  aria-pressed={object.align === align}
                  aria-label={label}
                  title={label}
                  disabled={locked}
                  data-testid={`unified-text-align-${align}`}
                  onClick={() => patch({ align })}
                >
                  {align === "justify" ? (
                    <CoreIcon name="alignJustify" size={14} />
                  ) : (
                    <Icon
                      name={
                        align === "left"
                          ? "alignLeft"
                          : align === "center"
                            ? "alignCenter"
                            : "alignRight"
                      }
                      size={14}
                    />
                  )}
                </button>
              );
            })}
          </div>
        </div>

        <div className={styles.row}>
          <span className={styles.inlineLabel}>{t("uInsp.text.valign")}</span>
          <div className={styles.btnRow}>
            {UNIFIED_TEXT_VALIGNS.map((valign: UnifiedTextValign) => {
              const label = t(`uInsp.text.valign.${valign}`);
              const iconName =
                valign === "top"
                  ? "valignTop"
                  : valign === "middle"
                    ? "valignMiddle"
                    : "valignBottom";
              return (
                <button
                  key={valign}
                  type="button"
                  className={styles.iconToggle}
                  aria-pressed={object.valign === valign}
                  aria-label={label}
                  title={label}
                  disabled={locked}
                  data-testid={`unified-text-valign-${valign}`}
                  onClick={() => patch({ valign })}
                >
                  <CoreIcon name={iconName} size={14} />
                </button>
              );
            })}
          </div>
        </div>

        <div className={styles.row}>
          <span className={styles.inlineLabel}>{t("uInsp.text.baseline")}</span>
          <div className={styles.btnRow}>
            {UNIFIED_TEXT_BASELINES.map((baseline: UnifiedTextBaseline) => (
              <button
                key={baseline}
                type="button"
                className={styles.segBtn}
                aria-pressed={object.baseline === baseline}
                disabled={locked}
                data-testid={`unified-text-baseline-${baseline}`}
                onClick={() => patch({ baseline })}
              >
                {t(`uInsp.text.baseline.${baseline}`)}
              </button>
            ))}
          </div>
        </div>
      </InspectorSection>

      <TextColorEffectsSection
        store={store}
        object={object}
        colorMode={colorMode}
        locked={locked}
        unit={unit}
        onError={onError}
      />

      <TextLayoutSections
        object={object}
        locked={locked}
        unit={unit}
        includeArc={includeArc}
        showThousandSep={showThousandSep}
        onPatch={patch}
      />
    </>
  );
}
