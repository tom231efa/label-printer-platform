import { useEffect, useMemo, useState } from "react";
import { t } from "../../i18n/index.ts";
import {
  UNIFIED_DATETIME_OFFSET_UNITS,
  type UnifiedDateTimeFields,
  type UnifiedDateTimeOffsetUnit,
  type UnifiedDateTimeUpdateMode,
} from "../../model/index.ts";
import {
  DATETIME_FORMATS,
  DATETIME_OFFSET_UNITS,
  datetimeUpdateModesForAdapter,
  defaultDateTimeOffset,
  resolveDateTimeText,
  toLocalIsoString,
  validateDateTimeObject,
} from "../../shared-mono/editor-datetime.ts";
import type { MonoDateTimeField } from "../../shared-mono/index.ts";
import { NoticeBanner, ToggleSwitch } from "../../ui/index.ts";
import styles from "./SequenceDialog.module.css";
import { SequenceIcon } from "./SequenceIcons.tsx";
import { SequenceIntInput } from "./SequenceIntInput.tsx";
import type { DateTimeTargetOption } from "./sequence-types.ts";

const CUSTOM_FORMAT_SENTINEL = "__custom__";

type FormatGroupKey = "date" | "time" | "datetime";

function classifyFormatGroup(pattern: string): FormatGroupKey {
  const hasDate = /Y|M|D|d/.test(pattern);
  const hasTime = /H|h|m|s|A|a/.test(pattern);
  if (hasDate && hasTime) return "datetime";
  if (hasTime) return "time";
  return "date";
}

function toMonoDateTimePayload(fields: UnifiedDateTimeFields): MonoDateTimeField {
  return {
    dt_format: fields.dt_format,
    dt_update_mode: fields.dt_update_mode,
    dt_fixed_value: fields.dt_fixed_value,
    dt_offset: fields.dt_offset,
    dt_offset_field: fields.dt_offset_field,
    dt_offset_field_unit: fields.dt_offset_field_unit,
    dt_offset_field_sign: fields.dt_offset_field_sign,
    dt_half_width: fields.dt_half_width,
  };
}

export interface DateOffsetDraftState {
  readonly ok: boolean;
  readonly target: DateTimeTargetOption;
  readonly fields: UnifiedDateTimeFields;
  readonly error: string | null;
}

export interface DateOffsetTabProps {
  readonly targets: readonly DateTimeTargetOption[];
  readonly selectedTargetId: string | null;
  readonly onSelectTargetId: (id: string) => void;
  readonly existingFields: readonly string[];
  readonly previewRow: Readonly<Record<string, string>>;
  readonly adapter?: string;
  readonly referenceNow?: Date;
  readonly onInsertDateTime: () => void;
  readonly onDraftStateChange: (state: DateOffsetDraftState | null) => void;
}

export function DateOffsetTab({
  targets,
  selectedTargetId,
  onSelectTargetId,
  existingFields,
  previewRow,
  adapter = "",
  referenceNow,
  onInsertDateTime,
  onDraftStateChange,
}: DateOffsetTabProps) {
  const target = useMemo(
    () => targets.find((item) => item.id === selectedTargetId) ?? targets[0] ?? null,
    [targets, selectedTargetId],
  );
  const [draft, setDraft] = useState<UnifiedDateTimeFields | null>(() => target?.fields ?? null);
  const now = useMemo(() => referenceNow ?? new Date(), [referenceNow]);

  const targetId = target?.id ?? null;
  const targetFieldsJson = target ? JSON.stringify(target.fields) : "";

  useEffect(() => {
    if (!targetId || !targetFieldsJson) {
      setDraft(null);
      return;
    }
    const parsed = JSON.parse(targetFieldsJson) as UnifiedDateTimeFields;
    setDraft({ ...parsed, dt_offset: { ...parsed.dt_offset } });
  }, [targetId, targetFieldsJson]);

  const updateModes = useMemo(() => datetimeUpdateModesForAdapter(adapter), [adapter]);

  const groupedFormats = useMemo(() => {
    const groups: Record<FormatGroupKey, Array<{ id: string; label: string; pattern: string }>> = {
      date: [],
      time: [],
      datetime: [],
    };
    for (const item of DATETIME_FORMATS) {
      groups[classifyFormatGroup(item.pattern)].push(item);
    }
    return groups;
  }, []);

  const validationError = useMemo(() => {
    if (!draft) return null;
    try {
      validateDateTimeObject(toMonoDateTimePayload(draft));
      return null;
    } catch (err: unknown) {
      return err instanceof Error ? err.message : String(err);
    }
  }, [draft]);

  const resolved = useMemo(() => {
    if (!draft) return null;
    const rowStrings: Record<string, string> = {};
    for (const [k, v] of Object.entries(previewRow)) {
      if (v !== undefined && v !== null) rowStrings[k] = String(v);
    }
    return resolveDateTimeText(toMonoDateTimePayload(draft), {
      now,
      row: rowStrings,
      strict: false,
    });
  }, [draft, now, previewRow]);

  const blocked = Boolean(target && (target.locked || target.editLocked));

  useEffect(() => {
    if (!target || !draft || blocked) {
      onDraftStateChange(null);
      return;
    }
    onDraftStateChange({
      ok: validationError === null,
      target,
      fields: draft,
      error: validationError,
    });
  }, [target, draft, blocked, validationError, onDraftStateChange]);

  if (!target || !draft) {
    return (
      <div className={styles.emptyState} data-testid="dt-offset-empty">
        <button
          type="button"
          className={`${styles.btn} ${styles.primaryBtn}`}
          data-testid="dt-offset-insert"
          onClick={onInsertDateTime}
        >
          <SequenceIcon name="add" size={14} />
          <span>{t("uSeq.dtInsert")}</span>
        </button>
      </div>
    );
  }

  const matchedPreset = DATETIME_FORMATS.some((item) => item.pattern === draft.dt_format);
  const fixedDisplay = (draft.dt_fixed_value || toLocalIsoString(now)).slice(0, 19);
  const hasCalendarOffset = UNIFIED_DATETIME_OFFSET_UNITS.some((u) => draft.dt_offset[u] !== 0);
  const availableFields =
    draft.dt_offset_field && !existingFields.includes(draft.dt_offset_field)
      ? [...existingFields, draft.dt_offset_field]
      : existingFields;

  const patch = (next: Partial<UnifiedDateTimeFields>) => {
    setDraft((prev) => (prev ? { ...prev, ...next } : prev));
  };

  return (
    <>
      <div className={styles.section}>
        <div className={styles.grid2}>
          <label className={styles.field}>
            <span className={styles.fieldLabel}>{t("uSeq.dtTarget")}</span>
            <select
              className={styles.select}
              data-testid="dt-offset-target"
              value={target.id}
              onChange={(e) => onSelectTargetId(e.target.value)}
            >
              {targets.map((item) => (
                <option key={item.id} value={item.id}>
                  {item.label}
                </option>
              ))}
            </select>
          </label>

          <label className={styles.field}>
            <span className={styles.fieldLabel}>{t("uSeq.dtUpdateMode")}</span>
            <select
              className={styles.select}
              disabled={blocked}
              data-testid="dt-offset-update-mode"
              value={draft.dt_update_mode}
              onChange={(e) => {
                const mode = e.target.value as UnifiedDateTimeUpdateMode;
                patch({
                  dt_update_mode: mode,
                  ...(mode !== "at_print" && !draft.dt_fixed_value
                    ? { dt_fixed_value: toLocalIsoString(now) }
                    : {}),
                });
              }}
            >
              {updateModes.map((item) => (
                <option key={item.id} value={item.id}>
                  {item.label}
                </option>
              ))}
            </select>
          </label>
        </div>

        {blocked && (
          <div className={styles.warnBanner} data-testid="dt-offset-locked-banner">
            {t("uSeq.dtLocked")}
          </div>
        )}

        {draft.dt_update_mode !== "at_print" && (
          <div className={styles.inlineRow}>
            <label className={styles.field} style={{ flex: "1 1 220px" }}>
              <span className={styles.fieldLabel}>{t("uSeq.dtFixedValue")}</span>
              <input
                type="datetime-local"
                step={1}
                className={styles.input}
                disabled={blocked}
                data-testid="dt-offset-fixed-value"
                value={fixedDisplay}
                onChange={(e) => {
                  const raw = e.target.value;
                  if (!raw) return;
                  patch({ dt_fixed_value: raw.length === 16 ? `${raw}:00` : raw });
                }}
              />
            </label>
            <button
              type="button"
              className={`${styles.btn} ${styles.compactBtn}`}
              disabled={blocked}
              data-testid="dt-offset-set-now"
              onClick={() =>
                patch({ dt_fixed_value: toLocalIsoString(referenceNow ?? new Date()) })
              }
            >
              <SequenceIcon name="clock" size={13} />
              <span>{t("uSeq.dtSetNow")}</span>
            </button>
          </div>
        )}

        <div className={styles.grid2}>
          <label className={styles.field}>
            <span className={styles.fieldLabel}>{t("uSeq.dtFormat")}</span>
            <select
              className={styles.select}
              disabled={blocked}
              data-testid="dt-offset-preset"
              value={matchedPreset ? draft.dt_format : CUSTOM_FORMAT_SENTINEL}
              onChange={(e) => {
                if (e.target.value !== CUSTOM_FORMAT_SENTINEL) {
                  patch({ dt_format: e.target.value });
                }
              }}
            >
              {(["date", "time", "datetime"] as const).map((grp) => (
                <optgroup key={grp} label={t(`uSeq.dtGroup.${grp}`)}>
                  {groupedFormats[grp].map((item) => (
                    <option key={item.id} value={item.pattern}>
                      {item.label}
                    </option>
                  ))}
                </optgroup>
              ))}
              <option value={CUSTOM_FORMAT_SENTINEL}>{t("uSeq.dtFormatCustom")}</option>
            </select>
          </label>

          <label className={styles.field}>
            <span className={styles.fieldLabel}>{t("uSeq.dtFormatString")}</span>
            <input
              type="text"
              className={`${styles.input} ${styles.monoInput}`}
              maxLength={120}
              disabled={blocked}
              data-testid="dt-offset-format"
              value={draft.dt_format}
              onChange={(e) => patch({ dt_format: e.target.value })}
            />
          </label>
        </div>

        <ToggleSwitch
          label={t("uSeq.dtHalfWidth")}
          checked={draft.dt_half_width}
          disabled={blocked}
          testId="dt-offset-half-width"
          onChange={(dt_half_width) => patch({ dt_half_width })}
        />
      </div>

      <div className={styles.section}>
        <div className={styles.sectionHead}>
          <span className={styles.sectionTitle}>{t("uSeq.dtCalendarOffset")}</span>
          {hasCalendarOffset && (
            <button
              type="button"
              className={`${styles.btn} ${styles.compactBtn}`}
              disabled={blocked}
              data-testid="dt-offset-reset"
              onClick={() => patch({ dt_offset: defaultDateTimeOffset() })}
            >
              <SequenceIcon name="reset" size={13} />
              <span>{t("uSeq.dtResetOffset")}</span>
            </button>
          )}
        </div>

        <div className={styles.grid3}>
          {DATETIME_OFFSET_UNITS.map((unitItem) => {
            const u = unitItem.id as UnifiedDateTimeOffsetUnit;
            return (
              <SequenceIntInput
                key={u}
                label={unitItem.label}
                value={draft.dt_offset[u]}
                min={-9999}
                max={9999}
                disabled={blocked}
                testId={`dt-offset-unit-${u}`}
                onChange={(val) =>
                  patch({
                    dt_offset: {
                      ...draft.dt_offset,
                      [u]: val,
                    },
                  })
                }
              />
            );
          })}
        </div>

        <div className={draft.dt_offset_field ? styles.grid3 : styles.field}>
          <label className={styles.field}>
            <span className={styles.fieldLabel}>{t("uSeq.dtFieldOffset")}</span>
            <select
              className={styles.select}
              disabled={blocked}
              data-testid="dt-offset-field"
              value={draft.dt_offset_field}
              onChange={(e) => patch({ dt_offset_field: e.target.value })}
            >
              <option value="">{t("uSeq.dtFieldNone")}</option>
              {availableFields.map((field) => (
                <option key={field} value={field}>
                  {field}
                </option>
              ))}
            </select>
          </label>

          {draft.dt_offset_field && (
            <>
              <label className={styles.field}>
                <span className={styles.fieldLabel}>{t("uSeq.dtFieldSign")}</span>
                <select
                  className={styles.select}
                  disabled={blocked}
                  data-testid="dt-offset-field-sign"
                  value={String(draft.dt_offset_field_sign)}
                  onChange={(e) =>
                    patch({ dt_offset_field_sign: Number(e.target.value) === -1 ? -1 : 1 })
                  }
                >
                  <option value="1">{t("uSeq.dtFieldPlus")}</option>
                  <option value="-1">{t("uSeq.dtFieldMinus")}</option>
                </select>
              </label>

              <label className={styles.field}>
                <span className={styles.fieldLabel}>{t("uSeq.dtFieldUnit")}</span>
                <select
                  className={styles.select}
                  disabled={blocked}
                  data-testid="dt-offset-field-unit"
                  value={draft.dt_offset_field_unit}
                  onChange={(e) =>
                    patch({ dt_offset_field_unit: e.target.value as UnifiedDateTimeOffsetUnit })
                  }
                >
                  {DATETIME_OFFSET_UNITS.map((unitItem) => (
                    <option key={unitItem.id} value={unitItem.id}>
                      {unitItem.label}
                    </option>
                  ))}
                </select>
              </label>
            </>
          )}
        </div>
      </div>

      <div className={styles.previewBox} data-testid="dt-offset-preview-box">
        <span className={styles.sectionTitle}>{t("uSeq.previewTitle")}</span>
        {resolved && (
          <div className={styles.previewLarge} data-testid="dt-offset-preview-value">
            {resolved.text}
          </div>
        )}
        {resolved?.warning && (
          <div className={styles.warnBanner} data-testid="dt-offset-preview-warn">
            {resolved.warning}
          </div>
        )}
        {validationError && (
          <NoticeBanner compact tone="error" message={validationError} testId="dt-offset-error" />
        )}
      </div>
    </>
  );
}
