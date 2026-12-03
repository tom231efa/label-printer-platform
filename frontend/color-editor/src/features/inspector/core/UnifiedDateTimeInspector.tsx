import { useMemo, useState } from "react";
import { t } from "../../../i18n/index.ts";
import {
  isEffectivelyLocked,
  UNIFIED_DATETIME_OFFSET_UNITS,
  UNIFIED_DATETIME_UPDATE_MODES,
  type UnifiedColorMode,
  type UnifiedDateTimeObject,
  type UnifiedDateTimeOffsetUnit,
  type UnifiedDateTimeUpdateMode,
} from "../../../model/index.ts";
import {
  DATETIME_FORMATS,
  resolveDateTimeText,
  toLocalIsoString,
} from "../../../shared-mono/editor-datetime.ts";
import { selectUnifiedDocument, useUnifiedEditorStore } from "../../../store/index.ts";
import { NumberField, ToggleSwitch } from "../../../ui/index.ts";
import { CoreIcon } from "./CoreIcons.tsx";
import styles from "./CoreInspector.module.css";
import { type CorePanelBaseProps, translateUnifiedStoreError } from "./core-inspector-types.ts";
import { InspectorSection } from "./InspectorSection.tsx";
import { ObjectDefaultsActions } from "./ObjectDefaultsActions.tsx";
import { TextStyleSection } from "./TextStyleSection.tsx";
import {
  UnifiedCommonTransformSection,
  UnifiedLockedBanner,
} from "./UnifiedCommonTransformSection.tsx";

const CUSTOM_FORMAT_SENTINEL = "__custom__";

type FormatGroupKey = "date" | "time" | "datetime";

function classifyFormatGroup(pattern: string): FormatGroupKey {
  const hasDate = /Y|M|D|d/.test(pattern);
  const hasTime = /H|h|m|s|A|a/.test(pattern);
  if (hasDate && hasTime) return "datetime";
  if (hasTime) return "time";
  return "date";
}

export interface UnifiedDateTimeInspectorProps extends CorePanelBaseProps {
  readonly object: UnifiedDateTimeObject;
  readonly colorMode: UnifiedColorMode;
}

export function UnifiedDateTimeInspector({
  store,
  object,
  colorMode,
  unit = "mm",
  dataFields = [],
  previewRow = {},
  customFonts = [],
  fontActions,
  referenceNow,
  onFitToPrintArea,
  onSaveObjectAsDefault,
  onResetObjectDefaults,
  onError,
}: UnifiedDateTimeInspectorProps) {
  const doc = useUnifiedEditorStore(selectUnifiedDocument, store);
  const locked = isEffectivelyLocked(doc, object);
  const contentDisabled = Boolean(object.edit_locked);
  const now = referenceNow ?? new Date();
  const [formatDraft, setFormatDraft] = useState<{
    readonly id: string;
    readonly text: string;
  } | null>(null);
  const formatInputValue =
    formatDraft && formatDraft.id === object.id ? formatDraft.text : object.dt_format;

  const resolved = useMemo(() => {
    const payload = {
      dt_format: object.dt_format,
      dt_update_mode: object.dt_update_mode,
      dt_fixed_value: object.dt_fixed_value,
      dt_offset: object.dt_offset,
      dt_offset_field: object.dt_offset_field,
      dt_offset_field_unit: object.dt_offset_field_unit,
      dt_offset_field_sign: object.dt_offset_field_sign,
      dt_half_width: object.dt_half_width,
    };
    return resolveDateTimeText(payload, { now, row: previewRow, strict: false });
  }, [object, now, previewRow]);

  const groupedFormats = useMemo(() => {
    const groups: Record<FormatGroupKey, Array<{ id: string; label: string; pattern: string }>> = {
      date: [],
      time: [],
      datetime: [],
    };
    for (const item of DATETIME_FORMATS) {
      groups[classifyFormatGroup(item.pattern)].push({
        id: item.id,
        label: item.label,
        pattern: item.pattern,
      });
    }
    return groups;
  }, []);

  const matchedPreset = DATETIME_FORMATS.some((item) => item.pattern === object.dt_format);
  const hasOffset =
    UNIFIED_DATETIME_OFFSET_UNITS.some((u) => object.dt_offset[u] !== 0) ||
    Boolean(object.dt_offset_field);
  const fixedDisplay = (object.dt_fixed_value || toLocalIsoString(now)).slice(0, 19);

  const patch = (next: Record<string, unknown>, allowLocked = false) => {
    const res = store
      .getState()
      .updateObject(object.id, next, allowLocked ? { allowLocked } : undefined);
    if (!res.ok) onError?.(translateUnifiedStoreError(res.code));
  };

  const handleUpdateModeChange = (mode: UnifiedDateTimeUpdateMode) => {
    patch({
      dt_update_mode: mode,
      ...(mode !== "at_print" && !object.dt_fixed_value
        ? { dt_fixed_value: toLocalIsoString(now) }
        : {}),
    });
  };

  const handleFixedValueChange = (raw: string) => {
    if (!raw) return;
    const normalized = raw.length === 16 ? `${raw}:00` : raw;
    patch({ dt_fixed_value: normalized }, true);
  };

  const handleOffsetUnitChange = (offsetUnit: UnifiedDateTimeOffsetUnit, value: number) => {
    const intVal = Math.max(-9999, Math.min(9999, Math.trunc(value)));
    patch({
      dt_offset: {
        ...object.dt_offset,
        [offsetUnit]: intVal,
      },
    });
  };

  const availableFields =
    object.dt_offset_field && !dataFields.includes(object.dt_offset_field)
      ? [...dataFields, object.dt_offset_field]
      : dataFields;

  return (
    <div
      className={styles.panel}
      data-testid="unified-inspector-datetime"
      data-color-mode={colorMode}
    >
      <div className={styles.header}>
        <h3 className={styles.title}>{t("uInsp.dt.title")}</h3>
        <ObjectDefaultsActions
          object={object}
          onSaveObjectAsDefault={onSaveObjectAsDefault}
          onResetObjectDefaults={onResetObjectDefaults}
        />
      </div>

      <UnifiedLockedBanner store={store} object={object} onError={onError} />

      <InspectorSection title={t("uInsp.dt.formatSection")} first testId="unified-dt-format-sec">
        <div
          className={
            resolved.warning ? `${styles.previewBox} ${styles.previewBoxWarn}` : styles.previewBox
          }
          data-testid="unified-dt-preview"
        >
          <span>{resolved.text}</span>
          {resolved.warning && <span className={styles.previewWarnText}>{resolved.warning}</span>}
        </div>

        <div>
          <label className={styles.fieldLabel} htmlFor={`u-dt-preset-${object.id}`}>
            {t("uInsp.dt.formatPreset")}
          </label>
          <select
            id={`u-dt-preset-${object.id}`}
            className={styles.select}
            data-testid="unified-dt-preset"
            value={matchedPreset ? object.dt_format : CUSTOM_FORMAT_SENTINEL}
            disabled={contentDisabled}
            onChange={(e) => {
              if (e.target.value !== CUSTOM_FORMAT_SENTINEL) {
                setFormatDraft(null);
                patch({ dt_format: e.target.value }, true);
              }
            }}
          >
            {(["date", "time", "datetime"] as const).map((grp) => (
              <optgroup key={grp} label={t(`uInsp.dt.group.${grp}`)}>
                {groupedFormats[grp].map((item) => (
                  <option key={item.id} value={item.pattern}>
                    {item.label}
                  </option>
                ))}
              </optgroup>
            ))}
            <option value={CUSTOM_FORMAT_SENTINEL}>{t("uInsp.dt.formatCustom")}</option>
          </select>
        </div>

        <div>
          <label className={styles.fieldLabel} htmlFor={`u-dt-format-${object.id}`}>
            {t("uInsp.dt.formatString")}
          </label>
          <input
            id={`u-dt-format-${object.id}`}
            type="text"
            className={styles.input}
            maxLength={120}
            data-testid="unified-dt-format"
            value={formatInputValue}
            disabled={contentDisabled}
            onChange={(e) => {
              const nextVal = e.target.value;
              setFormatDraft({ id: object.id, text: nextVal });
              if (nextVal.trim().length > 0) {
                patch({ dt_format: nextVal }, true);
              }
            }}
            onBlur={() => {
              setFormatDraft(null);
            }}
            onKeyDown={(e) => {
              if (e.key === "Enter") {
                e.currentTarget.blur();
              } else if (e.key === "Escape") {
                setFormatDraft(null);
                e.currentTarget.blur();
              }
            }}
          />
        </div>

        <div>
          <label className={styles.fieldLabel} htmlFor={`u-dt-mode-${object.id}`}>
            {t("uInsp.dt.updateMode")}
          </label>
          <select
            id={`u-dt-mode-${object.id}`}
            className={styles.select}
            data-testid="unified-dt-update-mode"
            value={object.dt_update_mode}
            disabled={locked}
            onChange={(e) => handleUpdateModeChange(e.target.value as UnifiedDateTimeUpdateMode)}
          >
            {UNIFIED_DATETIME_UPDATE_MODES.map((mode) => (
              <option key={mode} value={mode}>
                {t(`uInsp.dt.update.${mode}`)}
              </option>
            ))}
          </select>
        </div>

        {object.dt_update_mode !== "at_print" && (
          <>
            <div>
              <label className={styles.fieldLabel} htmlFor={`u-dt-fixed-${object.id}`}>
                {t("uInsp.dt.fixedValue")}
              </label>
              <input
                id={`u-dt-fixed-${object.id}`}
                type="datetime-local"
                step={1}
                className={styles.input}
                data-testid="unified-dt-fixed-value"
                value={fixedDisplay}
                disabled={contentDisabled}
                onChange={(e) => handleFixedValueChange(e.target.value)}
              />
            </div>
            <div className={styles.btnRow}>
              <button
                type="button"
                className={styles.actionBtn}
                disabled={contentDisabled}
                data-testid="unified-dt-set-now"
                onClick={() =>
                  patch({ dt_fixed_value: toLocalIsoString(referenceNow ?? new Date()) }, true)
                }
              >
                <CoreIcon name="clock" size={14} />
                <span>{t("uInsp.dt.setNow")}</span>
              </button>
            </div>
          </>
        )}

        <ToggleSwitch
          label={t("uInsp.dt.halfWidth")}
          checked={object.dt_half_width}
          disabled={locked}
          testId="unified-dt-half-width"
          onChange={(dt_half_width) => patch({ dt_half_width })}
        />
      </InspectorSection>

      {/* Calendar & data-field offsets */}
      <InspectorSection
        title={t("uInsp.dt.offsetSection")}
        collapsible
        defaultOpen={hasOffset}
        testId="unified-dt-offset-sec"
      >
        <div className={styles.grid3}>
          {UNIFIED_DATETIME_OFFSET_UNITS.map((u) => (
            <NumberField
              key={u}
              label={t(`uInsp.dt.unit.${u}`)}
              value={object.dt_offset[u]}
              min={-9999}
              max={9999}
              step={1}
              decimals={0}
              disabled={locked}
              testId={`unified-dt-offset-${u}`}
              onCommit={(v) => handleOffsetUnitChange(u, v)}
            />
          ))}
        </div>

        <div>
          <label className={styles.fieldLabel} htmlFor={`u-dt-offset-field-${object.id}`}>
            {t("uInsp.dt.offsetField")}
          </label>
          <select
            id={`u-dt-offset-field-${object.id}`}
            className={styles.select}
            data-testid="unified-dt-offset-field"
            value={object.dt_offset_field}
            disabled={locked}
            onChange={(e) => patch({ dt_offset_field: e.target.value })}
          >
            <option value="">{t("uInsp.dt.offsetFieldNone")}</option>
            {availableFields.map((field) => (
              <option key={field} value={field}>
                {field}
              </option>
            ))}
          </select>
        </div>

        {object.dt_offset_field && (
          <div className={styles.grid2}>
            <div>
              <label className={styles.fieldLabel} htmlFor={`u-dt-offset-sign-${object.id}`}>
                {t("uInsp.dt.offsetSign")}
              </label>
              <select
                id={`u-dt-offset-sign-${object.id}`}
                className={styles.select}
                data-testid="unified-dt-offset-sign"
                value={String(object.dt_offset_field_sign)}
                disabled={locked}
                onChange={(e) =>
                  patch({ dt_offset_field_sign: Number(e.target.value) === -1 ? -1 : 1 })
                }
              >
                <option value="1">{t("uInsp.dt.offsetSign.plus")}</option>
                <option value="-1">{t("uInsp.dt.offsetSign.minus")}</option>
              </select>
            </div>
            <div>
              <label className={styles.fieldLabel} htmlFor={`u-dt-offset-unit-${object.id}`}>
                {t("uInsp.dt.offsetUnit")}
              </label>
              <select
                id={`u-dt-offset-unit-${object.id}`}
                className={styles.select}
                data-testid="unified-dt-offset-unit"
                value={object.dt_offset_field_unit}
                disabled={locked}
                onChange={(e) =>
                  patch({ dt_offset_field_unit: e.target.value as UnifiedDateTimeOffsetUnit })
                }
              >
                {UNIFIED_DATETIME_OFFSET_UNITS.map((u) => (
                  <option key={u} value={u}>
                    {t(`uInsp.dt.unit.${u}`)}
                  </option>
                ))}
              </select>
            </div>
          </div>
        )}
      </InspectorSection>

      <TextStyleSection
        store={store}
        object={object}
        colorMode={colorMode}
        locked={locked}
        unit={unit}
        includeArc={false}
        showThousandSep={false}
        customFonts={customFonts}
        fontActions={fontActions}
        onError={onError}
      />

      <UnifiedCommonTransformSection
        store={store}
        object={object}
        colorMode={colorMode}
        unit={unit}
        referenceNow={referenceNow}
        previewRow={previewRow}
        onFitToPrintArea={onFitToPrintArea}
        onError={onError}
      />
    </div>
  );
}
