import { useId, useState } from "react";
import { t } from "../../../i18n/index.ts";
import {
  getModeCapabilities,
  isEffectivelyLocked,
  MONO_BLACK,
  MONO_WHITE,
  UNIFIED_ARC_KINDS,
  UNIFIED_FILL_PATTERNS,
  UNIFIED_LINE_STYLES,
  UNIFIED_SHAPE_KINDS,
  type UnifiedArcKind,
  type UnifiedColorMode,
  type UnifiedFillPattern,
  type UnifiedLineStyle,
  type UnifiedShapeKind,
  type UnifiedShapeObject,
} from "../../../model/index.ts";
import { selectUnifiedDocument, useUnifiedEditorStore } from "../../../store/index.ts";
import { NumberField, SliderField, ToggleSwitch } from "../../../ui/index.ts";
import styles from "./CoreInspector.module.css";
import {
  type CoreLengthUnit,
  type CorePanelBaseProps,
  displayLength,
  formatDisplayLength,
  lengthDecimals,
  lengthStep,
  parseDisplayLengthToMm,
  translateUnifiedStoreError,
} from "./core-inspector-types.ts";
import { InspectorSection } from "./InspectorSection.tsx";
import { ObjectDefaultsActions } from "./ObjectDefaultsActions.tsx";
import { UnifiedColorPicker } from "./UnifiedColorPicker.tsx";
import {
  UnifiedCommonTransformSection,
  UnifiedLockedBanner,
} from "./UnifiedCommonTransformSection.tsx";

export interface UnifiedShapeInspectorProps extends CorePanelBaseProps {
  readonly object: UnifiedShapeObject;
  readonly colorMode: UnifiedColorMode;
}

interface OptionalRadiusYProps {
  readonly valueMm: number | undefined;
  readonly unit: CoreLengthUnit;
  readonly disabled: boolean;
  readonly onCommit: (valueMm: number | undefined) => void;
}

function OptionalRadiusYInput({ valueMm, unit, disabled, onCommit }: OptionalRadiusYProps) {
  const inputId = useId();
  const formatted = valueMm !== undefined ? formatDisplayLength(valueMm, unit) : "";
  const [draft, setDraft] = useState(formatted);
  const [focused, setFocused] = useState(false);

  const commit = (raw: string) => {
    const trimmed = raw.trim();
    if (trimmed === "") {
      onCommit(undefined);
      return;
    }
    const parsed = Number(trimmed);
    if (!Number.isFinite(parsed)) return;
    onCommit(Math.max(0, Math.min(200, parseDisplayLengthToMm(parsed, unit))));
  };

  return (
    <div>
      <label className={styles.fieldLabel} htmlFor={inputId}>
        {t("uInsp.shape.radiusY")}
      </label>
      <input
        id={inputId}
        type="number"
        className={styles.input}
        data-testid="unified-shape-radius-y"
        placeholder={t("uInsp.shape.radiusYSame")}
        value={focused ? draft : formatted}
        min={0}
        max={displayLength(200, unit)}
        step={lengthStep(unit)}
        disabled={disabled}
        onFocus={() => {
          setDraft(formatted);
          setFocused(true);
        }}
        onChange={(e) => setDraft(e.target.value)}
        onBlur={(e) => {
          setFocused(false);
          commit(e.target.value);
        }}
        onKeyDown={(e) => {
          if (e.key === "Enter") e.currentTarget.blur();
          else if (e.key === "Escape") {
            setFocused(false);
            e.currentTarget.blur();
          }
        }}
      />
    </div>
  );
}

export function UnifiedShapeInspector({
  store,
  object,
  colorMode,
  unit = "mm",
  onFitToPrintArea,
  onSaveObjectAsDefault,
  onResetObjectDefaults,
  onError,
}: UnifiedShapeInspectorProps) {
  const doc = useUnifiedEditorStore(selectUnifiedDocument, store);
  const locked = isEffectivelyLocked(doc, object);
  const caps = getModeCapabilities(colorMode);

  const step = lengthStep(unit);
  const fineStep = lengthStep(unit, true);
  const decimals = lengthDecimals(unit);
  const unitText = t(`uInsp.unit.${unit}`);

  const patch = (next: Record<string, unknown>) => {
    const res = store.getState().updateObject(object.id, next);
    if (!res.ok) onError?.(translateUnifiedStoreError(res.code));
  };

  const isClosed = !(object.shape_kind === "arc" && object.arc_kind === "open");
  const isPatternFill =
    caps.supportsFillPattern && object.fill_pattern !== "none" && object.fill_pattern !== "solid";
  const hasSolidFill = object.fill_color !== "none" && object.fill_pattern !== "none";

  const handleFillPatternChange = (pattern: UnifiedFillPattern) => {
    if (pattern === "none") {
      patch({ fill_pattern: "none", fill_color: "none" });
    } else if (pattern === "solid") {
      patch({
        fill_pattern: "solid",
        fill_color: object.fill_color !== "none" ? object.fill_color : MONO_BLACK,
      });
    } else {
      patch({
        fill_pattern: pattern,
        fill_color: "none",
        pattern_color: object.pattern_color ?? MONO_BLACK,
        pattern_bg: object.pattern_bg ?? MONO_WHITE,
        pattern_spacing_mm: object.pattern_spacing_mm ?? 1.2,
      });
    }
  };

  const handleFullColorNoFill = (noFill: boolean) => {
    if (noFill) {
      patch({ fill_pattern: "none", fill_color: "none" });
    } else {
      patch({
        fill_pattern: "solid",
        fill_color: object.fill_color !== "none" ? object.fill_color : "#EBF3FC",
      });
    }
  };

  return (
    <div className={styles.panel} data-testid="unified-inspector-shape" data-color-mode={colorMode}>
      <div className={styles.header}>
        <h3 className={styles.title}>{t("uInsp.shape.title")}</h3>
        <ObjectDefaultsActions
          object={object}
          onSaveObjectAsDefault={onSaveObjectAsDefault}
          onResetObjectDefaults={onResetObjectDefaults}
        />
      </div>

      <UnifiedLockedBanner store={store} object={object} onError={onError} />

      {/* Geometry */}
      <InspectorSection title={t("uInsp.shape.geomSection")} first testId="unified-shape-geom">
        <div className={styles.grid2}>
          {UNIFIED_SHAPE_KINDS.map((kind: UnifiedShapeKind) => (
            <button
              key={kind}
              type="button"
              className={styles.segBtn}
              aria-pressed={object.shape_kind === kind}
              disabled={locked}
              data-testid={`unified-shape-kind-${kind}`}
              onClick={() => patch({ shape_kind: kind })}
            >
              {t(`uInsp.shape.kind.${kind}`)}
            </button>
          ))}
        </div>

        {object.shape_kind === "rect" && (
          <div className={styles.grid2}>
            <NumberField
              label={t("uInsp.shape.radiusX")}
              value={displayLength(object.radius_mm, unit)}
              min={0}
              max={displayLength(200, unit)}
              step={step}
              decimals={decimals}
              unit={unitText}
              disabled={locked}
              testId="unified-shape-radius-x"
              onCommit={(v) =>
                patch({ radius_mm: Math.max(0, Math.min(200, parseDisplayLengthToMm(v, unit))) })
              }
            />
            <OptionalRadiusYInput
              valueMm={object.radius_y_mm}
              unit={unit}
              disabled={locked}
              onCommit={(radius_y_mm) => {
                const res = store.getState().updateObject(object.id, (draft) => {
                  if (draft.type !== "shape") return;
                  if (radius_y_mm === undefined) delete draft.radius_y_mm;
                  else draft.radius_y_mm = radius_y_mm;
                });
                if (!res.ok) onError?.(translateUnifiedStoreError(res.code));
              }}
            />
          </div>
        )}

        {object.shape_kind === "polygon" && (
          <>
            <NumberField
              label={t("uInsp.shape.sides")}
              value={object.sides}
              min={3}
              max={60}
              step={1}
              decimals={0}
              disabled={locked}
              testId="unified-shape-sides"
              onCommit={(v) => patch({ sides: Math.max(3, Math.min(60, Math.round(v))) })}
            />
            <ToggleSwitch
              label={t("uInsp.shape.star")}
              checked={object.star}
              disabled={locked}
              testId="unified-shape-star"
              onChange={(star) => patch({ star })}
            />
            {object.star && (
              <SliderField
                label={t("uInsp.shape.starRatio")}
                value={object.star_ratio}
                min={0}
                max={100}
                step={1}
                disabled={locked}
                formatValue={(v) => `${String(Math.round(v))}%`}
                testId="unified-shape-star-ratio"
                onChangeStart={() => {
                  store.getState().beginTransaction("shape-star-ratio");
                }}
                onChange={(star_ratio) => patch({ star_ratio })}
                onChangeEnd={() => {
                  store.getState().commitTransaction();
                }}
              />
            )}
          </>
        )}

        {object.shape_kind === "arc" && (
          <>
            <div>
              <span className={styles.fieldLabel}>{t("uInsp.shape.arcKind")}</span>
              <div className={styles.btnRow}>
                {UNIFIED_ARC_KINDS.map((kind: UnifiedArcKind) => (
                  <button
                    key={kind}
                    type="button"
                    className={styles.segBtn}
                    aria-pressed={object.arc_kind === kind}
                    disabled={locked}
                    data-testid={`unified-shape-arc-${kind}`}
                    onClick={() => patch({ arc_kind: kind })}
                  >
                    {t(`uInsp.shape.arcKind.${kind}`)}
                  </button>
                ))}
              </div>
            </div>
            <div className={styles.grid2}>
              <NumberField
                label={t("uInsp.shape.startAngle")}
                value={object.start_angle}
                min={-360}
                max={720}
                step={5}
                decimals={0}
                unit="°"
                disabled={locked}
                testId="unified-shape-start-angle"
                onCommit={(start_angle) => patch({ start_angle })}
              />
              <NumberField
                label={t("uInsp.shape.endAngle")}
                value={object.end_angle}
                min={-360}
                max={720}
                step={5}
                decimals={0}
                unit="°"
                disabled={locked}
                testId="unified-shape-end-angle"
                onCommit={(end_angle) => patch({ end_angle })}
              />
            </div>
          </>
        )}
      </InspectorSection>

      {/* Fill (hidden for open arc; pattern selector hidden in full_color) */}
      {isClosed && (
        <InspectorSection
          title={t("uInsp.shape.fillSection")}
          collapsible
          defaultOpen
          testId="unified-shape-fill-sec"
        >
          {caps.supportsFillPattern ? (
            <>
              <div>
                <label className={styles.fieldLabel} htmlFor={`u-shape-pat-${object.id}`}>
                  {t("uInsp.shape.fillPattern")}
                </label>
                <select
                  id={`u-shape-pat-${object.id}`}
                  className={styles.select}
                  data-testid="unified-shape-fill-pattern"
                  value={object.fill_pattern}
                  disabled={locked}
                  onChange={(e) => handleFillPatternChange(e.target.value as UnifiedFillPattern)}
                >
                  {UNIFIED_FILL_PATTERNS.map((pat) => (
                    <option key={pat} value={pat}>
                      {t(`uInsp.shape.pattern.${pat}`)}
                    </option>
                  ))}
                </select>
              </div>

              {object.fill_pattern === "solid" && (
                <UnifiedColorPicker
                  label={t("inspector.shape.fill")}
                  value={object.fill_color === "none" ? MONO_BLACK : object.fill_color}
                  colorMode={colorMode}
                  disabled={locked}
                  testId="unified-shape-fill-color"
                  onChangeStart={() => {
                    store.getState().beginTransaction("shape-fill");
                  }}
                  onChange={(fill_color) => patch({ fill_color, fill_pattern: "solid" })}
                  onChangeEnd={() => {
                    store.getState().commitTransaction();
                  }}
                />
              )}

              {isPatternFill && (
                <>
                  <UnifiedColorPicker
                    label={t("uInsp.shape.patternColor")}
                    value={object.pattern_color ?? MONO_BLACK}
                    colorMode={colorMode}
                    disabled={locked}
                    testId="unified-shape-pattern-color"
                    onChange={(pattern_color) => patch({ pattern_color })}
                  />
                  <UnifiedColorPicker
                    label={t("uInsp.shape.patternBg")}
                    value={object.pattern_bg ?? MONO_WHITE}
                    colorMode={colorMode}
                    allowTransparent
                    disabled={locked}
                    testId="unified-shape-pattern-bg"
                    onChange={(pattern_bg) => patch({ pattern_bg })}
                  />
                  <NumberField
                    label={t("uInsp.shape.patternSpacing")}
                    value={displayLength(object.pattern_spacing_mm ?? 1.2, unit)}
                    min={displayLength(0.4, unit)}
                    max={displayLength(20, unit)}
                    step={fineStep}
                    decimals={decimals}
                    unit={unitText}
                    disabled={locked}
                    testId="unified-shape-pattern-spacing"
                    onCommit={(v) =>
                      patch({
                        pattern_spacing_mm: Math.max(
                          0.4,
                          Math.min(20, parseDisplayLengthToMm(v, unit)),
                        ),
                      })
                    }
                  />
                </>
              )}
            </>
          ) : (
            <>
              <ToggleSwitch
                label={t("inspector.shape.noFill")}
                checked={!hasSolidFill}
                disabled={locked}
                testId="unified-shape-no-fill"
                onChange={handleFullColorNoFill}
              />
              {hasSolidFill && (
                <UnifiedColorPicker
                  label={t("inspector.shape.fill")}
                  value={object.fill_color}
                  colorMode={colorMode}
                  disabled={locked}
                  testId="unified-shape-fill-color"
                  onChangeStart={() => {
                    store.getState().beginTransaction("shape-fill");
                  }}
                  onChange={(fill_color) => patch({ fill_color, fill_pattern: "solid" })}
                  onChangeEnd={() => {
                    store.getState().commitTransaction();
                  }}
                />
              )}
            </>
          )}
        </InspectorSection>
      )}

      {/* Stroke */}
      <InspectorSection
        title={t("uInsp.shape.strokeSection")}
        collapsible
        defaultOpen
        testId="unified-shape-stroke-sec"
      >
        <UnifiedColorPicker
          label={t("inspector.shape.stroke")}
          value={object.stroke_color}
          colorMode={colorMode}
          allowNone
          disabled={locked}
          testId="unified-shape-stroke-color"
          onChangeStart={() => {
            store.getState().beginTransaction("shape-stroke");
          }}
          onChange={(stroke_color) => patch({ stroke_color })}
          onChangeEnd={() => {
            store.getState().commitTransaction();
          }}
        />

        <SliderField
          label={t("inspector.shape.strokeWidth")}
          value={object.stroke_width_mm}
          min={0}
          max={10}
          step={0.1}
          disabled={locked}
          formatValue={(v) => `${formatDisplayLength(v, unit)} ${unitText}`}
          testId="unified-shape-stroke-width"
          onChangeStart={() => {
            store.getState().beginTransaction("shape-stroke-width");
          }}
          onChange={(stroke_width_mm) => patch({ stroke_width_mm })}
          onChangeEnd={() => {
            store.getState().commitTransaction();
          }}
        />

        <div>
          <label className={styles.fieldLabel} htmlFor={`u-shape-line-style-${object.id}`}>
            {t("uInsp.shape.lineStyle")}
          </label>
          <select
            id={`u-shape-line-style-${object.id}`}
            className={styles.select}
            data-testid="unified-shape-line-style"
            value={object.line_style}
            disabled={locked}
            onChange={(e) => patch({ line_style: e.target.value as UnifiedLineStyle, dash: [] })}
          >
            {UNIFIED_LINE_STYLES.map((style) => (
              <option key={style} value={style}>
                {t(`uInsp.lineStyle.${style}`)}
              </option>
            ))}
          </select>
        </div>
      </InspectorSection>

      <UnifiedCommonTransformSection
        store={store}
        object={object}
        colorMode={colorMode}
        unit={unit}
        onFitToPrintArea={onFitToPrintArea}
        onError={onError}
      />
    </div>
  );
}
