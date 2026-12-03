import { t } from "../../../i18n/index.ts";
import {
  MONO_BLACK,
  type UnifiedColorMode,
  type UnifiedLineStyle,
  type UnifiedTableBorderStyle,
  type UnifiedTableGroup,
} from "../../../model/index.ts";
import type { LengthUnit } from "../../../shared-mono/editor-page.ts";
import {
  type MonoTableBorderRegion,
  type MonoTableBorderRegionSpec,
  type MonoTableGroup,
  matchingBorderPresetId,
  resolveTableBorders,
  TABLE_BORDER_PRESETS,
  TABLE_BORDER_REGIONS,
  TABLE_BORDER_STYLES,
  type TableBorderPreset,
} from "../../../shared-mono/editor-table-borders.ts";
import type { UnifiedEditorStoreApi } from "../../../store/index.ts";
import {
  coreInspectorStyles as cs,
  InspectorSection,
  UnifiedColorPicker,
  UnifiedLengthField,
} from "../core/index.ts";
import styles from "./ExtendedInspector.module.css";
import { translateUnifiedStoreError } from "./extended-types.ts";

export interface TableBordersSectionProps {
  readonly store: UnifiedEditorStoreApi;
  readonly table: UnifiedTableGroup;
  readonly colorMode: UnifiedColorMode;
  readonly unit?: LengthUnit;
  readonly disabled?: boolean;
  readonly onError?: (message: string) => void;
}

const UNIFORM_TABLE_STYLES: readonly UnifiedLineStyle[] = [
  "solid",
  "dash",
  "dot",
  "dash_dot",
  "dash_dot_dot",
];

function strokeDashForStyle(style: UnifiedTableBorderStyle): string | undefined {
  if (style === "dash") return "3 1.8";
  if (style === "dot") return "1.1 1.6";
  if (style === "dash_dot") return "3.2 1.4 1 1.4";
  if (style === "dash_dot_dot") return "3 1.2 1 1.2 1 1.2";
  return undefined;
}

function presetLineProps(spec: MonoTableBorderRegionSpec, fallbackWidth = 1.1) {
  if (spec.style === "none") {
    return {
      stroke: "currentColor",
      strokeOpacity: 0.18,
      strokeWidth: 0.7,
      strokeDasharray: "1.5 1.5",
    };
  }
  const strokeWidth = spec.width_mm >= 0.4 ? 2.1 : spec.width_mm >= 0.25 ? 1.45 : fallbackWidth;
  return {
    stroke: "currentColor",
    strokeWidth,
    strokeDasharray: strokeDashForStyle(spec.style),
  };
}

function BorderPresetSvg({ preset }: { readonly preset: TableBorderPreset }) {
  const outer = presetLineProps(preset.borders.outer, 1.2);
  const innerH = presetLineProps(preset.borders.inner_h);
  const innerV = presetLineProps(preset.borders.inner_v);

  return (
    <svg width={24} height={18} viewBox="0 0 24 18" aria-hidden="true" focusable="false">
      <line x1={2.5} y1={6.5} x2={21.5} y2={6.5} {...innerH} />
      <line x1={2.5} y1={11.5} x2={21.5} y2={11.5} {...innerH} />
      <line x1={9} y1={2.5} x2={9} y2={15.5} {...innerV} />
      <line x1={15} y1={2.5} x2={15} y2={15.5} {...innerV} />
      <rect x={2.5} y={2.5} width={19} height={13} fill="none" {...outer} />
    </svg>
  );
}

export function TableBordersSection({
  store,
  table,
  colorMode,
  unit = "mm",
  disabled = false,
  onError,
}: TableBordersSectionProps) {
  const showColorPicker = colorMode !== "monochrome";
  const resolved = resolveTableBorders(table as unknown as MonoTableGroup);
  const activePresetId = matchingBorderPresetId(resolved);

  const applyPreset = (preset: TableBorderPreset) => {
    const res = store.getState().applyTableBorderPreset(table.id, preset.id);
    if (!res.ok) onError?.(translateUnifiedStoreError(res.code));
  };

  const updateRegion = (
    region: MonoTableBorderRegion,
    patch: { style?: UnifiedTableBorderStyle; width_mm?: number; color?: string },
  ) => {
    const res = store.getState().updateTableBorders(table.id, region, patch);
    if (!res.ok) onError?.(translateUnifiedStoreError(res.code));
  };

  const applyUniform = (patch: {
    line_style?: UnifiedLineStyle;
    line_width_mm?: number;
    line_color?: string;
  }) => {
    const state = store.getState();
    state.beginTransaction("table-uniform-border");
    const res = state.updateTable(table.id, patch);
    if (!res.ok) {
      state.cancelTransaction();
      onError?.(translateUnifiedStoreError(res.code));
      return;
    }
    if (table.borders) {
      for (const region of ["outer", "inner_h", "inner_v"] as const) {
        const regPatch: { style?: UnifiedTableBorderStyle; width_mm?: number; color?: string } = {};
        if (patch.line_style && resolved[region].style !== "none") {
          regPatch.style = patch.line_style as UnifiedTableBorderStyle;
        }
        if (patch.line_width_mm !== undefined) regPatch.width_mm = patch.line_width_mm;
        if (patch.line_color !== undefined) regPatch.color = patch.line_color;
        if (Object.keys(regPatch).length > 0) {
          const regRes = state.updateTableBorders(table.id, region, regPatch);
          if (!regRes.ok) {
            state.cancelTransaction();
            onError?.(translateUnifiedStoreError(regRes.code));
            return;
          }
        }
      }
    }
    state.commitTransaction();
  };

  return (
    <InspectorSection title={t("inspector.table.borders")} testId="ext-table-borders-section">
      <fieldset
        className={styles.presetGrid}
        aria-label={t("inspector.table.borderPresets")}
        data-testid="ext-table-border-presets"
      >
        {TABLE_BORDER_PRESETS.map((preset) => {
          const label = t(`inspector.table.preset.${preset.id}`);
          return (
            <button
              key={preset.id}
              type="button"
              className={styles.presetBtn}
              aria-label={label}
              title={label}
              aria-pressed={activePresetId === preset.id}
              disabled={disabled}
              data-testid={`ext-table-preset-${preset.id}`}
              onClick={() => applyPreset(preset)}
            >
              <BorderPresetSvg preset={preset} />
            </button>
          );
        })}
      </fieldset>

      {TABLE_BORDER_REGIONS.map(({ id }) => {
        const spec = resolved[id];
        const isNone = spec.style === "none";
        const regionLabel = t(`inspector.table.region.${id}`);
        const regionColor = table.borders?.[id]?.color ?? table.line_color ?? MONO_BLACK;

        return (
          <div key={id} className={cs.field} data-testid={`ext-table-region-${id}`}>
            <div className={styles.borderRegionRow}>
              <span className={cs.fieldLabel}>{regionLabel}</span>
              <select
                className={cs.select}
                aria-label={`${regionLabel} ${t("inspector.table.lineStyle")}`}
                data-testid={`ext-table-border-${id}-style`}
                value={spec.style}
                disabled={disabled}
                onChange={(e) =>
                  updateRegion(id, { style: e.target.value as UnifiedTableBorderStyle })
                }
              >
                {TABLE_BORDER_STYLES.map((st) => (
                  <option key={st.id} value={st.id}>
                    {t(`inspector.table.style.${st.id}`)}
                  </option>
                ))}
              </select>
              <UnifiedLengthField
                label=""
                valueMm={spec.width_mm}
                unit={unit}
                minMm={0.05}
                maxMm={10}
                fine
                disabled={disabled || isNone}
                testId={`ext-table-border-${id}-width`}
                onCommitMm={(width_mm) => updateRegion(id, { width_mm })}
              />
            </div>

            {showColorPicker && !isNone && (
              <UnifiedColorPicker
                label={`${regionLabel}${t("inspector.ext.color")}`}
                value={regionColor}
                colorMode={colorMode}
                disabled={disabled}
                testId={`ext-table-border-${id}-color`}
                onChangeStart={() => {
                  store.getState().beginTransaction(`table-border-color-${id}`);
                }}
                onChange={(color) => updateRegion(id, { color })}
                onChangeEnd={() => {
                  store.getState().commitTransaction();
                }}
              />
            )}
          </div>
        );
      })}

      <InspectorSection
        title={t("inspector.table.uniformBorder")}
        collapsible
        defaultOpen={false}
        testId="ext-table-uniform-border"
      >
        <div className={cs.grid2}>
          <UnifiedLengthField
            label={t("inspector.table.lineWidth")}
            valueMm={table.line_width_mm}
            unit={unit}
            minMm={0.05}
            maxMm={10}
            fine
            disabled={disabled}
            testId="ext-table-uniform-width"
            onCommitMm={(line_width_mm) => applyUniform({ line_width_mm })}
          />
          <div className={cs.field}>
            <span className={cs.fieldLabel}>{t("inspector.table.lineStyle")}</span>
            <select
              className={cs.select}
              aria-label={t("inspector.table.lineStyle")}
              data-testid="ext-table-uniform-style"
              value={table.line_style === "double" ? "solid" : table.line_style}
              disabled={disabled}
              onChange={(e) => applyUniform({ line_style: e.target.value as UnifiedLineStyle })}
            >
              {UNIFORM_TABLE_STYLES.map((st) => (
                <option key={st} value={st}>
                  {t(`inspector.table.style.${st}`)}
                </option>
              ))}
            </select>
          </div>
        </div>

        {showColorPicker && (
          <UnifiedColorPicker
            label={t("inspector.table.lineColor")}
            value={table.line_color ?? MONO_BLACK}
            colorMode={colorMode}
            disabled={disabled}
            testId="ext-table-line-color"
            onChangeStart={() => {
              store.getState().beginTransaction("table-line-color");
            }}
            onChange={(line_color) => applyUniform({ line_color })}
            onChangeEnd={() => {
              store.getState().commitTransaction();
            }}
          />
        )}
      </InspectorSection>
    </InspectorSection>
  );
}
