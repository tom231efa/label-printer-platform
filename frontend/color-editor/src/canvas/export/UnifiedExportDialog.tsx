import {
  useCallback,
  useEffect,
  useId,
  useMemo,
  useRef,
  useState,
  useSyncExternalStore,
} from "react";
import { t } from "../../i18n/index.ts";
import {
  isEffectivelyVisible,
  type LabelShapeProfileLike,
  resolveEffectiveLabelShape,
  type UnifiedDocument,
} from "../../model/index.ts";
import type { PrintCapabilities, PrintModeProfile } from "../../shared-mono/index.ts";
import {
  type EffectiveBarcodeMetricInput,
  getAllBarcodeBitmapMetrics,
  getBarcodeMetricsRevision,
  getFontLoadRevision,
  hasDynamicBarcodeContent,
  resolveEffectiveDocumentLayout,
  subscribeBarcodeMetricsRevision,
  subscribeFontLoadRevision,
} from "../../store/index.ts";
import { Icon, IconButton, type IconName, NoticeBanner, ToggleSwitch } from "../../ui/index.ts";
import { hasRenderableLabelShape } from "./label-shape-export.ts";
import type {
  UnifiedBatchPlanInput,
  UnifiedExportDialogOptions,
  UnifiedExportFormat,
  UnifiedExportServices,
  UnifiedPageDataContext,
} from "./types.ts";
import styles from "./UnifiedExportDialog.module.css";
import { computeUnifiedExportPreviewSummary } from "./unified-export-summary.ts";
import { exportUnifiedJson, exportUnifiedPdf, exportUnifiedPng } from "./unified-exporter.ts";
import {
  buildSingleRecordPrintPlan,
  formatUnifiedDeviceResolutionLabel,
  resolveUnifiedPrintPlan,
} from "./unified-geometry.ts";
import {
  resolveExportRecordLayout,
  resolveUnifiedExportTargetContext,
} from "./unified-record-layout.ts";

export interface UnifiedExportDialogProps {
  readonly open: boolean;
  readonly document: UnifiedDocument;
  readonly title?: string;
  readonly initialFormat?: UnifiedExportFormat;
  readonly selectedIds?: readonly string[];
  readonly deviceProfile?: PrintModeProfile | null;
  readonly capabilities?: PrintCapabilities | null;
  readonly settingsMarginMm?: number | null;
  readonly planInput?: UnifiedBatchPlanInput;
  readonly dataContext?: UnifiedPageDataContext;
  readonly services?: UnifiedExportServices;
  readonly onExport?: (
    options: UnifiedExportDialogOptions,
  ) =>
    | Promise<{ readonly warnings?: readonly string[] } | undefined>
    | Promise<void>
    | { readonly warnings?: readonly string[] }
    | undefined
    | void;
  readonly onClose: () => void;
}

const FORMAT_TABS: readonly {
  readonly format: UnifiedExportFormat;
  readonly icon: IconName;
  readonly labelKey: string;
}[] = [
  { format: "png", icon: "image", labelKey: "uExport.format.png" },
  { format: "pdf", icon: "document", labelKey: "uExport.format.pdf" },
  { format: "json", icon: "save", labelKey: "uExport.format.json" },
];

function formatMmValue(mm: number): string {
  const rounded = Number(mm.toFixed(1));
  return String(Object.is(rounded, -0) ? 0 : rounded);
}

export function UnifiedExportDialog({
  open,
  document: doc,
  title,
  initialFormat = "png",
  selectedIds = [],
  deviceProfile = null,
  capabilities = null,
  settingsMarginMm = null,
  planInput,
  dataContext,
  services,
  onExport,
  onClose,
}: UnifiedExportDialogProps) {
  const titleId = useId();
  const [format, setFormat] = useState<UnifiedExportFormat>(initialFormat);
  const [selectedOnly, setSelectedOnly] = useState(false);
  const [useDeviceResolution, setUseDeviceResolution] = useState(Boolean(deviceProfile));
  const [includeBleed, setIncludeBleed] = useState(true);
  const [bicolorDither, setBicolorDither] = useState(false);
  const [clipToShape, setClipToShape] = useState(true);
  const [drawOutline, setDrawOutline] = useState(false);
  const [busy, setBusy] = useState(false);
  const [errorText, setErrorText] = useState<string | null>(null);
  const [exportWarnings, setExportWarnings] = useState<readonly string[]>([]);
  const [resolvedBarcodeMetrics, setResolvedBarcodeMetrics] = useState<{
    readonly key: string;
    readonly metrics: ReadonlyMap<string, EffectiveBarcodeMetricInput>;
  } | null>(null);
  const fontLoadTick = useSyncExternalStore(
    subscribeFontLoadRevision,
    getFontLoadRevision,
    getFontLoadRevision,
  );
  const barcodeMetricsTick = useSyncExternalStore(
    subscribeBarcodeMetricsRevision,
    getBarcodeMetricsRevision,
    getBarcodeMetricsRevision,
  );

  const visibleSelectedIds = useMemo(() => {
    const idSet = new Set(selectedIds);
    return doc.objects
      .filter((obj) => idSet.has(obj.id) && isEffectivelyVisible(doc, obj))
      .map((obj) => obj.id);
  }, [doc, selectedIds]);

  const effectiveShape = useMemo(
    () =>
      resolveEffectiveLabelShape({
        profile: (deviceProfile ?? null) as unknown as LabelShapeProfileLike | null,
        documentShape: doc.canvas.label_shape,
      }).shape,
    [deviceProfile, doc.canvas.label_shape],
  );

  const hasSelection = visibleSelectedIds.length > 0;
  const hasDeviceProfile = Boolean(deviceProfile);
  const hasBleed = doc.color_mode === "full_color" && doc.canvas.bleed_mm > 0;
  const isBicolor = doc.color_mode === "bicolor_black_red";
  const hasDeviceProfileRef = useRef(hasDeviceProfile);
  hasDeviceProfileRef.current = hasDeviceProfile;

  useEffect(() => {
    if (!open) return;
    setFormat(initialFormat);
    setSelectedOnly(false);
    setUseDeviceResolution(hasDeviceProfileRef.current);
    setIncludeBleed(true);
    setBicolorDither(false);
    setClipToShape(true);
    setDrawOutline(false);
    setErrorText(null);
    setExportWarnings([]);
  }, [open, initialFormat]);

  useEffect(() => {
    if (!open) return;
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape" && !busy) {
        event.preventDefault();
        onClose();
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [open, busy, onClose]);

  const effectiveSelectedOnly = format === "png" && hasSelection && selectedOnly;
  const effectiveUseDeviceRes = format !== "json" && hasDeviceProfile && useDeviceResolution;
  const effectiveIncludeBleed =
    format !== "json" && hasBleed && !effectiveSelectedOnly && includeBleed;
  const effectiveBicolorDither = format !== "json" && isBicolor && bicolorDither;
  const showShapeOptions =
    format !== "json" && !effectiveSelectedOnly && hasRenderableLabelShape(effectiveShape);
  const effectiveClipToShape = showShapeOptions && clipToShape;
  const effectiveDrawOutline = showShapeOptions && drawOutline;

  const summaryTargetCtx = useMemo(() => {
    if (!open || format === "json") return null;
    return resolveUnifiedExportTargetContext(doc, {
      useDeviceResolution: effectiveUseDeviceRes,
      selectedOnly: effectiveSelectedOnly,
      baseTarget: {
        profile: deviceProfile,
        capabilities,
        settingsMarginMm,
        includeBleed: effectiveIncludeBleed,
      },
    });
  }, [
    open,
    format,
    doc,
    effectiveUseDeviceRes,
    effectiveSelectedOnly,
    deviceProfile,
    capabilities,
    settingsMarginMm,
    effectiveIncludeBleed,
  ]);

  const targetBarcodeFetchKey = useMemo(() => {
    if (!summaryTargetCtx) return "";
    return `${String(summaryTargetCtx.targetHeadDpi)}x${String(summaryTargetCtx.targetFeedDpi)}:${String(dataContext?.index ?? 0)}:${JSON.stringify(dataContext?.row ?? null)}`;
  }, [summaryTargetCtx, dataContext?.index, dataContext?.row]);

  useEffect(() => {
    if (!open || format === "json" || !summaryTargetCtx) return;
    if (!services?.generateBarcode && !services?.api) return;
    void barcodeMetricsTick;
    const liveMetrics = getAllBarcodeBitmapMetrics();
    const needsFetch = doc.objects.some((obj) => {
      if (obj.type !== "barcode" || obj.table_group || !isEffectivelyVisible(doc, obj)) {
        return false;
      }
      const cached = liveMetrics.get(obj.id);
      if (!cached) return true;
      if (obj.size_mode === "mm" && cached.headDpi !== summaryTargetCtx.targetHeadDpi) return true;
      if (hasDynamicBarcodeContent(obj)) return true;
      return false;
    });
    if (!needsFetch) return;
    let cancelled = false;
    const { dataContext: singleCtx } = buildSingleRecordPrintPlan(doc, dataContext);
    void resolveExportRecordLayout(doc, summaryTargetCtx.wholePageTarget, singleCtx, services, {
      allowAutoLength: false,
    })
      .then((res) => {
        if (cancelled || res.preloadedBarcodes.size === 0) return;
        const map = new Map<string, EffectiveBarcodeMetricInput>();
        for (const [id, entry] of res.preloadedBarcodes) {
          map.set(id, {
            widthPx: entry.widthPx,
            heightPx: entry.heightPx,
            effectiveScale: entry.effectiveScale,
            headDpi: entry.headDpi,
            feedDpi: entry.feedDpi,
          });
        }
        setResolvedBarcodeMetrics({ key: targetBarcodeFetchKey, metrics: map });
      })
      .catch(() => {
        // Ignore transient barcode fetch errors while previewing export summary.
      });
    return () => {
      cancelled = true;
    };
  }, [
    open,
    format,
    doc,
    summaryTargetCtx,
    targetBarcodeFetchKey,
    dataContext,
    services,
    barcodeMetricsTick,
  ]);

  const previewSummary = useMemo(() => {
    if (!open || format === "json") return null;
    void fontLoadTick;
    void barcodeMetricsTick;
    const liveMetrics = getAllBarcodeBitmapMetrics();
    let mergedMetrics: ReadonlyMap<string, EffectiveBarcodeMetricInput> = liveMetrics;
    if (resolvedBarcodeMetrics && resolvedBarcodeMetrics.key === targetBarcodeFetchKey) {
      const combined = new Map<string, EffectiveBarcodeMetricInput>(liveMetrics);
      for (const [id, m] of resolvedBarcodeMetrics.metrics) {
        combined.set(id, m);
      }
      mergedMetrics = combined;
    }
    try {
      return computeUnifiedExportPreviewSummary({
        doc,
        selectedOnly: effectiveSelectedOnly,
        selectedIds: visibleSelectedIds,
        useDeviceResolution: effectiveUseDeviceRes,
        includeBleed: effectiveIncludeBleed,
        deviceProfile,
        capabilities,
        settingsMarginMm,
        dataContext,
        services,
        barcodeMetricsById: mergedMetrics,
      });
    } catch {
      return null;
    }
  }, [
    open,
    format,
    effectiveSelectedOnly,
    effectiveUseDeviceRes,
    effectiveIncludeBleed,
    doc,
    dataContext,
    services,
    visibleSelectedIds,
    deviceProfile,
    capabilities,
    settingsMarginMm,
    fontLoadTick,
    barcodeMetricsTick,
    resolvedBarcodeMetrics,
    targetBarcodeFetchKey,
  ]);

  const jsonFallbackCanvas = useMemo(() => {
    if (!open || format !== "json") return doc.canvas;
    void fontLoadTick;
    void barcodeMetricsTick;
    return resolveEffectiveDocumentLayout(doc, {
      capabilities,
      profile: deviceProfile,
      settingsMarginMm,
      row: dataContext?.row ?? {},
      sequence: dataContext?.sequence !== undefined ? dataContext.sequence : doc.sequence,
      index: dataContext?.index ?? 0,
      ...(dataContext?.now ? { now: dataContext.now } : {}),
      barcodeMetricsById: getAllBarcodeBitmapMetrics(),
      layoutDpi: doc.canvas.dpi,
    }).effectiveDocument.canvas;
  }, [
    open,
    format,
    doc,
    capabilities,
    deviceProfile,
    settingsMarginMm,
    dataContext,
    fontLoadTick,
    barcodeMetricsTick,
  ]);

  const pdfPageCount = useMemo(() => {
    if (!open || format !== "pdf") return 1;
    try {
      return Math.max(1, resolveUnifiedPrintPlan(doc, planInput).totalSourcePages);
    } catch {
      return 1;
    }
  }, [open, format, doc, planInput]);

  const deviceResLabel = useMemo(
    () => formatUnifiedDeviceResolutionLabel(deviceProfile),
    [deviceProfile],
  );

  const handleConfirm = useCallback(async () => {
    if (busy) return;
    setBusy(true);
    setErrorText(null);
    setExportWarnings([]);
    const options: UnifiedExportDialogOptions = {
      format,
      selectedOnly: effectiveSelectedOnly,
      useDeviceResolution: effectiveUseDeviceRes,
      includeBleed: effectiveIncludeBleed,
      bicolorDither: effectiveBicolorDither,
      ...(showShapeOptions
        ? { clipToShape: effectiveClipToShape, drawOutline: effectiveDrawOutline }
        : {}),
    };
    try {
      let returnedWarnings: readonly string[] = [];
      if (onExport) {
        const res = await onExport(options);
        if (res && Array.isArray(res.warnings)) {
          returnedWarnings = res.warnings;
        }
      } else if (format === "json") {
        exportUnifiedJson(doc, { title, download: true });
      } else if (format === "png") {
        const res = await exportUnifiedPng(doc, {
          title,
          selectedOnly: effectiveSelectedOnly,
          selectedIds: visibleSelectedIds,
          useDeviceResolution: effectiveUseDeviceRes,
          ...(showShapeOptions && (effectiveClipToShape || effectiveDrawOutline)
            ? {
                clipToShape: effectiveClipToShape,
                drawOutline: effectiveDrawOutline,
                labelShape: effectiveShape,
              }
            : {}),
          targetSpec: {
            profile: deviceProfile,
            capabilities,
            settingsMarginMm,
            includeBleed: effectiveIncludeBleed,
            bicolorMode: isBicolor ? (effectiveBicolorDither ? "dither" : undefined) : undefined,
          },
          dataContext,
          services,
          download: true,
        });
        returnedWarnings = res.warnings;
      } else {
        if (!services) {
          throw new Error("PDF_EXPORT_SERVICE_REQUIRED");
        }
        const res = await exportUnifiedPdf(doc, {
          title,
          useDeviceResolution: effectiveUseDeviceRes,
          ...(showShapeOptions
            ? {
                clipToShape: effectiveClipToShape,
                drawOutline: effectiveDrawOutline,
                labelShape: effectiveShape,
              }
            : {}),
          planInput,
          targetSpec: {
            profile: deviceProfile,
            capabilities,
            settingsMarginMm,
            includeBleed: effectiveIncludeBleed,
            bicolorMode: isBicolor ? (effectiveBicolorDither ? "dither" : undefined) : undefined,
          },
          services,
          download: true,
        });
        returnedWarnings = res.warnings;
      }
      const uniqueWarnings = [
        ...new Set(returnedWarnings.map((w) => w.trim()).filter((w) => w.length > 0)),
      ];
      if (uniqueWarnings.length > 0) {
        setExportWarnings(uniqueWarnings);
        return;
      }
      onClose();
    } catch (error) {
      const detail = error instanceof Error && error.message ? error.message : t("uExport.failed");
      setErrorText(detail);
    } finally {
      setBusy(false);
    }
  }, [
    busy,
    format,
    effectiveSelectedOnly,
    effectiveUseDeviceRes,
    effectiveIncludeBleed,
    effectiveBicolorDither,
    showShapeOptions,
    effectiveClipToShape,
    effectiveDrawOutline,
    effectiveShape,
    onExport,
    doc,
    title,
    visibleSelectedIds,
    deviceProfile,
    capabilities,
    settingsMarginMm,
    isBicolor,
    dataContext,
    services,
    planInput,
    onClose,
  ]);

  if (!open) return null;

  const confirmLabelKey =
    format === "png"
      ? "uExport.confirmPng"
      : format === "pdf"
        ? "uExport.confirmPdf"
        : "uExport.confirmJson";

  const pdfNoteKey =
    doc.color_mode === "monochrome"
      ? "uExport.pdfMonoNote"
      : doc.color_mode === "bicolor_black_red"
        ? "uExport.pdfBicolorNote"
        : "uExport.pdfColorNote";

  const showOptionsCard =
    format !== "json" &&
    ((format === "png" && hasSelection) ||
      showShapeOptions ||
      hasDeviceProfile ||
      (hasBleed && !effectiveSelectedOnly) ||
      isBicolor);

  return (
    <div className={styles.backdrop} data-testid="unified-export-dialog">
      <button
        type="button"
        className={styles.backdropDismiss}
        aria-label={t("uExport.close")}
        disabled={busy}
        onClick={onClose}
      />
      <div role="dialog" aria-modal="true" aria-labelledby={titleId} className={styles.dialog}>
        <header className={styles.header}>
          <div className={styles.titleRow}>
            <Icon name="saveAs" size={18} />
            <h2 id={titleId} className={styles.title}>
              {t("uExport.title")}
            </h2>
          </div>
          <IconButton
            icon="close"
            label={t("uExport.close")}
            size="compact"
            disabled={busy}
            onClick={onClose}
          />
        </header>

        <div className={styles.body}>
          <div className={styles.formatSection}>
            <span className={styles.sectionLabel}>{t("uExport.formatLabel")}</span>
            <div className={styles.formatTabs} role="tablist" aria-label={t("uExport.formatLabel")}>
              {FORMAT_TABS.map((tab) => {
                const active = format === tab.format;
                return (
                  <button
                    key={tab.format}
                    type="button"
                    role="tab"
                    aria-selected={active}
                    disabled={busy}
                    data-testid={`export-format-${tab.format}`}
                    className={`${styles.formatTab} ${active ? styles.formatTabActive : ""}`}
                    onClick={() => {
                      setFormat(tab.format);
                      setErrorText(null);
                      setExportWarnings([]);
                    }}
                  >
                    <Icon name={tab.icon} size={15} />
                    <span>{t(tab.labelKey)}</span>
                  </button>
                );
              })}
            </div>
          </div>

          <div className={styles.metaBar}>
            <span className={`${styles.metaChip} ${styles.metaChipAccent}`}>
              {t(`uExport.mode.${doc.color_mode}`)}
            </span>
            <span className={styles.metaChip} data-testid="export-size-summary">
              {t("uExport.sizeSummary", {
                width: formatMmValue(previewSummary?.widthMm ?? jsonFallbackCanvas.width_mm),
                height: formatMmValue(previewSummary?.heightMm ?? jsonFallbackCanvas.height_mm),
              })}
            </span>
            {previewSummary && (
              <span className={styles.metaChip} data-testid="export-pixel-summary">
                {t("uExport.pxSummary", {
                  width: previewSummary.widthPx,
                  height: previewSummary.heightPx,
                })}
              </span>
            )}
            {format === "pdf" && (
              <span className={styles.metaChip} data-testid="export-pdf-pages">
                {t("uExport.pageCount", { count: pdfPageCount })}
              </span>
            )}
          </div>

          {showOptionsCard && (
            <div className={styles.optionsCard}>
              {format === "png" && hasSelection && (
                <div className={styles.optionRow}>
                  <ToggleSwitch
                    label={t("uExport.option.selectedOnly")}
                    checked={selectedOnly}
                    disabled={busy}
                    testId="export-toggle-selected-only"
                    onChange={setSelectedOnly}
                  />
                  <span className={styles.optionBadge}>
                    {t("uExport.option.selectedHint", { count: visibleSelectedIds.length })}
                  </span>
                </div>
              )}

              {hasDeviceProfile && (
                <div className={styles.optionRow}>
                  <ToggleSwitch
                    label={t("uExport.option.deviceRes")}
                    checked={useDeviceResolution}
                    disabled={busy}
                    testId="export-toggle-device-res"
                    onChange={setUseDeviceResolution}
                  />
                  {deviceResLabel && <span className={styles.optionBadge}>{deviceResLabel}</span>}
                </div>
              )}

              {hasBleed && !effectiveSelectedOnly && (
                <div className={styles.optionRow}>
                  <ToggleSwitch
                    label={t("uExport.option.includeBleed")}
                    checked={includeBleed}
                    disabled={busy}
                    testId="export-toggle-include-bleed"
                    onChange={setIncludeBleed}
                  />
                </div>
              )}

              {showShapeOptions && (
                <div className={styles.shapeOptions} data-testid="export-shape-options">
                  <div className={styles.optionRow}>
                    <ToggleSwitch
                      label={t("uExport.option.shapeClip")}
                      tooltip={t("uExport.option.shapeClipAllTip")}
                      checked={clipToShape}
                      disabled={busy}
                      testId="export-toggle-shape-clip"
                      onChange={setClipToShape}
                    />
                  </div>
                  <div className={styles.optionRow}>
                    <ToggleSwitch
                      label={t("uExport.option.shapeOutline")}
                      tooltip={t("uExport.option.shapeOutlineAllTip")}
                      checked={drawOutline}
                      disabled={busy}
                      testId="export-toggle-shape-outline"
                      onChange={setDrawOutline}
                    />
                  </div>
                </div>
              )}

              {isBicolor && (
                <div className={styles.optionRow}>
                  <ToggleSwitch
                    label={t("uExport.option.bicolorDither")}
                    checked={bicolorDither}
                    disabled={busy}
                    testId="export-toggle-bicolor-dither"
                    onChange={setBicolorDither}
                  />
                </div>
              )}
            </div>
          )}

          {format === "pdf" && (
            <div className={styles.noteBox} data-testid="export-pdf-note">
              <Icon name="document" size={15} />
              <span>{t(pdfNoteKey)}</span>
            </div>
          )}

          {format === "json" && (
            <div className={styles.noteBox} data-testid="export-json-note">
              <Icon name="save" size={15} />
              <span>{t("uExport.jsonNote")}</span>
            </div>
          )}

          {exportWarnings.length > 0 && (
            <NoticeBanner
              tone="warning"
              message={`${t("uExport.exportedWithWarnings")}：${exportWarnings.join("；")}`}
              testId="export-warning-banner"
            />
          )}

          {errorText && (
            <NoticeBanner tone="error" message={errorText} testId="export-error-banner" />
          )}
        </div>

        <footer className={styles.footer}>
          <button type="button" className={styles.btn} disabled={busy} onClick={onClose}>
            {t("uExport.cancel")}
          </button>
          <button
            type="button"
            className={`${styles.btn} ${styles.primaryBtn}`}
            disabled={busy}
            data-testid="export-confirm-btn"
            onClick={handleConfirm}
          >
            {busy ? t("uExport.exporting") : t(confirmLabelKey)}
          </button>
        </footer>
      </div>
    </div>
  );
}
