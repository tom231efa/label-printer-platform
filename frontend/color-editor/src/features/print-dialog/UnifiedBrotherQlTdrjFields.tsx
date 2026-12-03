import { useRef, useState } from "react";
import { t } from "../../i18n/index.ts";
import type { UnifiedDocument } from "../../model/index.ts";
import { NoticeBanner, ToggleSwitch } from "../../ui/index.ts";
import styles from "./UnifiedPrintDialog.module.css";
import { CutModeGraphic } from "./UnifiedPrintIcons.tsx";
import modalStyles from "./UnifiedPrintModals.module.css";
import { asRecord, printSettingsBrother } from "./unified-mono-adapters.ts";
import {
  evaluateRollConfirmInfo,
  isBicolorPrintActive,
  resolveActiveProfile,
} from "./unified-print-settings.ts";
import type {
  UnifiedPrintCapabilities,
  UnifiedPrintDraftSettings,
  UnifiedPrintPrinter,
} from "./unified-print-types.ts";
import { isTdrjContinuousMedia, isTdrjMarginAvailable } from "./unified-tdrj-media.ts";

const QL2_SPECIAL_SHAPES = new Set(["wristband", "price_tag", "glasses", "self_expiring"]);

export interface UnifiedBrotherQlTdrjFieldsProps {
  readonly doc: UnifiedDocument;
  readonly printer: UnifiedPrintPrinter | null;
  readonly capabilities: UnifiedPrintCapabilities;
  readonly settings: UnifiedPrintDraftSettings;
  readonly busy: boolean;
  readonly savingRollKind: boolean;
  readonly onChange: (patch: Partial<UnifiedPrintDraftSettings>, changedField?: string) => void;
  readonly onConfirmRollKind?: (kind: "dk_2251_bicolor" | "dk_2205_mono") => void;
}

interface MediaCodeOption {
  readonly code: string;
  readonly label: string;
  readonly kind: string;
  readonly isSpecialShape: boolean;
}

function isSpecialShapeRecord(rec: Record<string, unknown>): boolean {
  if (typeof rec.shape === "string" && QL2_SPECIAL_SHAPES.has(rec.shape)) return true;
  const labelShapeKind = asRecord(rec.label_shape)?.kind;
  if (typeof labelShapeKind === "string" && QL2_SPECIAL_SHAPES.has(labelShapeKind)) return true;
  if (typeof rec.kind === "string" && QL2_SPECIAL_SHAPES.has(rec.kind)) return true;
  return false;
}

function formatNumericMm(value: number): string {
  const rounded = Number(value.toFixed(2));
  return String(Object.is(rounded, -0) ? 0 : rounded);
}

function normalizeMediaName(rawName: string): string {
  return rawName
    .replace(/^RD\s+/i, "")
    .replace(/(\d+(?:\.\d+)?)mm\b/gi, "$1 mm")
    .replace(/\s*[xX×]\s*/g, " × ")
    .replace(/\s*mm\s*×\s*/gi, " × ")
    .replace(/\s{2,}/g, " ")
    .trim();
}

function formatReadableMediaLabel(
  rec: Record<string, unknown>,
  code: string,
  kind: string,
  isSpecialShape: boolean,
): string {
  const explicitLabel = typeof rec.label === "string" ? rec.label.trim() : "";
  if (explicitLabel && explicitLabel !== code) {
    return explicitLabel;
  }

  const rawName = typeof rec.name === "string" ? rec.name.trim() : "";
  let base = rawName ? normalizeMediaName(rawName) : "";

  if (!base || base === code) {
    const w = typeof rec.width_mm === "number" && Number.isFinite(rec.width_mm) ? rec.width_mm : 0;
    const l =
      typeof rec.length_mm === "number" && Number.isFinite(rec.length_mm) && rec.length_mm > 0
        ? rec.length_mm
        : 0;
    if (w > 0 && l > 0) {
      base = `${formatNumericMm(w)} × ${formatNumericMm(l)} mm`;
    } else if (w > 0) {
      base = `${formatNumericMm(w)} mm`;
    } else {
      base = code;
    }
  }

  const centerHoleSuffix = t("uPrint.media.centerHoleSuffix");
  if (code === "58dia" && !base.includes(centerHoleSuffix)) {
    base = `${base}${centerHoleSuffix}`;
  }

  if (kind === "continuous") {
    const contKeyword = t("uPrint.media.continuousKeyword");
    if (!base.includes(contKeyword)) {
      base = `${base} ${t("uPrint.ql.continuous")}`;
    }
  } else if (kind === "black_mark") {
    const markShort = t("uPrint.media.blackMarkShort");
    if (!base.includes(markShort)) {
      base = `${base} ${markShort}`;
    }
  } else if (!isSpecialShape) {
    const dieCutShort = t("uPrint.media.dieCutShort");
    const roundKeyword = t("uPrint.media.roundKeyword");
    if (!base.includes(dieCutShort) && !base.includes(roundKeyword)) {
      base = `${base} ${dieCutShort}`;
    }
  }

  return base;
}

function parseMediaOptions(values: readonly unknown[] | undefined): readonly MediaCodeOption[] {
  if (!Array.isArray(values)) return [];
  const list: MediaCodeOption[] = [];
  for (const item of values) {
    const rec = asRecord(item);
    if (!rec || typeof rec.code !== "string") continue;
    const kind =
      typeof rec.kind === "string"
        ? rec.kind
        : typeof rec.sensor_mode === "string"
          ? rec.sensor_mode
          : typeof rec.shape === "string"
            ? rec.shape
            : "continuous";
    const isSpecialShape = isSpecialShapeRecord(rec);
    const label = formatReadableMediaLabel(rec, rec.code, kind, isSpecialShape);
    list.push({ code: rec.code, label, kind, isSpecialShape });
  }
  return list;
}

export function UnifiedBrotherQlTdrjFields({
  doc,
  printer,
  capabilities,
  settings,
  busy,
  savingRollKind,
  onChange,
  onConfirmRollKind,
}: UnifiedBrotherQlTdrjFieldsProps) {
  const adapter = capabilities.adapter;
  const fields = capabilities.fields ?? {};
  const fileInputRef = useRef<HTMLInputElement | null>(null);
  const [rawFileError, setRawFileError] = useState<string | null>(null);

  if (adapter === "brother_ql" || adapter === "brother_ql2") {
    const mediaOptions = parseMediaOptions(fields.media_code?.values);
    const continuousOpts = mediaOptions.filter((m) => m.kind === "continuous");
    const dieCutOpts = mediaOptions.filter((m) => m.kind !== "continuous" && !m.isSpecialShape);
    const specialShapeOpts = mediaOptions.filter(
      (m) => m.kind !== "continuous" && m.isSpecialShape,
    );
    const mediaLocked = Boolean(fields.media_code?.locked);
    const rollInfo = evaluateRollConfirmInfo(printer, capabilities);
    const bicolorActive = isBicolorPrintActive(doc, printer, capabilities);

    return (
      <div className={styles.fieldRow} data-testid={`vendor-${adapter}-fields`}>
        {mediaOptions.length > 0 && (
          <div className={styles.fieldRow}>
            <div className={styles.fieldLabelRow}>
              <label className={styles.fieldLabel} htmlFor="uprint-ql-media">
                {t("uPrint.ql.mediaCode")}
              </label>
              {mediaLocked && <span className={styles.hintText}>{t("uPrint.ql.locked")}</span>}
            </div>
            <select
              id="uprint-ql-media"
              data-testid="ql-media-code-select"
              className={styles.selectInput}
              value={settings.media_code ?? ""}
              disabled={busy || mediaLocked}
              onChange={(e) => onChange({ media_code: e.target.value || null }, "media_code")}
            >
              {continuousOpts.length > 0 && (
                <optgroup label={t("uPrint.ql.continuous")}>
                  {continuousOpts.map((opt) => (
                    <option key={opt.code} value={opt.code}>
                      {opt.label}
                    </option>
                  ))}
                </optgroup>
              )}
              {dieCutOpts.length > 0 && (
                <optgroup label={t("uPrint.ql.dieCut")}>
                  {dieCutOpts.map((opt) => (
                    <option key={opt.code} value={opt.code}>
                      {opt.label}
                    </option>
                  ))}
                </optgroup>
              )}
              {specialShapeOpts.length > 0 && (
                <optgroup label={t("uPrint.ql2.specialShape")}>
                  {specialShapeOpts.map((opt) => (
                    <option key={opt.code} value={opt.code}>
                      {opt.label}
                    </option>
                  ))}
                </optgroup>
              )}
            </select>
          </div>
        )}

        {adapter === "brother_ql" && rollInfo.confirmable && onConfirmRollKind && (
          <div className={styles.fieldRow} data-testid="ql-roll-confirm">
            <span className={styles.fieldLabel}>{t("uPrint.ql.rollKind")}</span>
            <div className={styles.segmented}>
              <button
                type="button"
                data-testid="ql-roll-confirm-bicolor"
                className={`${styles.segBtn} ${
                  rollInfo.currentKind === "dk_2251_bicolor" ? styles.segBtnActive : ""
                }`}
                disabled={busy || savingRollKind}
                onClick={() => onConfirmRollKind("dk_2251_bicolor")}
              >
                {t("uPrint.ql.rollBicolor")}
              </button>
              <button
                type="button"
                data-testid="ql-roll-confirm-mono"
                className={`${styles.segBtn} ${
                  rollInfo.currentKind === "dk_2205_mono" ? styles.segBtnActive : ""
                }`}
                disabled={busy || savingRollKind}
                onClick={() => onConfirmRollKind("dk_2205_mono")}
              >
                {t("uPrint.ql.rollMono")}
              </button>
            </div>
          </div>
        )}

        {bicolorActive && (
          <ToggleSwitch
            label={t("uPrint.ql.bicolorDither")}
            checked={settings.bicolor_dither}
            disabled={busy}
            testId="ql-bicolor-dither-toggle"
            onChange={(checked) => onChange({ bicolor_dither: checked }, "bicolor_dither")}
          />
        )}

        {adapter === "brother_ql2" && fields.custom_record?.supported && (
          <div className={styles.fieldRow}>
            <label className={styles.fieldLabel} htmlFor="uprint-ql2-custom-record">
              {t("uPrint.ql2.customRecord")}
            </label>
            <input
              id="uprint-ql2-custom-record"
              data-testid="ql2-custom-record-input"
              type="text"
              className={styles.textInput}
              maxLength={fields.custom_record.max_bytes ?? 64}
              value={settings.custom_record ?? ""}
              disabled={busy}
              placeholder={t("uPrint.ql2.recordPlaceholder")}
              onChange={(e) => onChange({ custom_record: e.target.value || null }, "custom_record")}
            />
          </div>
        )}
      </div>
    );
  }

  if (adapter !== "brother_tdrj") return null;

  const mediaOptions = parseMediaOptions(fields.media_code?.values);
  const continuousOpts = mediaOptions.filter((m) => m.kind === "continuous");
  const dieCutOpts = mediaOptions.filter((m) => m.kind !== "continuous");
  const allowCustom =
    fields.media_code?.synthesis_supported !== false && fields.media_code?.allow_custom !== false;
  const allowRaw = fields.media_code?.allow_raw !== false;
  const isCustom = settings.media_code === "custom";
  const isRaw = settings.media_code === "raw";
  const senseValues = Array.isArray(fields.media_sense?.values)
    ? fields.media_sense.values.filter((v): v is string => typeof v === "string")
    : ["continuous", "gap", "black_mark"];
  const effectiveSense =
    settings.media_sense && senseValues.includes(settings.media_sense)
      ? settings.media_sense
      : (senseValues[0] ?? "continuous");
  const widthField = fields.label_width_mm;
  const lengthField = fields.label_length_mm;
  const gapField = fields.gap_mm;
  const gapOffsetField = fields.gap_offset_mm;
  const waitField = fields.wait_sec;
  const cutEveryField = fields.cut_every_n;
  const cutValues = Array.isArray(fields.cut_mode?.values)
    ? fields.cut_mode.values.filter((v): v is string => typeof v === "string")
    : ["each_label", "every_n", "none"];
  const activeProfile = resolveActiveProfile(capabilities, settings);
  const isContinuous = isTdrjContinuousMedia(capabilities, settings, activeProfile);
  const marginAvailable = isTdrjMarginAvailable(capabilities);

  const handleRawFile = async (file: File | undefined) => {
    if (!file) return;
    setRawFileError(null);
    try {
      const base64 = await printSettingsBrother.readTdrjMediaFile(file);
      onChange({ media_code: "raw", media_block_base64: base64 }, "media_block_base64");
    } catch (err) {
      setRawFileError(err instanceof Error ? err.message : t("uPrint.err.settingsInvalid"));
    }
  };

  return (
    <div className={styles.fieldRow} data-testid="vendor-tdrj-fields">
      <div className={styles.fieldRow}>
        <label className={styles.fieldLabel} htmlFor="uprint-tdrj-media">
          {t("uPrint.ql.mediaCode")}
        </label>
        <select
          id="uprint-tdrj-media"
          data-testid="tdrj-media-select"
          className={styles.selectInput}
          value={settings.media_code ?? ""}
          disabled={busy}
          onChange={(e) => onChange({ media_code: e.target.value || null }, "media_code")}
        >
          {continuousOpts.length > 0 && (
            <optgroup label={t("uPrint.ql.continuous")}>
              {continuousOpts.map((opt) => (
                <option key={opt.code} value={opt.code}>
                  {opt.label}
                </option>
              ))}
            </optgroup>
          )}
          {dieCutOpts.length > 0 && (
            <optgroup label={t("uPrint.ql.dieCut")}>
              {dieCutOpts.map((opt) => (
                <option key={opt.code} value={opt.code}>
                  {opt.label}
                </option>
              ))}
            </optgroup>
          )}
          {allowCustom && <option value="custom">{t("uPrint.tdrj.custom")}</option>}
          {allowRaw && <option value="raw">{t("uPrint.tdrj.raw")}</option>}
        </select>
      </div>

      {isCustom && (
        <div className={styles.fieldRow} data-testid="tdrj-custom-block">
          {fields.media_sense?.supported !== false && senseValues.length > 1 && (
            <div className={styles.fieldRow}>
              <label className={styles.fieldLabel} htmlFor="uprint-tdrj-sense">
                {t("uPrint.tdrj.sense")}
              </label>
              <select
                id="uprint-tdrj-sense"
                className={styles.selectInput}
                value={effectiveSense}
                disabled={busy}
                onChange={(e) => onChange({ media_sense: e.target.value }, "media_sense")}
              >
                {senseValues.map((sense) => (
                  <option key={sense} value={sense}>
                    {sense === "continuous"
                      ? t("uPrint.tdrj.senseContinuous")
                      : sense === "gap"
                        ? t("uPrint.tdrj.senseGap")
                        : sense === "black_mark"
                          ? t("uPrint.tdrj.senseMark")
                          : sense}
                  </option>
                ))}
              </select>
            </div>
          )}
          <div className={styles.fieldGrid2}>
            <div className={styles.fieldRow}>
              <label className={styles.fieldLabel} htmlFor="uprint-tdrj-w">
                {t("uPrint.tdrj.widthMm")}
              </label>
              <input
                id="uprint-tdrj-w"
                type="number"
                step={widthField?.step ?? 0.1}
                min={widthField?.min ?? 12}
                max={widthField?.max ?? 118}
                className={styles.numberInput}
                value={settings.label_width_mm ?? ""}
                disabled={busy}
                onChange={(e) =>
                  onChange({ label_width_mm: Number(e.target.value) || null }, "label_width_mm")
                }
              />
            </div>
            {effectiveSense !== "continuous" && lengthField?.supported !== false && (
              <div className={styles.fieldRow}>
                <label className={styles.fieldLabel} htmlFor="uprint-tdrj-l">
                  {t("uPrint.tdrj.lengthMm")}
                </label>
                <input
                  id="uprint-tdrj-l"
                  type="number"
                  step={lengthField?.step ?? 0.1}
                  min={lengthField?.min ?? 10}
                  max={lengthField?.max ?? 1000}
                  className={styles.numberInput}
                  value={settings.label_length_mm ?? ""}
                  disabled={busy}
                  onChange={(e) =>
                    onChange({ label_length_mm: Number(e.target.value) || null }, "label_length_mm")
                  }
                />
              </div>
            )}
          </div>
          {effectiveSense !== "continuous" &&
            (gapField?.supported !== false ||
              (effectiveSense === "black_mark" && gapOffsetField?.supported !== false)) && (
              <div className={styles.fieldGrid2}>
                {gapField?.supported !== false && (
                  <div className={styles.fieldRow}>
                    <label className={styles.fieldLabel} htmlFor="uprint-tdrj-gap">
                      {effectiveSense === "black_mark"
                        ? t("uPrint.tdrj.blackMarkMm")
                        : t("uPrint.tdrj.gapMm")}
                    </label>
                    <input
                      id="uprint-tdrj-gap"
                      type="number"
                      step={gapField?.step ?? 0.1}
                      min={gapField?.min ?? 0}
                      max={gapField?.max ?? 25.4}
                      className={styles.numberInput}
                      value={settings.gap_mm ?? ""}
                      disabled={busy}
                      onChange={(e) => onChange({ gap_mm: Number(e.target.value) }, "gap_mm")}
                    />
                  </div>
                )}
                {effectiveSense === "black_mark" && gapOffsetField?.supported !== false && (
                  <div className={styles.fieldRow}>
                    <label className={styles.fieldLabel} htmlFor="uprint-tdrj-offset">
                      {t("uPrint.tdrj.gapOffsetMm")}
                    </label>
                    <input
                      id="uprint-tdrj-offset"
                      type="number"
                      step={gapOffsetField?.step ?? 0.1}
                      min={gapOffsetField?.min ?? 0}
                      max={gapOffsetField?.max ?? lengthField?.max ?? 3000}
                      className={styles.numberInput}
                      value={settings.gap_offset_mm ?? ""}
                      disabled={busy}
                      onChange={(e) =>
                        onChange({ gap_offset_mm: Number(e.target.value) }, "gap_offset_mm")
                      }
                    />
                  </div>
                )}
              </div>
            )}
        </div>
      )}

      {isRaw && (
        <div className={styles.fieldRow} data-testid="tdrj-raw-block">
          <input
            ref={fileInputRef}
            type="file"
            hidden
            onChange={(e) => {
              void handleRawFile(e.target.files?.[0]);
              e.target.value = "";
            }}
          />
          <div className={styles.inlineRow}>
            <button
              type="button"
              className={`${styles.btn} ${styles.btnSmall}`}
              disabled={busy}
              onClick={() => fileInputRef.current?.click()}
            >
              {t("uPrint.tdrj.uploadFile")}
            </button>
            {settings.media_block_base64 && (
              <span className={styles.hintText}>{t("uPrint.tdrj.fileLoaded")}</span>
            )}
          </div>
          {rawFileError && <NoticeBanner compact tone="error" message={rawFileError} />}
        </div>
      )}

      {fields.cut_mode?.supported !== false && cutValues.length > 1 && (
        <div className={styles.fieldRow} data-testid="tdrj-cut-controls">
          <span className={styles.fieldLabel}>{t("uPrint.cut.label")}</span>
          <div className={modalStyles.cutCardGrid}>
            {cutValues.map((val) => {
              const labelKey =
                val === "each_label"
                  ? "uPrint.cut.full"
                  : val === "every_n"
                    ? "uPrint.cut.interval"
                    : "uPrint.cut.none";
              return (
                <button
                  key={val}
                  type="button"
                  className={`${modalStyles.cutCard} ${
                    settings.cut_mode === val ? modalStyles.cutCardActive : ""
                  }`}
                  disabled={busy || settings.peeler}
                  onClick={() =>
                    onChange(
                      {
                        cut_mode: val,
                        cut_every_n: val === "every_n" ? (settings.cut_every_n ?? 2) : null,
                      },
                      "cut_mode",
                    )
                  }
                >
                  <span className={modalStyles.cutArtBox}>
                    <CutModeGraphic styleId={val} />
                  </span>
                  <span>{t(labelKey)}</span>
                </button>
              );
            })}
          </div>
          {settings.cut_mode === "every_n" && cutEveryField?.supported !== false && (
            <input
              type="number"
              min={cutEveryField?.min ?? 1}
              max={cutEveryField?.max ?? 255}
              step={cutEveryField?.step ?? 1}
              className={styles.numberInput}
              value={settings.cut_every_n ?? 2}
              disabled={busy}
              onChange={(e) =>
                onChange(
                  {
                    cut_every_n: Math.max(
                      cutEveryField?.min ?? 1,
                      Math.round(Number(e.target.value) || 1),
                    ),
                  },
                  "cut_every_n",
                )
              }
            />
          )}
          {settings.cut_mode !== "none" && fields.cut_at_end?.supported && (
            <ToggleSwitch
              label={t("uPrint.cut.endCut")}
              checked={settings.cut_at_end !== false}
              disabled={busy || settings.peeler}
              testId="tdrj-cut-at-end-toggle"
              onChange={(checked) => onChange({ cut_at_end: checked }, "cut_at_end")}
            />
          )}
        </div>
      )}

      {fields.peeler?.supported && (
        <ToggleSwitch
          label={t("uPrint.tdrj.peeler")}
          checked={settings.peeler}
          disabled={busy}
          testId="tdrj-peeler-toggle"
          onChange={(checked) =>
            onChange(
              { peeler: checked, ...(checked ? { cut_mode: "none", cut_every_n: null } : {}) },
              "peeler",
            )
          }
        />
      )}

      <div className={styles.fieldGrid2}>
        {fields.wait_sec?.supported && (
          <div className={styles.fieldRow}>
            <label className={styles.fieldLabel} htmlFor="uprint-tdrj-wait">
              {t("uPrint.tdrj.waitSec")}
            </label>
            <input
              id="uprint-tdrj-wait"
              type="number"
              min={waitField?.min ?? 0}
              max={waitField?.max ?? 25.5}
              step={waitField?.step ?? 0.1}
              className={styles.numberInput}
              value={settings.wait_sec ?? 0}
              disabled={busy}
              onChange={(e) => onChange({ wait_sec: Number(e.target.value) }, "wait_sec")}
            />
          </div>
        )}
        {marginAvailable && isContinuous && (
          <div className={styles.fieldRow}>
            <label className={styles.fieldLabel} htmlFor="uprint-tdrj-margin">
              {t("uPrint.vendor.marginMm")}
            </label>
            <input
              id="uprint-tdrj-margin"
              type="number"
              min={fields.margin_mm?.continuous_min ?? fields.margin_mm?.min ?? 0}
              max={fields.margin_mm?.continuous_max ?? fields.margin_mm?.max ?? 127}
              step={fields.margin_mm?.step ?? 0.5}
              className={styles.numberInput}
              value={
                typeof settings.margin_mm === "number" && Number.isFinite(settings.margin_mm)
                  ? formatNumericMm(settings.margin_mm)
                  : 0
              }
              disabled={busy}
              onChange={(e) => onChange({ margin_mm: Number(e.target.value) }, "margin_mm")}
            />
          </div>
        )}
      </div>

      {fields.rotate_180?.supported && (
        <ToggleSwitch
          label={t("uPrint.vendor.rotate180")}
          checked={settings.rotate_180}
          disabled={busy}
          testId="tdrj-rotate180-toggle"
          onChange={(checked) => onChange({ rotate_180: checked }, "rotate_180")}
        />
      )}
    </div>
  );
}
