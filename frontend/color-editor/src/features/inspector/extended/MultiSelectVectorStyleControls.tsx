import { useId, useState } from "react";
import { DEFAULT_FRAME_STROKE_MM, FRAME_STROKE_RANGE } from "../../../assets/unified-catalog.ts";
import { t } from "../../../i18n/index.ts";
import {
  MONO_BLACK,
  UNIFIED_LINE_STYLES,
  type UnifiedColorMode,
  type UnifiedFrameObject,
  type UnifiedLineObject,
  type UnifiedLineStyle,
  type UnifiedShapeObject,
  type UnifiedSymbolObject,
} from "../../../model/index.ts";
import type { UnifiedEditorStoreApi } from "../../../store/index.ts";
import {
  type CoreLengthUnit,
  coreInspectorStyles as cs,
  displayLength,
  formatDisplayLength,
  parseDisplayLengthToMm,
  UnifiedColorPicker,
} from "../core/index.ts";
import {
  type MixedValue,
  resolveSharedColor,
  resolveSharedNumber,
  resolveSharedValue,
} from "./multi-select-helpers.ts";

export interface MixedNumericInputProps {
  readonly label: string;
  readonly value: MixedValue<number>;
  readonly min: number;
  readonly max: number;
  readonly step: number;
  readonly unitLabel?: string;
  readonly disabled: boolean;
  readonly testId: string;
  readonly formatValue: (v: number) => string;
  readonly onCommit: (v: number) => void;
}

export function MixedNumericInput({
  label,
  value,
  min,
  max,
  step,
  unitLabel,
  disabled,
  testId,
  formatValue,
  onCommit,
}: MixedNumericInputProps) {
  const inputId = useId();
  const formatted = value.mixed ? "" : formatValue(value.value);
  const [draft, setDraft] = useState(formatted);
  const [focused, setFocused] = useState(false);

  const commit = (raw: string) => {
    const trimmed = raw.trim();
    if (!trimmed) return;
    const parsed = Number(trimmed);
    if (!Number.isFinite(parsed)) return;
    onCommit(Math.max(min, Math.min(max, parsed)));
  };

  return (
    <div className={cs.field}>
      <label className={cs.fieldLabel} htmlFor={inputId}>
        {unitLabel ? `${label} (${unitLabel})` : label}
      </label>
      <input
        id={inputId}
        type="number"
        className={cs.input}
        data-testid={testId}
        placeholder={value.mixed ? t("inspector.multi.mixed") : undefined}
        value={focused ? draft : formatted}
        min={min}
        max={max}
        step={step}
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

interface VectorStyleBaseProps {
  readonly colorMode: UnifiedColorMode;
  readonly unit: CoreLengthUnit;
  readonly unitText: string;
  readonly fineStep: number;
  readonly disabled: boolean;
  readonly store: UnifiedEditorStoreApi;
  readonly commitUniform: (patch: Record<string, unknown>) => void;
}

export function MultiSelectShapeControls({
  items,
  colorMode,
  unit,
  unitText,
  fineStep,
  disabled,
  store,
  commitUniform,
}: VectorStyleBaseProps & { readonly items: readonly UnifiedShapeObject[] }) {
  const sharedFill = resolveSharedColor(items.map((o) => o.fill_color));
  const sharedStroke = resolveSharedColor(items.map((o) => o.stroke_color));
  const sharedWidth = resolveSharedNumber(items.map((o) => o.stroke_width_mm));
  const sharedStyle = resolveSharedValue(items.map((o) => o.line_style));

  return (
    <>
      <UnifiedColorPicker
        label={t("inspector.shape.fill")}
        value={sharedFill.mixed ? MONO_BLACK : sharedFill.value}
        mixed={sharedFill.mixed}
        colorMode={colorMode}
        allowNone
        disabled={disabled}
        testId="ext-multi-shape-fill"
        onChangeStart={() => {
          store.getState().beginTransaction("multi-shape-fill");
        }}
        onChange={(fill_color) =>
          commitUniform({
            fill_color,
            fill_pattern: fill_color === "none" ? "none" : "solid",
          })
        }
        onChangeEnd={() => {
          store.getState().commitTransaction();
        }}
      />
      <UnifiedColorPicker
        label={t("inspector.shape.stroke")}
        value={sharedStroke.mixed ? MONO_BLACK : sharedStroke.value}
        mixed={sharedStroke.mixed}
        colorMode={colorMode}
        allowNone
        disabled={disabled}
        testId="ext-multi-shape-stroke"
        onChangeStart={() => {
          store.getState().beginTransaction("multi-shape-stroke");
        }}
        onChange={(stroke_color) => commitUniform({ stroke_color })}
        onChangeEnd={() => {
          store.getState().commitTransaction();
        }}
      />
      <MixedNumericInput
        label={t("inspector.shape.strokeWidth")}
        value={sharedWidth}
        min={0}
        max={displayLength(10, unit)}
        step={fineStep}
        unitLabel={unitText}
        disabled={disabled}
        testId="ext-multi-shape-stroke-width"
        formatValue={(mm) => formatDisplayLength(mm, unit)}
        onCommit={(v) =>
          commitUniform({
            stroke_width_mm: Number(
              Math.max(0, Math.min(10, parseDisplayLengthToMm(v, unit))).toFixed(3),
            ),
          })
        }
      />
      <div className={cs.field}>
        <span className={cs.fieldLabel}>{t("uInsp.shape.lineStyle")}</span>
        <select
          className={cs.select}
          aria-label={t("uInsp.shape.lineStyle")}
          data-testid="ext-multi-shape-line-style"
          value={sharedStyle.mixed ? "" : sharedStyle.value}
          disabled={disabled}
          onChange={(e) => {
            if (e.target.value) {
              commitUniform({ line_style: e.target.value as UnifiedLineStyle, dash: [] });
            }
          }}
        >
          {sharedStyle.mixed && <option value="">{t("inspector.multi.mixed")}</option>}
          {UNIFIED_LINE_STYLES.map((style) => (
            <option key={style} value={style}>
              {t(`uInsp.lineStyle.${style}`)}
            </option>
          ))}
        </select>
      </div>
    </>
  );
}

export function MultiSelectLineControls({
  items,
  colorMode,
  unit,
  unitText,
  fineStep,
  disabled,
  store,
  commitUniform,
}: VectorStyleBaseProps & { readonly items: readonly UnifiedLineObject[] }) {
  const sharedStroke = resolveSharedColor(items.map((o) => o.stroke_color));
  const sharedWidth = resolveSharedNumber(items.map((o) => o.stroke_width_mm));
  const sharedStyle = resolveSharedValue(items.map((o) => o.line_style));

  return (
    <>
      <UnifiedColorPicker
        label={t("inspector.line.color")}
        value={sharedStroke.mixed ? MONO_BLACK : sharedStroke.value}
        mixed={sharedStroke.mixed}
        colorMode={colorMode}
        disabled={disabled}
        testId="ext-multi-line-color"
        onChangeStart={() => {
          store.getState().beginTransaction("multi-line-color");
        }}
        onChange={(stroke_color) => commitUniform({ stroke_color })}
        onChangeEnd={() => {
          store.getState().commitTransaction();
        }}
      />
      <MixedNumericInput
        label={t("inspector.shape.strokeWidth")}
        value={sharedWidth}
        min={displayLength(0.1, unit)}
        max={displayLength(10, unit)}
        step={fineStep}
        unitLabel={unitText}
        disabled={disabled}
        testId="ext-multi-line-width"
        formatValue={(mm) => formatDisplayLength(mm, unit)}
        onCommit={(v) =>
          commitUniform({
            stroke_width_mm: Number(
              Math.max(0.1, Math.min(10, parseDisplayLengthToMm(v, unit))).toFixed(3),
            ),
          })
        }
      />
      <div className={cs.field}>
        <span className={cs.fieldLabel}>{t("uInsp.shape.lineStyle")}</span>
        <select
          className={cs.select}
          aria-label={t("uInsp.shape.lineStyle")}
          data-testid="ext-multi-line-style"
          value={sharedStyle.mixed ? "" : sharedStyle.value}
          disabled={disabled}
          onChange={(e) => {
            if (e.target.value) {
              commitUniform({ line_style: e.target.value as UnifiedLineStyle, dash: [] });
            }
          }}
        >
          {sharedStyle.mixed && <option value="">{t("inspector.multi.mixed")}</option>}
          {UNIFIED_LINE_STYLES.map((style) => (
            <option key={style} value={style}>
              {t(`uInsp.lineStyle.${style}`)}
            </option>
          ))}
        </select>
      </div>
    </>
  );
}

export function MultiSelectSymbolControls({
  items,
  colorMode,
  disabled,
  store,
  commitUniform,
}: Pick<VectorStyleBaseProps, "colorMode" | "disabled" | "store" | "commitUniform"> & {
  readonly items: readonly UnifiedSymbolObject[];
}) {
  const sharedColor = resolveSharedColor(items.map((o) => o.color));
  return (
    <UnifiedColorPicker
      label={t("inspector.ext.color")}
      value={sharedColor.mixed ? MONO_BLACK : sharedColor.value}
      mixed={sharedColor.mixed}
      colorMode={colorMode}
      disabled={disabled}
      testId="ext-multi-symbol-color"
      onChangeStart={() => {
        store.getState().beginTransaction("multi-symbol-color");
      }}
      onChange={(color) => commitUniform({ color })}
      onChangeEnd={() => {
        store.getState().commitTransaction();
      }}
    />
  );
}

export function MultiSelectFrameControls({
  items,
  colorMode,
  unit,
  unitText,
  fineStep,
  disabled,
  store,
  commitUniform,
}: VectorStyleBaseProps & { readonly items: readonly UnifiedFrameObject[] }) {
  const sharedStroke = resolveSharedNumber(
    items.map((o) => o.stroke_mm ?? DEFAULT_FRAME_STROKE_MM),
  );
  const sharedColor = resolveSharedColor(items.map((o) => o.color));

  return (
    <>
      <MixedNumericInput
        label={t("inspector.objFrame.stroke")}
        value={sharedStroke}
        min={displayLength(FRAME_STROKE_RANGE[0], unit)}
        max={displayLength(FRAME_STROKE_RANGE[1], unit)}
        step={fineStep}
        unitLabel={unitText}
        disabled={disabled}
        testId="ext-multi-frame-stroke"
        formatValue={(mm) => formatDisplayLength(mm, unit)}
        onCommit={(v) =>
          commitUniform({
            stroke_mm: Number(
              Math.max(
                FRAME_STROKE_RANGE[0],
                Math.min(FRAME_STROKE_RANGE[1], parseDisplayLengthToMm(v, unit)),
              ).toFixed(3),
            ),
          })
        }
      />
      {colorMode !== "monochrome" && (
        <UnifiedColorPicker
          label={t("inspector.ext.color")}
          value={sharedColor.mixed ? MONO_BLACK : sharedColor.value}
          mixed={sharedColor.mixed}
          colorMode={colorMode}
          disabled={disabled}
          testId="ext-multi-frame-color"
          onChangeStart={() => {
            store.getState().beginTransaction("multi-frame-color");
          }}
          onChange={(color) => commitUniform({ color })}
          onChangeEnd={() => {
            store.getState().commitTransaction();
          }}
        />
      )}
    </>
  );
}
