import { useMemo, useState } from "react";
import { t } from "../../i18n/index.ts";
import type { MonoImageSettings, UnifiedDocument } from "../../model/index.ts";
import { supplyArt } from "../../shared-mono/index.ts";
import { NoticeBanner, ToggleSwitch } from "../../ui/index.ts";
import { PrintInfoPopover } from "./PrintInfoPopover.tsx";
import { UnifiedBrotherFbplVcFields } from "./UnifiedBrotherFbplVcFields.tsx";
import { UnifiedBrotherQlTdrjFields } from "./UnifiedBrotherQlTdrjFields.tsx";
import { UnifiedEpsonDieCutAlignmentFields } from "./UnifiedEpsonDieCutAlignmentFields.tsx";
import { UnifiedMonoConvertSection } from "./UnifiedMonoConvertSection.tsx";
import styles from "./UnifiedPrintDialog.module.css";
import { CutModeGraphic } from "./UnifiedPrintIcons.tsx";
import modalStyles from "./UnifiedPrintModals.module.css";
import { isEpsonPrePrintCutVisible } from "./unified-epson-precut.ts";
import {
  applyCutUiToSettingsSafe,
  asRecord,
  buildSupplyCatalogSafe,
  printCoordination,
  recommendationDifferencesSafe,
  toMonoCapabilities,
  toMonoSettings,
} from "./unified-mono-adapters.ts";
import { resolveCommonPrintOptionVisibility } from "./unified-print-diagnostics.ts";
import {
  isBicolorPrintActive,
  isVc500wAdapter,
  resolveActiveProfile,
} from "./unified-print-settings.ts";
import type {
  UnifiedPrintCapabilities,
  UnifiedPrintDraftSettings,
  UnifiedPrintNoticeError,
  UnifiedPrintPrinter,
} from "./unified-print-types.ts";
import { VendorAutoConfigControl } from "./VendorAutoConfigControl.tsx";

export interface VendorOptionsPanelProps {
  readonly doc: UnifiedDocument;
  readonly printer: UnifiedPrintPrinter | null;
  readonly capabilities: UnifiedPrintCapabilities | null;
  readonly loadingCapabilities: boolean;
  readonly capabilitiesError: string | UnifiedPrintNoticeError | null;
  readonly supplyCatalog: unknown;
  readonly settings: UnifiedPrintDraftSettings;
  readonly busy: boolean;
  readonly savingRollKind: boolean;
  readonly canUndoConfig: boolean;
  readonly onChange: (patch: Partial<UnifiedPrintDraftSettings>, changedField?: string) => void;
  readonly onConfirmRollKind?: (kind: "dk_2251_bicolor" | "dk_2205_mono") => void;
  readonly onAutoConfigure?: (source: string) => void;
  readonly onUndoConfig?: () => void;
  readonly onRetryCapabilities: () => void;
  readonly onMonoImageSettingsChange?: (next: MonoImageSettings) => void;
}

const MODE_LABEL_KEYS: Readonly<Record<string, string>> = {
  vivid: "print.mode.vivid",
  standard: "print.mode.standard",
  high_quality: "print.mode.high_quality",
  high_resolution: "print.mode.high_resolution",
  fast: "print.mode.fast",
  medium: "print.mode.medium",
  slow: "print.mode.slow",
};

const CUT_STYLE_KEYS: Readonly<Record<string, string>> = {
  full: "uPrint.cut.full",
  interval: "uPrint.cut.interval",
  half: "uPrint.cut.half",
  none: "uPrint.cut.none",
};

function formatMarginInput(value: number | null | undefined): string | number {
  if (typeof value !== "number" || !Number.isFinite(value)) return "";
  const rounded = Number(value.toFixed(2));
  return Object.is(rounded, -0) ? 0 : rounded;
}

function parseHexLuminance(hex: string): number {
  const raw = hex.trim().replace(/^#/, "");
  const full =
    raw.length === 3
      ? `${raw[0]}${raw[0]}${raw[1]}${raw[1]}${raw[2]}${raw[2]}`
      : raw.length >= 6
        ? raw.slice(0, 6)
        : "ffffff";
  const num = Number.parseInt(full, 16);
  if (Number.isNaN(num)) return 0.5;
  const r = (num >> 16) & 255;
  const g = (num >> 8) & 255;
  const b = num & 255;
  return (0.299 * r + 0.587 * g + 0.114 * b) / 255;
}

function SupplySwatchGraphic({
  capabilities,
}: {
  readonly capabilities: UnifiedPrintCapabilities | null;
}) {
  const look = useMemo(() => {
    try {
      const loaded = capabilities?.loaded_media ?? null;
      return supplyArt.lookFrom(loaded?.appearance ?? loaded);
    } catch {
      return null;
    }
  }, [capabilities]);
  const finish = typeof look?.tape?.finish === "string" ? look.tape.finish : "plain";
  const isClear = finish === "clear" || finish === "matte_clear";
  const bg = typeof look?.tape?.rgb === "string" && look.tape.rgb ? look.tape.rgb : "#ffffff";
  const bgLum = isClear ? 0.88 : parseHexLuminance(bg);
  const rawFg = typeof look?.text?.rgb === "string" && look.text.rgb ? look.text.rgb : "";
  const fg = rawFg || (bgLum < 0.45 ? "#f0f2f5" : "#242424");
  const fgLum = parseHexLuminance(fg);
  const lowContrast = Math.abs(fgLum - bgLum) < 0.28;
  const barStroke = lowContrast ? (bgLum < 0.45 ? "#e5e7eb" : "#4b5563") : undefined;
  const frameStroke = bgLum < 0.25 ? "#6b7280" : "#b8b8b8";
  return (
    <svg viewBox="0 0 44 22" aria-hidden="true" data-testid="supply-swatch-svg">
      {isClear && (
        <g opacity="0.55">
          <rect x="2" y="3" width="40" height="16" rx="2.5" fill="#ffffff" />
          <path
            d="M2 3h8v8H2zm16 0h8v8h-8zm16 0h8v8h-8zM10 11h8v8h-8zm16 0h8v8h-8z"
            fill="#d4d8df"
          />
        </g>
      )}
      <rect
        x="1"
        y="2"
        width="42"
        height="18"
        rx="3"
        fill={bg}
        fillOpacity={isClear ? 0.4 : 1}
        stroke={frameStroke}
        strokeWidth="1"
        strokeDasharray={isClear ? "2.5 1.8" : undefined}
      />
      <rect
        x="8"
        y="7.2"
        width="28"
        height="2.6"
        rx="1.1"
        fill={fg}
        stroke={barStroke}
        strokeWidth={lowContrast ? "1.1" : undefined}
        paintOrder={lowContrast ? "stroke" : undefined}
        data-swatch-bar="true"
      />
      <rect
        x="12"
        y="12.4"
        width="20"
        height="2.4"
        rx="1"
        fill={fg}
        fillOpacity={lowContrast ? 0.9 : 0.65}
        stroke={barStroke}
        strokeWidth={lowContrast ? "1" : undefined}
        paintOrder={lowContrast ? "stroke" : undefined}
        data-swatch-bar="true"
      />
    </svg>
  );
}

export function VendorOptionsPanel({
  doc,
  printer,
  capabilities,
  loadingCapabilities,
  capabilitiesError,
  supplyCatalog,
  settings,
  busy,
  savingRollKind,
  canUndoConfig,
  onChange,
  onConfirmRollKind,
  onAutoConfigure,
  onUndoConfig,
  onRetryCapabilities,
  onMonoImageSettingsChange,
}: VendorOptionsPanelProps) {
  const [moreOpen, setMoreOpen] = useState(false);

  const adapter = capabilities?.adapter || printer?.adapter || "";
  const fields = capabilities?.fields ?? {};
  const isVc500w = isVc500wAdapter(printer, capabilities);
  const bicolorActive = isBicolorPrintActive(doc, printer, capabilities);

  const supplyItems = useMemo(() => {
    if (adapter !== "brother_raster" && adapter !== "epson_labelworks") return [];
    return buildSupplyCatalogSafe(capabilities, supplyCatalog, printer);
  }, [adapter, capabilities, supplyCatalog, printer]);

  const cutCaps = useMemo(() => {
    if (!capabilities?.native) return null;
    if (adapter === "brother_vc500w" || adapter === "brother_fbpl" || adapter === "brother_tdrj") {
      return null;
    }
    if (fields.cut_mode?.supported === false) return null;
    try {
      return printCoordination.cutUiCapabilities(
        toMonoCapabilities(capabilities),
        toMonoSettings(settings),
      );
    } catch {
      return null;
    }
  }, [capabilities, adapter, fields.cut_mode?.supported, settings]);

  const cutUi = useMemo(() => {
    if (!cutCaps || !capabilities) return null;
    return printCoordination.cutUiFromSettings(
      toMonoSettings(settings),
      toMonoCapabilities(capabilities),
    );
  }, [cutCaps, settings, capabilities]);

  const endCutSupport = useMemo(() => {
    if (!capabilities || !cutUi) return null;
    try {
      return printCoordination.cutUiEndCutSupport(
        toMonoCapabilities(capabilities),
        cutUi.style,
        toMonoSettings(settings),
      );
    } catch {
      return null;
    }
  }, [capabilities, cutUi, settings]);

  const recDiffs = useMemo(
    () => recommendationDifferencesSafe(settings, capabilities),
    [settings, capabilities],
  );

  const activeProfile = useMemo(
    () => (capabilities?.native ? resolveActiveProfile(capabilities, settings) : null),
    [capabilities, settings],
  );

  if (!printer) return null;

  if (loadingCapabilities) {
    return (
      <div className={styles.sectionCard} data-testid="vendor-options-loading">
        <span className={styles.hintText}>{t("uPrint.loadingCaps")}</span>
      </div>
    );
  }

  if (capabilitiesError) {
    const errObj =
      typeof capabilitiesError === "string" ? { message: capabilitiesError } : capabilitiesError;
    return (
      <div className={styles.sectionCard} data-testid="vendor-options-error">
        <NoticeBanner
          tone="error"
          message={errObj.message}
          context={{
            deviceName: printer.name,
            category: errObj.category,
            http: errObj.http,
            occurredAt: errObj.occurredAt,
          }}
          actions={
            <button
              type="button"
              className={`${styles.btn} ${styles.btnSmall}`}
              onClick={onRetryCapabilities}
            >
              {t("uPrint.retry")}
            </button>
          }
        />
      </div>
    );
  }

  if (!capabilities?.native) {
    const rawCaps = asRecord(printer.capabilities);
    const formats = Array.isArray(rawCaps?.document_formats)
      ? rawCaps.document_formats.filter((f): f is string => typeof f === "string")
      : [];
    const formatLabels = formats
      .map((f) => (f === "application/pdf" ? "PDF" : f === "image/png" ? "PNG" : f))
      .join(" / ");
    return (
      <div className={styles.sectionCard} data-testid="vendor-ipp-panel">
        <div className={styles.sectionHeader}>
          <h3 className={styles.sectionTitle}>{t("uPrint.vendor.section")}</h3>
        </div>
        <div className={styles.fieldLabelRow}>
          <span className={styles.fieldLabel}>{t("uPrint.ipp.formatLabel")}</span>
          <span className={styles.chip}>{formatLabels || t("uPrint.ipp.noFormat")}</span>
        </div>
      </div>
    );
  }

  const showMode =
    adapter !== "brother_fbpl" &&
    fields.mode?.supported !== false &&
    Array.isArray(fields.mode?.values) &&
    fields.mode.values.length > 0;
  const rawModeValues = showMode
    ? (fields.mode?.values ?? []).filter((v): v is string => typeof v === "string")
    : [];
  const bicolorModes =
    bicolorActive && Array.isArray(fields.two_color_modes?.values)
      ? fields.two_color_modes.values.filter((v): v is string => typeof v === "string")
      : null;
  const modeValues = bicolorModes && bicolorModes.length > 0 ? bicolorModes : rawModeValues;

  const loadedMediaType =
    typeof capabilities.loaded_media?.media_type === "number"
      ? (capabilities.loaded_media.media_type as number)
      : null;
  const supplyMismatch =
    loadedMediaType !== null &&
    settings.expected_media_type !== null &&
    loadedMediaType !== settings.expected_media_type;

  const commonVisibility = resolveCommonPrintOptionVisibility({ doc, printer, capabilities });
  const { showDensity, showMirror, showReverse, showCollate } = commonVisibility;

  const isQlAdapter = adapter === "brother_ql" || adapter === "brother_ql2";
  const isQlDieCut =
    isQlAdapter &&
    activeProfile?.media_shape !== "continuous" &&
    activeProfile?.label_length_mm != null;
  const qlContMarginRange =
    isQlAdapter &&
    typeof fields.margin_mm?.continuous_min === "number" &&
    typeof fields.margin_mm?.continuous_max === "number" &&
    fields.margin_mm.continuous_max > fields.margin_mm.continuous_min
      ? { min: fields.margin_mm.continuous_min, max: fields.margin_mm.continuous_max }
      : null;

  const showMarginInMore =
    !isVc500w &&
    adapter !== "brother_tdrj" &&
    adapter !== "brother_fbpl" &&
    adapter !== "epson_labelworks" &&
    !isQlDieCut &&
    (Boolean(fields.margin_mm?.supported) || Boolean(qlContMarginRange));
  const hasMoreControls = showMarginInMore || showMirror || showReverse || showCollate;

  const applyCutUi = (nextStyle: "full" | "interval" | "half" | "none", nextEndCut: boolean) => {
    const updated = applyCutUiToSettingsSafe(settings, capabilities, {
      style: nextStyle,
      endCut: nextEndCut,
    });
    onChange(updated, "cut_mode");
  };

  return (
    <div className={styles.sectionCard} data-testid={`vendor-options-${adapter}`}>
      <div className={styles.sectionHeader}>
        <div className={styles.inlineRow}>
          <h3 className={styles.sectionTitle}>{t("uPrint.vendor.section")}</h3>
          {capabilities.persistent_settings_note && (
            <PrintInfoPopover
              text={capabilities.persistent_settings_note}
              testId="vendor-persistent-note-btn"
            />
          )}
        </div>
        <div className={styles.inlineRow}>
          {canUndoConfig && onUndoConfig && (
            <button
              type="button"
              className={styles.linkBtn}
              disabled={busy}
              data-testid="auto-config-undo-btn"
              onClick={onUndoConfig}
            >
              {t("uPrint.vendor.cfgUndo")}
            </button>
          )}
          <VendorAutoConfigControl
            capabilities={capabilities}
            busy={busy}
            onAutoConfigure={onAutoConfigure}
          />
        </div>
      </div>

      {(adapter === "brother_raster" || adapter === "epson_labelworks") &&
        fields.expected_media_type?.supported !== false &&
        Array.isArray(fields.expected_media_type?.values) &&
        fields.expected_media_type.values.length > 0 && (
          <div className={styles.fieldRow} data-testid="vendor-supply-select">
            <label className={styles.fieldLabel} htmlFor="uprint-supply-select">
              {t("uPrint.vendor.supply")}
            </label>
            <div className={modalStyles.supplyPreviewRow}>
              <span className={modalStyles.supplyArtBox}>
                <SupplySwatchGraphic capabilities={capabilities} />
              </span>
              <select
                id="uprint-supply-select"
                className={styles.selectInput}
                value={
                  settings.expected_media_type === null ? "" : String(settings.expected_media_type)
                }
                disabled={busy}
                onChange={(e) => {
                  const val = e.target.value;
                  onChange(
                    { expected_media_type: val === "" ? null : Number(val) },
                    "expected_media_type",
                  );
                }}
              >
                <option value="">{t("uPrint.vendor.supplyAuto")}</option>
                {(fields.expected_media_type.values as readonly Record<string, unknown>[]).map(
                  (item) => {
                    const num = Number(item.value);
                    const catalogMatch = supplyItems.find((s) => s.expectedMediaType === num);
                    const label =
                      catalogMatch?.triggerLabel ||
                      (typeof item.label === "string" ? item.label : String(num));
                    return (
                      <option key={num} value={String(num)}>
                        {label}
                      </option>
                    );
                  },
                )}
              </select>
            </div>
            {supplyMismatch && (
              <NoticeBanner
                compact
                tone="warning"
                message={t("uPrint.vendor.supplyMismatch")}
                context={{ deviceName: printer.name, category: "media_mismatch" }}
                actions={
                  <button
                    type="button"
                    className={styles.linkBtn}
                    onClick={() => onChange({ expected_media_type: null }, "expected_media_type")}
                  >
                    {t("uPrint.vendor.supplyFixAuto")}
                  </button>
                }
              />
            )}
          </div>
        )}

      {modeValues.length > 1 && (
        <div className={styles.fieldRow} data-testid="vendor-mode-field">
          <span className={styles.fieldLabel}>{t("uPrint.vendor.mode")}</span>
          <div className={styles.segmented}>
            {modeValues.map((modeId) => {
              const modeEntry = capabilities.modes.find((m) => m.id === modeId);
              const activeMode =
                settings.mode === "default"
                  ? String(capabilities.default_settings?.mode ?? modeValues[0])
                  : settings.mode;
              const entryLabel = typeof modeEntry?.label === "string" ? modeEntry.label : "";
              const modeKey = MODE_LABEL_KEYS[modeId];
              const label = entryLabel || (modeKey ? t(modeKey) : modeId);
              return (
                <button
                  key={modeId}
                  type="button"
                  data-testid={`vendor-mode-${modeId}`}
                  className={`${styles.segBtn} ${activeMode === modeId ? styles.segBtnActive : ""}`}
                  disabled={busy}
                  onClick={() => onChange({ mode: modeId }, "mode")}
                >
                  {label}
                </button>
              );
            })}
          </div>
        </div>
      )}

      {showDensity && (
        <div className={styles.fieldRow} data-testid="vendor-density-field">
          <div className={styles.fieldLabelRow}>
            <span className={styles.fieldLabel}>{t("uPrint.vendor.density")}</span>
            <span className={styles.sliderVal}>
              {settings.density ?? Number(capabilities.default_settings?.density ?? 0)}
            </span>
          </div>
          <input
            type="range"
            min={fields.density?.min ?? -5}
            max={fields.density?.max ?? 5}
            step={fields.density?.step ?? 1}
            className={styles.rangeInput}
            value={settings.density ?? Number(capabilities.default_settings?.density ?? 0)}
            disabled={busy}
            data-testid="vendor-density-slider"
            onChange={(e) => onChange({ density: Number(e.target.value) }, "density")}
          />
        </div>
      )}

      <UnifiedBrotherQlTdrjFields
        doc={doc}
        printer={printer}
        capabilities={capabilities}
        settings={settings}
        busy={busy}
        savingRollKind={savingRollKind}
        onChange={onChange}
        onConfirmRollKind={onConfirmRollKind}
      />

      <UnifiedBrotherFbplVcFields
        capabilities={capabilities}
        settings={settings}
        busy={busy}
        onChange={onChange}
      />

      <UnifiedEpsonDieCutAlignmentFields
        capabilities={capabilities}
        settings={settings}
        busy={busy}
        onChange={onChange}
      />

      {cutCaps && cutUi && (
        <div className={styles.fieldRow} data-testid="vendor-cut-controls">
          <span className={styles.fieldLabel}>{t("uPrint.cut.label")}</span>
          <div className={modalStyles.cutCardGrid}>
            {cutCaps.styles.map((styleId) => (
              <button
                key={styleId}
                type="button"
                data-testid={`cut-style-${styleId}`}
                className={`${modalStyles.cutCard} ${
                  cutUi.style === styleId ? modalStyles.cutCardActive : ""
                }`}
                disabled={busy || settings.drop_stop}
                onClick={() => applyCutUi(styleId, cutUi.endCut)}
              >
                <span className={modalStyles.cutArtBox}>
                  <CutModeGraphic styleId={styleId} />
                </span>
                <span>{t(CUT_STYLE_KEYS[styleId] ?? styleId)}</span>
              </button>
            ))}
          </div>

          {cutUi.style === "interval" && (
            <div className={styles.fieldRow}>
              <div className={styles.fieldLabelRow}>
                <label className={styles.fieldLabel} htmlFor="uprint-cut-every-n">
                  {t("uPrint.cut.everyN")}
                </label>
                {settings.cut_first_group_n != null && (
                  <span className={`${styles.chip} ${styles.chipAccent}`}>
                    {t("uPrint.cut.firstGroup", { n: settings.cut_first_group_n })}
                  </span>
                )}
              </div>
              <input
                id="uprint-cut-every-n"
                data-testid="cut-every-n-input"
                type="number"
                min={fields.cut_every_n?.min ?? 1}
                max={fields.cut_every_n?.max ?? 1000}
                step={fields.cut_every_n?.step ?? 1}
                className={styles.numberInput}
                value={settings.cut_every_n ?? 2}
                disabled={busy}
                onChange={(e) =>
                  onChange(
                    {
                      cut_every_n: Math.max(
                        fields.cut_every_n?.min ?? 1,
                        Math.min(
                          fields.cut_every_n?.max ?? 1000,
                          Math.round(Number(e.target.value) || 1),
                        ),
                      ),
                    },
                    "cut_every_n",
                  )
                }
              />
            </div>
          )}

          {endCutSupport?.canToggle && (
            <ToggleSwitch
              label={t("uPrint.cut.endCut")}
              checked={cutUi.endCut}
              disabled={busy || settings.drop_stop}
              testId="cut-end-toggle"
              onChange={(checked) => applyCutUi(cutUi.style, checked)}
            />
          )}

          {isEpsonPrePrintCutVisible(capabilities, settings) && (
            <ToggleSwitch
              label={t("uPrint.cut.prePrintCut")}
              tooltip={t("uPrint.cut.prePrintCutTip")}
              checked={settings.pre_print_cut}
              disabled={busy}
              testId="epson-pre-print-cut-toggle"
              onChange={(checked) => onChange({ pre_print_cut: checked }, "pre_print_cut")}
            />
          )}

          {adapter === "brother_raster" && fields.special_tape_no_cut?.supported && (
            <ToggleSwitch
              label={t("uPrint.cut.specialNoCut")}
              checked={settings.special_tape_no_cut}
              disabled={busy}
              testId="brother-special-no-cut-toggle"
              onChange={(checked) =>
                onChange({ special_tape_no_cut: checked }, "special_tape_no_cut")
              }
            />
          )}

          {adapter === "epson_labelworks" && fields.half_cut_error_detection?.supported && (
            <ToggleSwitch
              label={t("uPrint.cut.halfErrDetect")}
              checked={settings.half_cut_error_detection}
              disabled={busy || !settings.half_cut}
              testId="epson-half-cut-err-toggle"
              onChange={(checked) =>
                onChange({ half_cut_error_detection: checked }, "half_cut_error_detection")
              }
            />
          )}

          {adapter === "epson_labelworks" && fields.drop_stop?.supported && (
            <ToggleSwitch
              label={t("uPrint.cut.dropStop")}
              checked={settings.drop_stop}
              disabled={busy}
              testId="epson-drop-stop-toggle"
              onChange={(checked) => onChange({ drop_stop: checked }, "drop_stop")}
            />
          )}
        </div>
      )}

      {recDiffs.length > 0 && capabilities.recommendations?.requires_ack_if_overridden && (
        <ToggleSwitch
          label={t("uPrint.vendor.ackOverride")}
          checked={settings.acknowledge_media_recommendations}
          disabled={busy}
          testId="ack-media-rec-toggle"
          onChange={(checked) =>
            onChange(
              { acknowledge_media_recommendations: checked },
              "acknowledge_media_recommendations",
            )
          }
        />
      )}

      {hasMoreControls && (
        <div className={styles.fieldRow}>
          <button
            type="button"
            className={styles.foldHeader}
            aria-expanded={moreOpen}
            data-testid="vendor-more-toggle"
            onClick={() => setMoreOpen((v) => !v)}
          >
            <span>{t("uPrint.moreSettings")}</span>
            <span className={styles.hintText}>
              {moreOpen ? t("uPrint.closeSettings") : t("uPrint.openSettings")}
            </span>
          </button>

          {moreOpen && (
            <div className={styles.fieldRow} data-testid="vendor-more-content">
              {showMarginInMore && (
                <div className={styles.fieldRow}>
                  <label className={styles.fieldLabel} htmlFor="uprint-margin-mm">
                    {t("uPrint.vendor.marginMm")}
                  </label>
                  <input
                    id="uprint-margin-mm"
                    type="number"
                    min={qlContMarginRange ? qlContMarginRange.min : (fields.margin_mm?.min ?? 0)}
                    max={qlContMarginRange ? qlContMarginRange.max : (fields.margin_mm?.max ?? 127)}
                    step={fields.margin_mm?.step ?? 0.5}
                    className={styles.numberInput}
                    value={formatMarginInput(settings.margin_mm)}
                    disabled={busy}
                    onChange={(e) => {
                      const raw = e.target.value.trim();
                      onChange({ margin_mm: raw === "" ? null : Number(raw) }, "margin_mm");
                    }}
                  />
                </div>
              )}
              {showMirror && (
                <ToggleSwitch
                  label={t("uPrint.vendor.mirror")}
                  checked={settings.mirror}
                  disabled={busy}
                  testId="vendor-mirror-toggle"
                  onChange={(checked) => onChange({ mirror: checked }, "mirror")}
                />
              )}
              {showReverse && (
                <ToggleSwitch
                  label={t("uPrint.vendor.reverseOrder")}
                  checked={settings.reverse_order}
                  disabled={busy}
                  testId="vendor-reverse-toggle"
                  onChange={(checked) => onChange({ reverse_order: checked }, "reverse_order")}
                />
              )}
              {showCollate && (
                <ToggleSwitch
                  label={t("uPrint.vendor.collate")}
                  checked={settings.collate}
                  disabled={busy}
                  testId="vendor-collate-toggle"
                  onChange={(checked) => onChange({ collate: checked }, "collate")}
                />
              )}
            </div>
          )}
        </div>
      )}

      {doc.color_mode === "monochrome" && onMonoImageSettingsChange && (
        <UnifiedMonoConvertSection
          value={doc.image_settings}
          busy={busy}
          onChange={onMonoImageSettingsChange}
        />
      )}
    </div>
  );
}
