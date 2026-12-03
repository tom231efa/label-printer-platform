import { useEffect, useState } from "react";
import { t } from "../../i18n/index.ts";
import {
  DATETIME_FORMATS,
  datetimeUpdateModesForAdapter,
} from "../../shared-mono/editor-datetime.ts";
import {
  formatLength,
  type LengthUnit,
  mmToUnit,
  unitDecimals,
  unitInputStep,
  unitSuffix,
  unitToMm,
} from "../../shared-mono/editor-page.ts";
import { FILL_PATTERNS, LINE_ENDPOINTS, LINE_STYLES } from "../../shared-mono/editor-shapes.ts";
import {
  textBoxModesForAdapter,
  textEffectsForAdapter,
} from "../../shared-mono/editor-text-layout.ts";
import { ToggleSwitch } from "../../ui/index.ts";
import styles from "./InsertToolsModal.module.css";
import type {
  UserDateTimeDefaults,
  UserDefaultsBundle,
  UserShapeDefaults,
  UserTextDefaults,
} from "./user-defaults.ts";

export interface UserDefaultsFontOption {
  readonly family: string;
  readonly label?: string;
}

const CUSTOM_DT_PRESET = "__custom__";

const ALIGN_OPTIONS: readonly { readonly value: string; readonly labelKey: string }[] = [
  { value: "left", labelKey: "uInsertTools.defaults.alignLeft" },
  { value: "center", labelKey: "uInsertTools.defaults.alignCenter" },
  { value: "right", labelKey: "uInsertTools.defaults.alignRight" },
  { value: "justify", labelKey: "uInsertTools.defaults.alignJustify" },
];

function formatLenInput(mm: number, unit: LengthUnit): string {
  const val = mmToUnit(mm, unit);
  const decimals = unitDecimals(unit);
  return Number.isFinite(val) ? String(Number(val.toFixed(decimals))) : "";
}

function NumericField({
  id,
  value,
  min,
  max,
  step,
  suffix,
  testId,
  onCommit,
}: {
  readonly id: string;
  readonly value: string;
  readonly min: string | number;
  readonly max: string | number;
  readonly step: number;
  readonly suffix?: string;
  readonly testId: string;
  readonly onCommit: (num: number) => void;
}) {
  const [text, setText] = useState(value);
  useEffect(() => {
    setText(value);
  }, [value]);

  const inputEl = (
    <input
      id={id}
      type="number"
      className={styles.input}
      min={min}
      max={max}
      step={step}
      value={text}
      data-testid={testId}
      onChange={(e) => {
        const raw = e.target.value;
        setText(raw);
        if (raw.trim() === "") return;
        const parsed = Number(raw);
        if (Number.isFinite(parsed)) onCommit(parsed);
      }}
      onBlur={() => setText(value)}
    />
  );

  if (!suffix) return inputEl;
  return (
    <div className={styles.unitInputWrap}>
      {inputEl}
      <span className={styles.unitTag}>{suffix}</span>
    </div>
  );
}

export interface UserDefaultsPanelsProps {
  readonly uid: string;
  readonly activeTab: "text" | "shape" | "datetime";
  readonly draft: UserDefaultsBundle;
  readonly unit: LengthUnit;
  readonly adapter: string;
  readonly fontOptions: readonly UserDefaultsFontOption[];
  readonly onPatchText: <K extends keyof UserTextDefaults>(
    key: K,
    value: UserTextDefaults[K],
  ) => void;
  readonly onPatchShape: <K extends keyof UserShapeDefaults>(
    key: K,
    value: UserShapeDefaults[K],
  ) => void;
  readonly onPatchDateTime: <K extends keyof UserDateTimeDefaults>(
    key: K,
    value: UserDateTimeDefaults[K],
  ) => void;
}

export function UserDefaultsPanels({
  uid,
  activeTab,
  draft,
  unit,
  adapter,
  fontOptions,
  onPatchText,
  onPatchShape,
  onPatchDateTime,
}: UserDefaultsPanelsProps) {
  const suf = unitSuffix(unit);
  const lenStep = unitInputStep(unit);
  const fineStep = unitInputStep(unit, true);

  if (activeTab === "text") {
    const textBoxModes = textBoxModesForAdapter(adapter);
    const textEffects = textEffectsForAdapter(adapter);
    return (
      <div className={styles.formGrid} data-testid="user-defaults-panel-text">
        <div className={styles.field}>
          <label className={styles.fieldLabel} htmlFor={`${uid}-text-font`}>
            {t("uInsertTools.defaults.fontFamily")}
          </label>
          <select
            id={`${uid}-text-font`}
            className={styles.select}
            value={draft.text.font_family}
            data-testid="user-defaults-text-font-family"
            onChange={(e) => onPatchText("font_family", e.target.value)}
          >
            {fontOptions.map((opt) => (
              <option key={opt.family} value={opt.family}>
                {opt.label ?? opt.family}
              </option>
            ))}
          </select>
        </div>

        <div className={styles.field}>
          <label className={styles.fieldLabel} htmlFor={`${uid}-text-size`}>
            {t("uInsertTools.defaults.fontSize")}
          </label>
          <NumericField
            id={`${uid}-text-size`}
            value={formatLenInput(draft.text.font_size_mm, unit)}
            min={formatLength(0.5, unit)}
            max={formatLength(200, unit)}
            step={lenStep}
            suffix={suf}
            testId="user-defaults-text-font-size"
            onCommit={(val) => {
              if (val > 0) {
                onPatchText("font_size_mm", Math.max(0.5, Math.min(200, unitToMm(val, unit))));
              }
            }}
          />
        </div>

        <div className={styles.field}>
          <label className={styles.fieldLabel} htmlFor={`${uid}-text-align`}>
            {t("uInsertTools.defaults.align")}
          </label>
          <select
            id={`${uid}-text-align`}
            className={styles.select}
            value={draft.text.align}
            data-testid="user-defaults-text-align"
            onChange={(e) => onPatchText("align", e.target.value)}
          >
            {ALIGN_OPTIONS.map((opt) => (
              <option key={opt.value} value={opt.value}>
                {t(opt.labelKey)}
              </option>
            ))}
          </select>
        </div>

        <div className={styles.field}>
          <label className={styles.fieldLabel} htmlFor={`${uid}-text-lh`}>
            {t("uInsertTools.defaults.lineHeight")}
          </label>
          <NumericField
            id={`${uid}-text-lh`}
            value={String(draft.text.line_height)}
            min={0.5}
            max={4}
            step={0.1}
            testId="user-defaults-text-line-height"
            onCommit={(val) => {
              if (val >= 0.5 && val <= 4) onPatchText("line_height", val);
            }}
          />
        </div>

        <div className={styles.field}>
          <label className={styles.fieldLabel} htmlFor={`${uid}-text-mode`}>
            {t("uInsertTools.defaults.textBoxMode")}
          </label>
          <select
            id={`${uid}-text-mode`}
            className={styles.select}
            value={draft.text.text_box_mode}
            data-testid="user-defaults-text-box-mode"
            onChange={(e) => onPatchText("text_box_mode", e.target.value)}
          >
            {textBoxModes.map((mode) => (
              <option key={mode.id} value={mode.id}>
                {mode.label}
              </option>
            ))}
          </select>
        </div>

        <div className={styles.field}>
          <label className={styles.fieldLabel} htmlFor={`${uid}-text-effect`}>
            {t("uInsertTools.defaults.textEffect")}
          </label>
          <select
            id={`${uid}-text-effect`}
            className={styles.select}
            value={draft.text.text_effect}
            data-testid="user-defaults-text-effect"
            onChange={(e) => onPatchText("text_effect", e.target.value)}
          >
            {textEffects.map((eff) => (
              <option key={eff.id} value={eff.id}>
                {eff.label}
              </option>
            ))}
          </select>
        </div>

        <div className={`${styles.switchList} ${styles.fieldFull}`}>
          <ToggleSwitch
            label={t("uInsertTools.defaults.bold")}
            checked={draft.text.bold}
            testId="user-defaults-text-bold"
            onChange={(checked) => onPatchText("bold", checked)}
          />
          <ToggleSwitch
            label={t("uInsertTools.defaults.italic")}
            checked={draft.text.italic}
            testId="user-defaults-text-italic"
            onChange={(checked) => onPatchText("italic", checked)}
          />
        </div>
      </div>
    );
  }

  if (activeTab === "shape") {
    return (
      <div className={styles.formGrid} data-testid="user-defaults-panel-shape">
        <div className={styles.field}>
          <label className={styles.fieldLabel} htmlFor={`${uid}-shape-stroke`}>
            {t("uInsertTools.defaults.strokeWidth")}
          </label>
          <NumericField
            id={`${uid}-shape-stroke`}
            value={formatLenInput(draft.shape.stroke_mm, unit)}
            min={formatLength(0.05, unit)}
            max={formatLength(10, unit)}
            step={fineStep}
            suffix={suf}
            testId="user-defaults-shape-stroke-width"
            onCommit={(val) => {
              if (val >= 0) {
                onPatchShape("stroke_mm", Math.max(0.05, Math.min(10, unitToMm(val, unit))));
              }
            }}
          />
        </div>

        <div className={styles.field}>
          <label className={styles.fieldLabel} htmlFor={`${uid}-shape-style`}>
            {t("uInsertTools.defaults.lineStyle")}
          </label>
          <select
            id={`${uid}-shape-style`}
            className={styles.select}
            value={draft.shape.line_style}
            data-testid="user-defaults-shape-line-style"
            onChange={(e) => onPatchShape("line_style", e.target.value)}
          >
            {LINE_STYLES.map((item) => (
              <option key={item.id} value={item.id}>
                {item.label}
              </option>
            ))}
          </select>
        </div>

        <div className={styles.field}>
          <label className={styles.fieldLabel} htmlFor={`${uid}-shape-fill`}>
            {t("uInsertTools.defaults.fillPattern")}
          </label>
          <select
            id={`${uid}-shape-fill`}
            className={styles.select}
            value={draft.shape.fill_pattern}
            data-testid="user-defaults-shape-fill-pattern"
            onChange={(e) => {
              const pat = e.target.value;
              onPatchShape("fill_pattern", pat);
              onPatchShape("fill", pat === "solid" ? "#000000" : "none");
            }}
          >
            {FILL_PATTERNS.map((item) => (
              <option key={item.id} value={item.id}>
                {item.label}
              </option>
            ))}
          </select>
        </div>

        <div className={styles.field}>
          <label className={styles.fieldLabel} htmlFor={`${uid}-shape-radius`}>
            {t("uInsertTools.defaults.cornerRadius")}
          </label>
          <NumericField
            id={`${uid}-shape-radius`}
            value={formatLenInput(draft.shape.radius_mm, unit)}
            min={0}
            max={formatLength(200, unit)}
            step={lenStep}
            suffix={suf}
            testId="user-defaults-shape-radius"
            onCommit={(val) => {
              if (val >= 0) {
                onPatchShape("radius_mm", Math.max(0, Math.min(200, unitToMm(val, unit))));
              }
            }}
          />
        </div>

        <div className={styles.field}>
          <label className={styles.fieldLabel} htmlFor={`${uid}-shape-start-cap`}>
            {t("uInsertTools.defaults.startCap")}
          </label>
          <select
            id={`${uid}-shape-start-cap`}
            className={styles.select}
            value={draft.shape.line_start_cap}
            data-testid="user-defaults-shape-start-cap"
            onChange={(e) => onPatchShape("line_start_cap", e.target.value)}
          >
            {LINE_ENDPOINTS.map((item) => (
              <option key={item.id} value={item.id}>
                {item.label}
              </option>
            ))}
          </select>
        </div>

        <div className={styles.field}>
          <label className={styles.fieldLabel} htmlFor={`${uid}-shape-end-cap`}>
            {t("uInsertTools.defaults.endCap")}
          </label>
          <select
            id={`${uid}-shape-end-cap`}
            className={styles.select}
            value={draft.shape.line_end_cap}
            data-testid="user-defaults-shape-end-cap"
            onChange={(e) => onPatchShape("line_end_cap", e.target.value)}
          >
            {LINE_ENDPOINTS.map((item) => (
              <option key={item.id} value={item.id}>
                {item.label}
              </option>
            ))}
          </select>
        </div>
      </div>
    );
  }

  const dtUpdateModes = datetimeUpdateModesForAdapter(adapter);
  const isPresetDateTime = DATETIME_FORMATS.some(
    (item) => item.pattern === draft.datetime.dt_format,
  );

  return (
    <div className={styles.formGrid} data-testid="user-defaults-panel-datetime">
      <div className={styles.field}>
        <label className={styles.fieldLabel} htmlFor={`${uid}-dt-font`}>
          {t("uInsertTools.defaults.fontFamily")}
        </label>
        <select
          id={`${uid}-dt-font`}
          className={styles.select}
          value={draft.datetime.font_family}
          data-testid="user-defaults-datetime-font-family"
          onChange={(e) => onPatchDateTime("font_family", e.target.value)}
        >
          {fontOptions.map((opt) => (
            <option key={opt.family} value={opt.family}>
              {opt.label ?? opt.family}
            </option>
          ))}
        </select>
      </div>

      <div className={styles.field}>
        <label className={styles.fieldLabel} htmlFor={`${uid}-dt-size`}>
          {t("uInsertTools.defaults.fontSize")}
        </label>
        <NumericField
          id={`${uid}-dt-size`}
          value={formatLenInput(draft.datetime.font_size_mm, unit)}
          min={formatLength(0.5, unit)}
          max={formatLength(200, unit)}
          step={lenStep}
          suffix={suf}
          testId="user-defaults-datetime-font-size"
          onCommit={(val) => {
            if (val > 0) {
              onPatchDateTime("font_size_mm", Math.max(0.5, Math.min(200, unitToMm(val, unit))));
            }
          }}
        />
      </div>

      <div className={styles.field}>
        <label className={styles.fieldLabel} htmlFor={`${uid}-dt-format`}>
          {t("uInsertTools.defaults.dtFormat")}
        </label>
        <select
          id={`${uid}-dt-format`}
          className={styles.select}
          value={isPresetDateTime ? draft.datetime.dt_format : CUSTOM_DT_PRESET}
          data-testid="user-defaults-datetime-format"
          onChange={(e) => {
            if (e.target.value !== CUSTOM_DT_PRESET) {
              onPatchDateTime("dt_format", e.target.value);
            }
          }}
        >
          {DATETIME_FORMATS.map((fmt) => (
            <option key={fmt.id} value={fmt.pattern}>
              {fmt.label}
            </option>
          ))}
          <option value={CUSTOM_DT_PRESET}>{t("uInsertTools.defaults.dtFormatCustom")}</option>
        </select>
      </div>

      <div className={styles.field}>
        <label className={styles.fieldLabel} htmlFor={`${uid}-dt-update`}>
          {t("uInsertTools.defaults.dtUpdateMode")}
        </label>
        <select
          id={`${uid}-dt-update`}
          className={styles.select}
          value={draft.datetime.dt_update_mode}
          data-testid="user-defaults-datetime-update-mode"
          onChange={(e) => onPatchDateTime("dt_update_mode", e.target.value)}
        >
          {dtUpdateModes.map((mode) => (
            <option key={mode.id} value={mode.id}>
              {mode.label}
            </option>
          ))}
        </select>
      </div>

      <div className={`${styles.field} ${styles.fieldFull}`}>
        <label className={styles.fieldLabel} htmlFor={`${uid}-dt-custom-input`}>
          {t("uInsertTools.defaults.dtFormatInput")}
        </label>
        <input
          id={`${uid}-dt-custom-input`}
          type="text"
          className={styles.input}
          maxLength={120}
          value={draft.datetime.dt_format}
          data-testid="user-defaults-datetime-format-input"
          onChange={(e) => onPatchDateTime("dt_format", e.target.value)}
        />
      </div>

      <div className={`${styles.switchList} ${styles.fieldFull}`}>
        <ToggleSwitch
          label={t("uInsertTools.defaults.dtHalfWidth")}
          checked={draft.datetime.dt_half_width}
          testId="user-defaults-datetime-half-width"
          onChange={(checked) => onPatchDateTime("dt_half_width", checked)}
        />
      </div>
    </div>
  );
}
