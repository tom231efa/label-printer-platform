import { useId, useState } from "react";
import { t } from "../../../i18n/index.ts";
import {
  UNIFIED_TEXT_BOX_MODES,
  type UnifiedDateTimeObject,
  type UnifiedTextBoxMode,
  type UnifiedTextDragBoxSpec,
  type UnifiedTextObject,
} from "../../../model/index.ts";
import { textBoxPresetFlags } from "../../../shared-mono/editor-text-layout.ts";
import { NumberField, ToggleSwitch } from "../../../ui/index.ts";
import styles from "./CoreInspector.module.css";
import {
  type CoreLengthUnit,
  displayLength,
  formatDisplayLength,
  lengthDecimals,
  lengthStep,
  parseDisplayLengthToMm,
} from "./core-inspector-types.ts";
import { InspectorSection } from "./InspectorSection.tsx";

interface OptionalLengthInputProps {
  readonly label: string;
  readonly valueMm: number | undefined;
  readonly minMm: number;
  readonly maxMm: number;
  readonly unit: CoreLengthUnit;
  readonly disabled: boolean;
  readonly testId?: string;
  readonly onCommit: (valueMm: number | undefined) => void;
}

function OptionalLengthInput({
  label,
  valueMm,
  minMm,
  maxMm,
  unit,
  disabled,
  testId,
  onCommit,
}: OptionalLengthInputProps) {
  const inputId = useId();
  const formatted = valueMm !== undefined ? formatDisplayLength(valueMm, unit) : "";
  const [draft, setDraft] = useState(formatted);
  const [focused, setFocused] = useState(false);

  const display = focused ? draft : formatted;

  const commit = (raw: string) => {
    const trimmed = raw.trim();
    if (trimmed === "") {
      onCommit(undefined);
      return;
    }
    const parsed = Number(trimmed);
    if (!Number.isFinite(parsed)) return;
    const mm = Math.max(minMm, Math.min(maxMm, parseDisplayLengthToMm(parsed, unit)));
    onCommit(mm);
  };

  return (
    <div>
      <label className={styles.fieldLabel} htmlFor={inputId}>
        {label}
      </label>
      <input
        id={inputId}
        type="number"
        className={styles.input}
        data-testid={testId}
        placeholder={t("uInsp.text.unlimited")}
        value={display}
        min={displayLength(minMm, unit)}
        max={displayLength(maxMm, unit)}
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

export interface TextLayoutSectionsProps {
  readonly object: UnifiedTextObject | UnifiedDateTimeObject;
  readonly locked: boolean;
  readonly unit: CoreLengthUnit;
  readonly includeArc: boolean;
  readonly showThousandSep: boolean;
  readonly onPatch: (next: Record<string, unknown>) => void;
}

export function TextLayoutSections({
  object,
  locked,
  unit,
  includeArc,
  showThousandSep,
  onPatch: patch,
}: TextLayoutSectionsProps) {
  const step = lengthStep(unit);
  const fineStep = lengthStep(unit, true);
  const decimals = lengthDecimals(unit);
  const unitText = t(`uInsp.unit.${unit}`);

  const handleBoxModeChange = (mode: UnifiedTextBoxMode) => {
    const flags = textBoxPresetFlags(mode);
    patch({
      text_box_mode: mode,
      wrap_text: flags.wrap_text,
      fix_frame_size: flags.fix_frame_size,
    });
  };

  const updateDragBox = (
    field: keyof UnifiedTextDragBoxSpec,
    value: number | boolean | undefined,
  ) => {
    const next: UnifiedTextDragBoxSpec = { ...(object.drag_box ?? {}) };
    if (field === "variable_length") {
      if (value) next.variable_length = true;
      else delete next.variable_length;
    } else if (value === undefined) {
      delete next[field];
    } else if (typeof value === "number") {
      next[field] = value;
    }
    const hasAny =
      next.max_font_size_mm !== undefined ||
      next.max_text_width_mm !== undefined ||
      next.max_char_spacing_mm !== undefined ||
      Boolean(next.variable_length);
    patch({ drag_box: hasAny ? next : null });
  };

  const drag = object.drag_box ?? {};
  const hasDragValues =
    drag.max_font_size_mm !== undefined ||
    drag.max_text_width_mm !== undefined ||
    drag.max_char_spacing_mm !== undefined ||
    Boolean(drag.variable_length);
  const isArc = object.text_path === "arc";

  return (
    <>
      <InspectorSection
        title={t("uInsp.text.boxSection")}
        collapsible
        defaultOpen={false}
        testId="unified-text-box"
      >
        <div>
          <label className={styles.fieldLabel} htmlFor={`u-text-box-mode-${object.id}`}>
            {t("uInsp.text.boxMode")}
          </label>
          <select
            id={`u-text-box-mode-${object.id}`}
            className={styles.select}
            data-testid="unified-text-box-mode"
            value={object.text_box_mode}
            disabled={locked}
            onChange={(e) => handleBoxModeChange(e.target.value as UnifiedTextBoxMode)}
          >
            {UNIFIED_TEXT_BOX_MODES.map((mode) => (
              <option key={mode} value={mode}>
                {t(`uInsp.text.boxMode.${mode}`)}
              </option>
            ))}
          </select>
        </div>

        <ToggleSwitch
          label={t("inspector.text.vertical")}
          checked={object.vertical}
          disabled={locked}
          testId="unified-text-vertical"
          onChange={(vertical) =>
            patch({ vertical, ...(vertical ? { text_path: "straight" } : {}) })
          }
        />
        <ToggleSwitch
          label={t("uInsp.text.wrapText")}
          checked={object.wrap_text}
          disabled={locked}
          testId="unified-text-wrap"
          onChange={(wrap_text) => patch({ wrap_text })}
        />
        <ToggleSwitch
          label={t("uInsp.text.fixFrameSize")}
          checked={object.fix_frame_size}
          disabled={locked}
          testId="unified-text-fix-frame"
          onChange={(fix_frame_size) => patch({ fix_frame_size })}
        />
        <ToggleSwitch
          label={t("uInsp.text.keepAspect")}
          checked={object.keep_aspect}
          disabled={locked}
          testId="unified-text-keep-aspect"
          onChange={(keep_aspect) => patch({ keep_aspect })}
        />
        {showThousandSep && (
          <ToggleSwitch
            label={t("uInsp.text.thousandSep")}
            checked={object.thousand_sep}
            disabled={locked}
            testId="unified-text-thousand-sep"
            onChange={(thousand_sep) => patch({ thousand_sep })}
          />
        )}

        <div className={styles.grid2}>
          <NumberField
            label={t("inspector.text.lineHeight")}
            value={object.line_height}
            min={0.5}
            max={5}
            step={0.1}
            decimals={2}
            disabled={locked}
            testId="unified-text-line-height"
            onCommit={(line_height) => patch({ line_height })}
          />
          <NumberField
            label={t("inspector.text.letterSpacing")}
            value={displayLength(object.letter_spacing_mm, unit)}
            min={displayLength(-50, unit)}
            max={displayLength(200, unit)}
            step={fineStep}
            decimals={decimals}
            unit={unitText}
            disabled={locked}
            testId="unified-text-letter-spacing"
            onCommit={(v) => patch({ letter_spacing_mm: parseDisplayLengthToMm(v, unit) })}
          />
          <NumberField
            label={t("uInsp.text.scaleX")}
            value={Math.round(object.text_scale_x * 100)}
            min={10}
            max={400}
            step={5}
            decimals={0}
            unit="%"
            disabled={locked}
            testId="unified-text-scale-x"
            onCommit={(pct) => patch({ text_scale_x: Number((pct / 100).toFixed(3)) })}
          />
          <NumberField
            label={t("uInsp.text.scaleY")}
            value={Math.round(object.text_scale_y * 100)}
            min={10}
            max={400}
            step={5}
            decimals={0}
            unit="%"
            disabled={locked}
            testId="unified-text-scale-y"
            onCommit={(pct) => patch({ text_scale_y: Number((pct / 100).toFixed(3)) })}
          />
        </div>
      </InspectorSection>

      {includeArc && (
        <InspectorSection
          title={t("uInsp.text.arcSection")}
          collapsible
          defaultOpen={isArc}
          testId="unified-text-arc"
        >
          <ToggleSwitch
            label={t("uInsp.text.arcEnabled")}
            checked={isArc}
            disabled={locked}
            testId="unified-text-arc-toggle"
            onChange={(enabled) =>
              patch({
                text_path: enabled ? "arc" : "straight",
                ...(enabled
                  ? {
                      vertical: false,
                      arc_degrees: Math.abs(object.arc_degrees) >= 1 ? object.arc_degrees : 120,
                    }
                  : {}),
              })
            }
          />
          {isArc && (
            <div className={styles.grid2}>
              <NumberField
                label={t("uInsp.text.arcDegrees")}
                value={object.arc_degrees}
                min={-330}
                max={330}
                step={5}
                decimals={0}
                unit="°"
                disabled={locked}
                testId="unified-text-arc-degrees"
                onCommit={(deg) => {
                  const safe = Math.abs(deg) < 1 ? (deg < 0 ? -1 : 1) : deg;
                  patch({ arc_degrees: safe });
                }}
              />
              <NumberField
                label={t("uInsp.text.arcRadius")}
                value={displayLength(object.arc_radius_mm, unit)}
                min={displayLength(0.5, unit)}
                max={displayLength(500, unit)}
                step={step}
                decimals={decimals}
                unit={unitText}
                disabled={locked}
                testId="unified-text-arc-radius"
                onCommit={(v) =>
                  patch({
                    arc_radius_mm: Math.max(0.5, Math.min(500, parseDisplayLengthToMm(v, unit))),
                  })
                }
              />
            </div>
          )}
        </InspectorSection>
      )}

      <InspectorSection
        title={t("uInsp.text.dragBoxSection")}
        collapsible
        defaultOpen={hasDragValues}
        testId="unified-text-drag-box"
      >
        <div className={styles.grid3}>
          <OptionalLengthInput
            label={t("uInsp.text.maxFont")}
            valueMm={drag.max_font_size_mm}
            minMm={0.5}
            maxMm={200}
            unit={unit}
            disabled={locked}
            testId="unified-text-drag-max-font"
            onCommit={(v) => updateDragBox("max_font_size_mm", v)}
          />
          <OptionalLengthInput
            label={t("uInsp.text.maxWidth")}
            valueMm={drag.max_text_width_mm}
            minMm={1}
            maxMm={1000}
            unit={unit}
            disabled={locked}
            testId="unified-text-drag-max-width"
            onCommit={(v) => updateDragBox("max_text_width_mm", v)}
          />
          <OptionalLengthInput
            label={t("uInsp.text.maxSpacing")}
            valueMm={drag.max_char_spacing_mm}
            minMm={0}
            maxMm={50}
            unit={unit}
            disabled={locked}
            testId="unified-text-drag-max-spacing"
            onCommit={(v) => updateDragBox("max_char_spacing_mm", v)}
          />
        </div>
        <ToggleSwitch
          label={t("uInsp.text.variableLength")}
          checked={Boolean(drag.variable_length)}
          disabled={locked}
          testId="unified-text-drag-variable"
          onChange={(checked) => updateDragBox("variable_length", checked)}
        />
      </InspectorSection>
    </>
  );
}
