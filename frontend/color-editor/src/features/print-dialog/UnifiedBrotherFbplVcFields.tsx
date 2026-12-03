import { t } from "../../i18n/index.ts";
import { ToggleSwitch } from "../../ui/index.ts";
import { PrintInfoPopover } from "./PrintInfoPopover.tsx";
import styles from "./UnifiedPrintDialog.module.css";
import { CutModeGraphic } from "./UnifiedPrintIcons.tsx";
import modalStyles from "./UnifiedPrintModals.module.css";
import type { UnifiedPrintCapabilities, UnifiedPrintDraftSettings } from "./unified-print-types.ts";

export interface UnifiedBrotherFbplVcFieldsProps {
  readonly capabilities: UnifiedPrintCapabilities;
  readonly settings: UnifiedPrintDraftSettings;
  readonly busy: boolean;
  readonly onChange: (patch: Partial<UnifiedPrintDraftSettings>, changedField?: string) => void;
}

const MEDIA_SENSE_KEYS: Readonly<Record<string, string>> = {
  continuous: "uPrint.tdrj.senseContinuous",
  gap: "uPrint.tdrj.senseGap",
  black_mark: "uPrint.tdrj.senseMark",
};

const THERMAL_MODE_KEYS: Readonly<Record<string, string>> = {
  direct_thermal: "uPrint.fbpl.direct",
  thermal_transfer: "uPrint.fbpl.transfer",
};

const FBPL_QUALITY_KEYS: Readonly<Record<string, string>> = {
  draft: "uPrint.fbpl.draft",
  standard: "uPrint.fbpl.standard",
  optimum: "uPrint.fbpl.optimum",
};

const POST_PRINT_KEYS: Readonly<Record<string, string>> = {
  tear_on: "uPrint.fbpl.tearOn",
  tear_off: "uPrint.fbpl.tearOff",
  peel: "uPrint.fbpl.peel",
  full_cutter: "uPrint.fbpl.fullCutter",
  partial_cutter: "uPrint.fbpl.partialCutter",
};

const DEFAULT_RFID_DISALLOWED_POST = ["peel", "full_cutter", "partial_cutter"] as const;
const DEFAULT_RFID_DISALLOWED_SENSE = ["continuous"] as const;
const FBPL_CUTTER_MODES = new Set(["each_label", "after_job", "every_n"]);

function stringValues(raw: readonly unknown[] | undefined, fallback: readonly string[]): string[] {
  if (!Array.isArray(raw)) return [...fallback];
  return raw.filter((v): v is string => typeof v === "string");
}

function pickAllowedDefault(
  defaultVal: unknown,
  allowed: readonly string[],
  fallback: string,
): string {
  if (typeof defaultVal === "string" && allowed.includes(defaultVal)) return defaultVal;
  return allowed[0] ?? fallback;
}

export function UnifiedBrotherFbplVcFields({
  capabilities,
  settings,
  busy,
  onChange,
}: UnifiedBrotherFbplVcFieldsProps) {
  const adapter = capabilities.adapter;
  const fields = capabilities.fields ?? {};

  // --- Brother VC-500W (full-color ZINK) ---
  if (adapter === "brother_vc500w") {
    const [r, g, b] = settings.color_balance;
    const hasBalanceOffset = settings.brightness !== 0 || r !== 0 || g !== 0 || b !== 0;
    const brightnessField = fields.brightness;
    const balanceField = fields.color_balance;
    const showBrightness = brightnessField?.supported !== false;
    const showBalance = balanceField?.supported !== false;
    const showVcCut = fields.half_cut?.supported !== false;

    return (
      <div className={styles.fieldRow} data-testid="vendor-vc500w-fields">
        {showBrightness && (
          <div className={styles.fieldRow}>
            <div className={styles.fieldLabelRow}>
              <span className={styles.fieldLabel}>{t("uPrint.vc.brightness")}</span>
              <span className={styles.sliderVal}>
                {settings.brightness > 0 ? `+${settings.brightness}` : settings.brightness}
              </span>
            </div>
            <input
              type="range"
              min={brightnessField?.min ?? -3}
              max={brightnessField?.max ?? 3}
              step={brightnessField?.step ?? 1}
              className={styles.rangeInput}
              value={settings.brightness}
              disabled={busy}
              data-testid="vc500w-brightness-slider"
              onChange={(e) => onChange({ brightness: Number(e.target.value) }, "brightness")}
            />
          </div>
        )}

        {showBalance && (
          <div className={styles.fieldRow}>
            <div className={styles.fieldLabelRow}>
              <span className={styles.fieldLabel}>{t("uPrint.vc.colorBalance")}</span>
              {hasBalanceOffset && (
                <button
                  type="button"
                  className={styles.linkBtn}
                  disabled={busy}
                  onClick={() =>
                    onChange({ brightness: 0, color_balance: [0, 0, 0] }, "color_balance")
                  }
                >
                  {t("uPrint.reset")}
                </button>
              )}
            </div>
            {(
              [
                { idx: 0 as const, label: t("uPrint.vc.red"), testId: "vc500w-balance-r" },
                { idx: 1 as const, label: t("uPrint.vc.green"), testId: "vc500w-balance-g" },
                { idx: 2 as const, label: t("uPrint.vc.blue"), testId: "vc500w-balance-b" },
              ] as const
            ).map((ch) => {
              const val = settings.color_balance[ch.idx];
              return (
                <div key={ch.idx} className={styles.sliderRow}>
                  <span className={styles.fieldLabel}>{ch.label}</span>
                  <input
                    type="range"
                    min={balanceField?.min ?? -3}
                    max={balanceField?.max ?? 3}
                    step={balanceField?.step ?? 1}
                    className={styles.rangeInput}
                    value={val}
                    disabled={busy}
                    data-testid={ch.testId}
                    onChange={(e) => {
                      const next: [number, number, number] = [r, g, b];
                      next[ch.idx] = Number(e.target.value);
                      onChange({ color_balance: next }, "color_balance");
                    }}
                  />
                  <span className={styles.sliderVal}>{val > 0 ? `+${val}` : val}</span>
                </div>
              );
            })}
          </div>
        )}

        {showVcCut && (
          <div className={styles.fieldRow}>
            <div className={styles.fieldLabelRow}>
              <div className={styles.inlineRow}>
                <span className={styles.fieldLabel}>{t("uPrint.cut.label")}</span>
                <PrintInfoPopover
                  text={t("uPrint.vc.multiCopyNote")}
                  testId="vc500w-multicopy-note-btn"
                />
              </div>
            </div>
            <div className={modalStyles.cutCardGrid}>
              <button
                type="button"
                data-testid="vc500w-cut-full"
                className={`${modalStyles.cutCard} ${!settings.half_cut ? modalStyles.cutCardActive : ""}`}
                disabled={busy}
                onClick={() => onChange({ cut_mode: "each_label", half_cut: false }, "half_cut")}
              >
                <span className={modalStyles.cutArtBox}>
                  <CutModeGraphic styleId="full" />
                </span>
                <span>{t("uPrint.cut.vcFull")}</span>
              </button>
              <button
                type="button"
                data-testid="vc500w-cut-half"
                className={`${modalStyles.cutCard} ${settings.half_cut ? modalStyles.cutCardActive : ""}`}
                disabled={busy}
                onClick={() => onChange({ cut_mode: "each_label", half_cut: true }, "half_cut")}
              >
                <span className={modalStyles.cutArtBox}>
                  <CutModeGraphic styleId="half" />
                </span>
                <span>{t("uPrint.cut.vcHalf")}</span>
              </button>
            </div>
          </div>
        )}
      </div>
    );
  }

  if (adapter !== "brother_fbpl") return null;

  const widthField = fields.label_width_mm;
  const lengthField = fields.label_length_mm;
  const gapField = fields.gap_mm;
  const gapOffsetField = fields.gap_offset_mm;
  const cutEveryField = fields.cut_every_n;

  const wMin = widthField?.min ?? capabilities.size_bounds?.min_width_mm ?? 15;
  const wMax = widthField?.max ?? capabilities.size_bounds?.max_width_mm ?? 108;
  const wStep = widthField?.step ?? 0.5;
  const lMin = lengthField?.min ?? capabilities.size_bounds?.min_length_mm ?? 10;
  const lMax = lengthField?.max ?? capabilities.size_bounds?.max_length_mm ?? 2000;
  const lStep = lengthField?.step ?? 0.5;

  const rfidDisallowedPost = new Set(
    stringValues(fields.rfid_media?.disallowed_post_print, DEFAULT_RFID_DISALLOWED_POST),
  );
  const rfidDisallowedSense = new Set(
    stringValues(fields.rfid_media?.disallowed_media_sense, DEFAULT_RFID_DISALLOWED_SENSE),
  );

  const allSenseValues = stringValues(fields.media_sense?.values, [
    "continuous",
    "gap",
    "black_mark",
  ]);
  const visibleSenseValues = settings.rfid_media
    ? allSenseValues.filter((v) => !rfidDisallowedSense.has(v))
    : allSenseValues;
  const effectiveSense =
    settings.media_sense && visibleSenseValues.includes(settings.media_sense)
      ? settings.media_sense
      : (visibleSenseValues[0] ?? settings.media_sense ?? "gap");
  const showSenseSelect = fields.media_sense?.supported !== false && visibleSenseValues.length > 1;

  const speedValues = Array.isArray(fields.speed_ips?.values)
    ? fields.speed_ips.values.map((v) => String(v))
    : [];
  const showSpeedSelect = fields.speed_ips?.supported !== false && speedValues.length > 1;

  const thermalValues = stringValues(fields.thermal_mode?.values, [
    "direct_thermal",
    "thermal_transfer",
  ]);
  const showThermalSelect = Boolean(fields.thermal_mode?.supported) && thermalValues.length > 1;

  const qualityValues = stringValues(fields.fbpl_quality?.values, []);
  const showQualitySelect = Boolean(fields.fbpl_quality?.supported) && qualityValues.length > 1;

  const allPostValues = stringValues(fields.post_print?.values, [
    "tear_on",
    "tear_off",
    "peel",
    "full_cutter",
    "partial_cutter",
  ]);
  const visiblePostValues = settings.rfid_media
    ? allPostValues.filter((v) => !rfidDisallowedPost.has(v))
    : allPostValues;
  const effectivePost =
    settings.post_print && visiblePostValues.includes(settings.post_print)
      ? settings.post_print
      : (visiblePostValues[0] ?? settings.post_print ?? "tear_on");
  const showPostSelect = fields.post_print?.supported !== false && visiblePostValues.length > 1;

  const fbplCutValues = stringValues(fields.cut_mode?.values, [
    "each_label",
    "after_job",
    "every_n",
  ]).filter((v) => FBPL_CUTTER_MODES.has(v));
  const cutterActive = effectivePost === "full_cutter" || effectivePost === "partial_cutter";
  const showGapBlock =
    effectiveSense !== "continuous" &&
    (gapField?.supported !== false || gapOffsetField?.supported !== false);

  const handleRfidToggle = (checked: boolean) => {
    const patch: Partial<UnifiedPrintDraftSettings> = { rfid_media: checked };
    if (checked) {
      const allowedPosts = allPostValues.filter((v) => !rfidDisallowedPost.has(v));
      if (!settings.post_print || rfidDisallowedPost.has(settings.post_print)) {
        patch.post_print = pickAllowedDefault(
          capabilities.default_settings?.post_print,
          allowedPosts,
          "tear_on",
        );
        patch.cut_mode = "none";
        patch.cut_every_n = null;
        patch.backfeed_after_cut = false;
      }
      const allowedSenses = allSenseValues.filter((v) => !rfidDisallowedSense.has(v));
      if (!settings.media_sense || rfidDisallowedSense.has(settings.media_sense)) {
        patch.media_sense = pickAllowedDefault(
          capabilities.default_settings?.media_sense,
          allowedSenses,
          "gap",
        );
        if (settings.gap_mm == null) {
          const defGap = capabilities.default_settings?.gap_mm;
          patch.gap_mm = typeof defGap === "number" && Number.isFinite(defGap) ? defGap : 2;
        }
        if (settings.gap_offset_mm == null) {
          const defOff = capabilities.default_settings?.gap_offset_mm;
          patch.gap_offset_mm = typeof defOff === "number" && Number.isFinite(defOff) ? defOff : 0;
        }
      }
    }
    onChange(patch, "rfid_media");
  };

  return (
    <div className={styles.fieldRow} data-testid="vendor-fbpl-fields">
      <div className={styles.fieldGrid2}>
        <div className={styles.fieldRow}>
          <label className={styles.fieldLabel} htmlFor="uprint-fbpl-w">
            {t("uPrint.tdrj.widthMm")}
          </label>
          <input
            id="uprint-fbpl-w"
            type="number"
            step={wStep}
            min={wMin}
            max={wMax}
            className={styles.numberInput}
            value={settings.label_width_mm ?? ""}
            disabled={busy}
            onChange={(e) =>
              onChange({ label_width_mm: Number(e.target.value) || null }, "label_width_mm")
            }
          />
        </div>
        <div className={styles.fieldRow}>
          <label className={styles.fieldLabel} htmlFor="uprint-fbpl-l">
            {t("uPrint.tdrj.lengthMm")}
          </label>
          <input
            id="uprint-fbpl-l"
            type="number"
            step={lStep}
            min={lMin}
            max={lMax}
            className={styles.numberInput}
            value={settings.label_length_mm ?? ""}
            disabled={busy}
            onChange={(e) =>
              onChange({ label_length_mm: Number(e.target.value) || null }, "label_length_mm")
            }
          />
        </div>
      </div>

      {(showSenseSelect || showSpeedSelect) && (
        <div className={styles.fieldGrid2}>
          {showSenseSelect && (
            <div className={styles.fieldRow}>
              <label className={styles.fieldLabel} htmlFor="uprint-fbpl-sense">
                {t("uPrint.tdrj.sense")}
              </label>
              <select
                id="uprint-fbpl-sense"
                data-testid="fbpl-sense-select"
                className={styles.selectInput}
                value={effectiveSense}
                disabled={busy}
                onChange={(e) => onChange({ media_sense: e.target.value }, "media_sense")}
              >
                {visibleSenseValues.map((sense) => (
                  <option key={sense} value={sense}>
                    {MEDIA_SENSE_KEYS[sense] ? t(MEDIA_SENSE_KEYS[sense]) : sense}
                  </option>
                ))}
              </select>
            </div>
          )}
          {showSpeedSelect && (
            <div className={styles.fieldRow}>
              <label className={styles.fieldLabel} htmlFor="uprint-fbpl-speed">
                {t("uPrint.fbpl.speedIps")}
              </label>
              <select
                id="uprint-fbpl-speed"
                data-testid="fbpl-speed-select"
                className={styles.selectInput}
                value={settings.speed_ips ?? speedValues[0] ?? ""}
                disabled={busy}
                onChange={(e) => onChange({ speed_ips: e.target.value }, "speed_ips")}
              >
                {speedValues.map((sp) => (
                  <option key={sp} value={sp}>
                    {`${sp} ips`}
                  </option>
                ))}
              </select>
            </div>
          )}
        </div>
      )}

      {showGapBlock && (
        <div className={styles.fieldGrid2}>
          {gapField?.supported !== false && (
            <div className={styles.fieldRow}>
              <label className={styles.fieldLabel} htmlFor="uprint-fbpl-gap">
                {effectiveSense === "black_mark"
                  ? t("uPrint.tdrj.blackMarkMm")
                  : t("uPrint.tdrj.gapMm")}
              </label>
              <input
                id="uprint-fbpl-gap"
                type="number"
                step={gapField?.step ?? 0.1}
                min={gapField?.min ?? 0.1}
                max={gapField?.max ?? 25.4}
                className={styles.numberInput}
                value={settings.gap_mm ?? 2}
                disabled={busy}
                onChange={(e) => onChange({ gap_mm: Number(e.target.value) }, "gap_mm")}
              />
            </div>
          )}
          {gapOffsetField?.supported !== false && (
            <div className={styles.fieldRow}>
              <label className={styles.fieldLabel} htmlFor="uprint-fbpl-offset">
                {t("uPrint.tdrj.gapOffsetMm")}
              </label>
              <input
                id="uprint-fbpl-offset"
                type="number"
                step={gapOffsetField?.step ?? 0.1}
                min={gapOffsetField?.min ?? 0}
                max={gapOffsetField?.max ?? lMax}
                className={styles.numberInput}
                value={settings.gap_offset_mm ?? 0}
                disabled={busy}
                onChange={(e) =>
                  onChange({ gap_offset_mm: Number(e.target.value) }, "gap_offset_mm")
                }
              />
            </div>
          )}
        </div>
      )}

      {(showThermalSelect || showQualitySelect) && (
        <div className={styles.fieldGrid2}>
          {showThermalSelect && (
            <div className={styles.fieldRow}>
              <label className={styles.fieldLabel} htmlFor="uprint-fbpl-thermal">
                {t("uPrint.fbpl.thermalMode")}
              </label>
              <select
                id="uprint-fbpl-thermal"
                className={styles.selectInput}
                value={settings.thermal_mode ?? thermalValues[0] ?? "direct_thermal"}
                disabled={busy}
                onChange={(e) => onChange({ thermal_mode: e.target.value }, "thermal_mode")}
              >
                {thermalValues.map((val) => (
                  <option key={val} value={val}>
                    {THERMAL_MODE_KEYS[val] ? t(THERMAL_MODE_KEYS[val]) : val}
                  </option>
                ))}
              </select>
            </div>
          )}
          {showQualitySelect && (
            <div className={styles.fieldRow}>
              <label className={styles.fieldLabel} htmlFor="uprint-fbpl-quality">
                {t("uPrint.fbpl.quality")}
              </label>
              <select
                id="uprint-fbpl-quality"
                className={styles.selectInput}
                value={settings.fbpl_quality ?? qualityValues[0] ?? "standard"}
                disabled={busy}
                onChange={(e) => onChange({ fbpl_quality: e.target.value }, "fbpl_quality")}
              >
                {qualityValues.map((val) => (
                  <option key={val} value={val}>
                    {FBPL_QUALITY_KEYS[val] ? t(FBPL_QUALITY_KEYS[val]) : val}
                  </option>
                ))}
              </select>
            </div>
          )}
        </div>
      )}

      {showPostSelect && (
        <div className={styles.fieldRow}>
          <label className={styles.fieldLabel} htmlFor="uprint-fbpl-post">
            {t("uPrint.fbpl.postPrint")}
          </label>
          <select
            id="uprint-fbpl-post"
            data-testid="fbpl-post-print-select"
            className={styles.selectInput}
            value={effectivePost}
            disabled={busy}
            onChange={(e) => onChange({ post_print: e.target.value }, "post_print")}
          >
            {visiblePostValues.map((val) => (
              <option key={val} value={val}>
                {POST_PRINT_KEYS[val] ? t(POST_PRINT_KEYS[val]) : val}
              </option>
            ))}
          </select>
        </div>
      )}

      {cutterActive && fbplCutValues.length > 1 && (
        <div className={styles.fieldRow} data-testid="fbpl-cutter-schedule">
          <span className={styles.fieldLabel}>{t("uPrint.cut.label")}</span>
          <div className={modalStyles.cutCardGrid}>
            {fbplCutValues.map((cm) => {
              const labelKey =
                cm === "each_label"
                  ? "uPrint.cut.full"
                  : cm === "after_job"
                    ? "uPrint.cut.afterJob"
                    : "uPrint.cut.interval";
              return (
                <button
                  key={cm}
                  type="button"
                  className={`${modalStyles.cutCard} ${
                    settings.cut_mode === cm ? modalStyles.cutCardActive : ""
                  }`}
                  disabled={busy}
                  onClick={() =>
                    onChange(
                      {
                        cut_mode: cm,
                        cut_every_n: cm === "every_n" ? (settings.cut_every_n ?? 2) : null,
                      },
                      "cut_mode",
                    )
                  }
                >
                  <span className={modalStyles.cutArtBox}>
                    <CutModeGraphic styleId={cm} />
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
              max={cutEveryField?.max ?? 1000}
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
        </div>
      )}

      {effectivePost === "full_cutter" && fields.backfeed_after_cut?.supported && (
        <ToggleSwitch
          label={t("uPrint.fbpl.backfeed")}
          checked={settings.backfeed_after_cut}
          disabled={busy}
          testId="fbpl-backfeed-toggle"
          onChange={(checked) => onChange({ backfeed_after_cut: checked }, "backfeed_after_cut")}
        />
      )}

      {fields.rfid_media?.supported && (
        <ToggleSwitch
          label={t("uPrint.fbpl.rfid")}
          checked={settings.rfid_media}
          disabled={busy}
          testId="fbpl-rfid-toggle"
          onChange={handleRfidToggle}
        />
      )}

      {fields.rotate_180?.supported && (
        <ToggleSwitch
          label={t("uPrint.vendor.rotate180")}
          checked={settings.rotate_180}
          disabled={busy}
          testId="fbpl-rotate180-toggle"
          onChange={(checked) => onChange({ rotate_180: checked }, "rotate_180")}
        />
      )}
    </div>
  );
}
