import { t } from "../../../i18n/index.ts";
import {
  isEffectivelyLocked,
  UNIFIED_LINE_CAPS,
  UNIFIED_LINE_STYLES,
  type UnifiedColorMode,
  type UnifiedLineCap,
  type UnifiedLineObject,
  type UnifiedLineStyle,
} from "../../../model/index.ts";
import { selectUnifiedDocument, useUnifiedEditorStore } from "../../../store/index.ts";
import { NumberField, SliderField } from "../../../ui/index.ts";
import styles from "./CoreInspector.module.css";
import {
  type CoreLineEndpoints,
  type CorePanelBaseProps,
  displayLength,
  formatDisplayLength,
  getCoreLineEndpoints,
  lengthDecimals,
  lengthStep,
  linePatchFromEndpoints,
  linePatchFromLengthAndAngle,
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

export interface UnifiedLineInspectorProps extends CorePanelBaseProps {
  readonly object: UnifiedLineObject;
  readonly colorMode: UnifiedColorMode;
}

export function UnifiedLineInspector({
  store,
  object,
  colorMode,
  unit = "mm",
  onFitToPrintArea,
  onSaveObjectAsDefault,
  onResetObjectDefaults,
  onError,
}: UnifiedLineInspectorProps) {
  const doc = useUnifiedEditorStore(selectUnifiedDocument, store);
  const locked = isEffectivelyLocked(doc, object);

  const step = lengthStep(unit);
  const fineStep = lengthStep(unit, true);
  const decimals = lengthDecimals(unit);
  const unitText = t(`uInsp.unit.${unit}`);
  const endpoints = getCoreLineEndpoints(object);
  const hasCaps = object.start_cap !== "none" || object.end_cap !== "none";

  const patch = (next: Record<string, unknown>) => {
    const res = store.getState().updateObject(object.id, next);
    if (!res.ok) onError?.(translateUnifiedStoreError(res.code));
  };

  const commitEndpoint = (field: keyof CoreLineEndpoints, valueMm: number) => {
    const nextEp: CoreLineEndpoints = { ...endpoints, [field]: valueMm };
    patch(linePatchFromEndpoints(nextEp, object));
  };

  return (
    <div className={styles.panel} data-testid="unified-inspector-line" data-color-mode={colorMode}>
      <div className={styles.header}>
        <h3 className={styles.title}>{t("uInsp.line.title")}</h3>
        <ObjectDefaultsActions
          object={object}
          onSaveObjectAsDefault={onSaveObjectAsDefault}
          onResetObjectDefaults={onResetObjectDefaults}
        />
      </div>

      <UnifiedLockedBanner store={store} object={object} onError={onError} />

      {/* Length, angle & endpoints */}
      <InspectorSection title={t("uInsp.line.geomSection")} first testId="unified-line-geom">
        <div className={styles.grid2}>
          <NumberField
            label={t("uInsp.line.length")}
            value={displayLength(object.width_mm, unit)}
            min={displayLength(0.5, unit)}
            max={displayLength(1000, unit)}
            step={step}
            decimals={decimals}
            unit={unitText}
            disabled={locked}
            testId="unified-line-length"
            onCommit={(v) =>
              patch(
                linePatchFromLengthAndAngle(
                  object,
                  Math.max(0.5, parseDisplayLengthToMm(v, unit)),
                  object.rotation_deg,
                ),
              )
            }
          />
          <NumberField
            label={t("uInsp.line.angle")}
            value={object.rotation_deg}
            min={-360}
            max={360}
            step={5}
            decimals={1}
            unit="°"
            disabled={locked}
            testId="unified-line-angle"
            onCommit={(deg) => patch(linePatchFromLengthAndAngle(object, object.width_mm, deg))}
          />
        </div>

        <div className={styles.grid2}>
          <NumberField
            label="X1"
            value={displayLength(endpoints.x1_mm, unit)}
            step={step}
            decimals={decimals}
            unit={unitText}
            disabled={locked}
            testId="unified-line-x1"
            onCommit={(v) => commitEndpoint("x1_mm", parseDisplayLengthToMm(v, unit))}
          />
          <NumberField
            label="Y1"
            value={displayLength(endpoints.y1_mm, unit)}
            step={step}
            decimals={decimals}
            unit={unitText}
            disabled={locked}
            testId="unified-line-y1"
            onCommit={(v) => commitEndpoint("y1_mm", parseDisplayLengthToMm(v, unit))}
          />
          <NumberField
            label="X2"
            value={displayLength(endpoints.x2_mm, unit)}
            step={step}
            decimals={decimals}
            unit={unitText}
            disabled={locked}
            testId="unified-line-x2"
            onCommit={(v) => commitEndpoint("x2_mm", parseDisplayLengthToMm(v, unit))}
          />
          <NumberField
            label="Y2"
            value={displayLength(endpoints.y2_mm, unit)}
            step={step}
            decimals={decimals}
            unit={unitText}
            disabled={locked}
            testId="unified-line-y2"
            onCommit={(v) => commitEndpoint("y2_mm", parseDisplayLengthToMm(v, unit))}
          />
        </div>
      </InspectorSection>

      {/* Stroke color, width & line style */}
      <InspectorSection
        title={t("uInsp.line.styleSection")}
        collapsible
        defaultOpen
        testId="unified-line-style-sec"
      >
        <UnifiedColorPicker
          label={t("inspector.line.color")}
          value={object.stroke_color}
          colorMode={colorMode}
          disabled={locked}
          testId="unified-line-color"
          onChangeStart={() => {
            store.getState().beginTransaction("line-color");
          }}
          onChange={(stroke_color) => patch({ stroke_color })}
          onChangeEnd={() => {
            store.getState().commitTransaction();
          }}
        />

        <SliderField
          label={t("inspector.shape.strokeWidth")}
          value={object.stroke_width_mm}
          min={0.1}
          max={10}
          step={0.1}
          disabled={locked}
          formatValue={(v) => `${formatDisplayLength(v, unit)} ${unitText}`}
          testId="unified-line-width"
          onChangeStart={() => {
            store.getState().beginTransaction("line-width");
          }}
          onChange={(stroke_width_mm) => patch({ stroke_width_mm })}
          onChangeEnd={() => {
            store.getState().commitTransaction();
          }}
        />

        <div>
          <label className={styles.fieldLabel} htmlFor={`u-line-style-${object.id}`}>
            {t("uInsp.shape.lineStyle")}
          </label>
          <select
            id={`u-line-style-${object.id}`}
            className={styles.select}
            data-testid="unified-line-style"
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

      {/* Endpoint arrows & markers */}
      <InspectorSection
        title={t("uInsp.line.capsSection")}
        collapsible
        defaultOpen={hasCaps}
        testId="unified-line-caps-sec"
      >
        <div className={styles.grid2}>
          <div>
            <label className={styles.fieldLabel} htmlFor={`u-line-start-cap-${object.id}`}>
              {t("uInsp.line.startCap")}
            </label>
            <select
              id={`u-line-start-cap-${object.id}`}
              className={styles.select}
              data-testid="unified-line-start-cap"
              value={object.start_cap}
              disabled={locked}
              onChange={(e) => patch({ start_cap: e.target.value as UnifiedLineCap })}
            >
              {UNIFIED_LINE_CAPS.map((cap) => (
                <option key={cap} value={cap}>
                  {t(`uInsp.line.cap.${cap}`)}
                </option>
              ))}
            </select>
          </div>
          <div>
            <label className={styles.fieldLabel} htmlFor={`u-line-end-cap-${object.id}`}>
              {t("uInsp.line.endCap")}
            </label>
            <select
              id={`u-line-end-cap-${object.id}`}
              className={styles.select}
              data-testid="unified-line-end-cap"
              value={object.end_cap}
              disabled={locked}
              onChange={(e) => patch({ end_cap: e.target.value as UnifiedLineCap })}
            >
              {UNIFIED_LINE_CAPS.map((cap) => (
                <option key={cap} value={cap}>
                  {t(`uInsp.line.cap.${cap}`)}
                </option>
              ))}
            </select>
          </div>
        </div>

        {hasCaps && (
          <div className={styles.grid2}>
            <NumberField
              label={t("uInsp.line.capAngle")}
              value={object.cap_angle}
              min={1}
              max={80}
              step={1}
              decimals={0}
              unit="°"
              disabled={locked}
              testId="unified-line-cap-angle"
              onCommit={(cap_angle) =>
                patch({ cap_angle: Math.max(1, Math.min(80, Math.round(cap_angle))) })
              }
            />
            <NumberField
              label={t("uInsp.line.capLength")}
              value={displayLength(object.cap_length_mm, unit)}
              min={displayLength(0.1, unit)}
              max={displayLength(8, unit)}
              step={fineStep}
              decimals={decimals}
              unit={unitText}
              disabled={locked}
              testId="unified-line-cap-length"
              onCommit={(v) =>
                patch({
                  cap_length_mm: Math.max(0.1, Math.min(8, parseDisplayLengthToMm(v, unit))),
                })
              }
            />
          </div>
        )}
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
